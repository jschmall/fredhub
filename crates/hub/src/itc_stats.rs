//! ITC network statistics (A8, 0.19.0): packets per 10 minutes by channel, link type and the
//! base a packet names, and fredd-itc's receiver counters per channel. Both are stored, so the
//! ITC network page keeps its history across hub restarts. A database from an older release is
//! counted once from its stored packets (a cursor in `itc_model` remembers how far).

use crate::db::Db;
use crate::itc::known_base;
use anyhow::Result;
use fredhub_core::itc::link::BEACON_TAGS;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const SCHEMA: &str = "
-- packets per 10 min by channel, link type and the base the packet names ('' = none)
CREATE TABLE IF NOT EXISTS itc_stat_buckets (
    bucket_ms INTEGER NOT NULL,
    channel_hz INTEGER NOT NULL,
    link_type INTEGER NOT NULL,
    base_id TEXT NOT NULL,
    packets INTEGER NOT NULL,
    last_ms INTEGER NOT NULL,
    PRIMARY KEY (bucket_ms, channel_hz, link_type, base_id)
) WITHOUT ROWID;
-- fredd-itc's channel counters per 10 min: increments of its running totals, and the sums of
-- the floor and gate duty it reported (n reports)
CREATE TABLE IF NOT EXISTS itc_rx_buckets (
    bucket_ms INTEGER NOT NULL,
    station TEXT NOT NULL,
    freq_hz INTEGER NOT NULL,
    packets INTEGER NOT NULL,
    crc_fail INTEGER NOT NULL,
    gate_opens INTEGER NOT NULL,
    floor_sum REAL NOT NULL,
    duty_sum REAL NOT NULL,
    n INTEGER NOT NULL,
    PRIMARY KEY (bucket_ms, station, freq_hz)
) WITHOUT ROWID;
-- the last ITC stats message of each fredd-itc, with its receive time
CREATE TABLE IF NOT EXISTS itc_rx_last (station TEXT PRIMARY KEY, ms INTEGER NOT NULL, stats TEXT NOT NULL);
";

pub const BUCKET_MS: i64 = 600_000;
/// Buckets are kept this long: the page's longest range is 7 days.
pub const KEEP_MS: i64 = 8 * 86_400_000;
/// The largest increase of a channel counter from one stats message to the next.
const MAX_INCREASE: i64 = 1_000_000_000;
/// The longest range `/api/itc/stats` answers, in hours.
pub const MAX_HOURS: i64 = 192;

fn bucket(ts: i64) -> i64 {
    ts.div_euclid(BUCKET_MS) * BUCKET_MS
}

/// Great-circle distance in metres.
fn dist_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let (dp, dl) = (p2 - p1, (lon2 - lon1).to_radians());
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * 6_371_000.0 * a.sqrt().asin()
}

/// The base station a packet names: the beacon's or base timing's base, the base among the
/// radio IDs of QSTAT, ACK, ACQ and CNTL (the first, as for the sightings), the base end of a
/// unicast, a TIME packet's radio when it is a base. None for wayside and unknown packets.
pub fn packet_base(c: &Connection, f: &Value) -> Option<String> {
    let s = |v: &Value| v.as_str().map(str::to_owned);
    let is_base = |id: &str| known_base(c, id).unwrap_or(false);
    match f["kind"].as_str()? {
        "beacon" | "base_timing" => s(&f["base_id"]["v"]).filter(|b| !b.is_empty()),
        "time" => s(&f["radio"]["v"]).filter(|b| is_base(b)),
        "qstat" | "ack" | "acq" | "cntl" => f["radios"]["v"]
            .as_array()?
            .iter()
            .filter_map(|r| r["id"].as_str())
            .find(|id| is_base(id))
            .map(str::to_owned),
        "unicast" => [&f["src"]["v"], &f["dst"]["v"]]
            .into_iter()
            .filter_map(|v| v.as_str())
            .find(|id| is_base(id))
            .map(str::to_owned),
        _ => None,
    }
}

type Key = (i64, i64, i64, String);

fn add(acc: &mut HashMap<Key, (i64, i64)>, ts: i64, hz: i64, link_type: i64, base: Option<String>) {
    let e = acc
        .entry((bucket(ts), hz, link_type, base.unwrap_or_default()))
        .or_insert((0, i64::MIN));
    e.0 += 1;
    e.1 = e.1.max(ts);
}

fn flush(c: &Connection, acc: HashMap<Key, (i64, i64)>) -> Result<()> {
    let mut st = c.prepare_cached(
        "INSERT INTO itc_stat_buckets (bucket_ms, channel_hz, link_type, base_id, packets, last_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT DO UPDATE SET packets = packets + excluded.packets,
           last_ms = MAX(last_ms, excluded.last_ms)",
    )?;
    for ((b, hz, lt, base), (n, last)) in acc {
        st.execute(params![b, hz, lt, base, n, last])?;
    }
    Ok(())
}

fn cursor(c: &Connection) -> Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT value FROM itc_model WHERE key = 'stats_cursor'",
        [],
        |r| r.get(0),
    )
    .optional()?)
}

/// Count one packet just stored as `id`, if every packet before it has been counted (else
/// [`Db::itc_stats_catch_up`] counts it later).
pub fn count_new(c: &Connection, id: i64, ts: i64, msg: &Value) -> Result<()> {
    let n = c
        .prepare_cached(
            "UPDATE itc_model SET value = ?1 WHERE key = 'stats_cursor'
             AND value >= (SELECT COALESCE(MAX(id), 0) FROM itc_packets WHERE id < ?1)",
        )?
        .execute([id])?;
    if n == 1 {
        let link_type = msg["link_type"].as_i64().unwrap_or(0);
        let base = if msg["fields"].is_object() {
            packet_base(c, &msg["fields"])
        } else if names_base(link_type) {
            // a message without its parsed fields: read them from the payload
            let p =
                crate::itc_store::unhex(msg["payload"].as_str().unwrap_or("")).unwrap_or_default();
            packet_base(c, &crate::itc_store::parse_fields(link_type, &p))
        } else {
            None
        };
        let mut acc = HashMap::new();
        add(
            &mut acc,
            ts,
            msg["channel_hz"].as_i64().unwrap_or(0),
            link_type,
            base,
        );
        flush(c, acc)?;
    }
    Ok(())
}

/// Link types whose packets name a base (the rest are counted without parsing them).
fn names_base(link_type: i64) -> bool {
    matches!(link_type, 1..=7 | 0x70)
}

impl Db {
    /// Where the counting of stored packets stands: creates the cursor (0) on a database that
    /// has none. Returns it.
    pub fn itc_stats_prepare(&mut self) -> Result<i64> {
        self.conn.execute(
            "INSERT OR IGNORE INTO itc_model (key, value) VALUES ('stats_cursor', 0)",
            [],
        )?;
        Ok(cursor(&self.conn)?.unwrap_or(0))
    }

    /// Count up to `limit` stored packets after `cur` sent at `since_ms` or later, in one
    /// transaction. Returns the new cursor and how many packets were read (0: caught up).
    pub fn itc_stats_catch_up(
        &mut self,
        cur: i64,
        limit: i64,
        since_ms: i64,
    ) -> Result<(i64, usize)> {
        use crate::itc_store::{raw_row, RAW_COLS, RAW_FROM};
        let tx = self.conn.transaction()?;
        let rows: Vec<crate::itc_store::Raw> = {
            let mut st = tx.prepare_cached(&format!(
                "SELECT {RAW_COLS} FROM {RAW_FROM} WHERE p.id > ?1 ORDER BY p.id LIMIT ?2"
            ))?;
            let r = st.query_map(params![cur, limit], raw_row)?;
            r.collect::<rusqlite::Result<_>>()?
        };
        let mut acc = HashMap::new();
        let mut last = cur;
        for raw in &rows {
            last = raw.id;
            if raw.ts_ms < since_ms {
                continue;
            }
            let base = if names_base(raw.link_type) {
                packet_base(&tx, &raw.message()["fields"])
            } else {
                None
            };
            add(&mut acc, raw.ts_ms, raw.channel_hz, raw.link_type, base);
        }
        flush(&tx, acc)?;
        tx.execute(
            "UPDATE itc_model SET value = ?1 WHERE key = 'stats_cursor'",
            [last],
        )?;
        tx.commit()?;
        Ok((last, rows.len()))
    }

    /// Keep fredd-itc's channel counters from a stats message (`itc_channels`) received at `ms`:
    /// the increase since the decoder's previous message goes into the 10-minute bucket (a
    /// counter that went down means fredd restarted: its value is the increase).
    pub fn itc_rx_stats(&mut self, station: &str, ms: i64, msg: &Value) -> Result<()> {
        let Some(chans) = msg["itc_channels"].as_array() else {
            return Ok(());
        };
        let tx = self.conn.transaction()?;
        let prev: Option<Value> = tx
            .query_row(
                "SELECT stats FROM itc_rx_last WHERE station = ?1",
                [station],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|s| serde_json::from_str(&s).ok());
        let before = |hz: i64, k: &str| -> i64 {
            prev.as_ref()
                .and_then(|p| p["itc_channels"].as_array())
                .and_then(|a| a.iter().find(|c| c["freq_hz"].as_i64() == Some(hz)))
                .and_then(|c| c[k].as_i64())
                .unwrap_or(0)
        };
        let mut st = tx.prepare_cached(
            "INSERT INTO itc_rx_buckets (bucket_ms, station, freq_hz, packets, crc_fail, gate_opens, floor_sum, duty_sum, n)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)
             ON CONFLICT DO UPDATE SET packets = packets + excluded.packets, crc_fail = crc_fail + excluded.crc_fail,
               gate_opens = gate_opens + excluded.gate_opens, floor_sum = floor_sum + excluded.floor_sum,
               duty_sum = duty_sum + excluded.duty_sum, n = n + 1",
        )?;
        for c in chans {
            let Some(hz) = c["freq_hz"].as_i64() else {
                continue;
            };
            let inc = |k: &str| {
                let (now, then) = (c[k].as_i64().unwrap_or(0), before(hz, k));
                let n = if now >= then {
                    now.saturating_sub(then)
                } else {
                    now
                };
                // no receiver counts so much between two reports: the sums of the buckets must
                // stay in the range of the database
                n.clamp(0, MAX_INCREASE)
            };
            st.execute(params![
                bucket(ms),
                station,
                hz,
                inc("packets"),
                inc("crc_fail"),
                inc("gate_opens"),
                c["floor_dbfs"].as_f64().unwrap_or(0.0),
                c["duty"].as_f64().unwrap_or(0.0),
            ])?;
        }
        drop(st);
        tx.execute(
            "INSERT OR REPLACE INTO itc_rx_last (station, ms, stats) VALUES (?1, ?2, ?3)",
            params![station, ms, msg.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Delete buckets older than [`KEEP_MS`] before `now`.
    pub fn prune_itc_stats(&mut self, now: i64) -> Result<usize> {
        let cut = now - KEEP_MS;
        Ok(self
            .conn
            .execute("DELETE FROM itc_stat_buckets WHERE bucket_ms < ?1", [cut])?
            + self
                .conn
                .execute("DELETE FROM itc_rx_buckets WHERE bucket_ms < ?1", [cut])?)
    }

    /// `GET /api/itc/stats` (A8): the last `hours` before `now`. See docs/technical/http-api.md, "ITC network
    /// stats".
    pub fn itc_stats(
        &self,
        now: i64,
        hours: i64,
        station: Option<(f64, f64)>,
        visit_gap_ms: i64,
    ) -> Result<Value> {
        let hours = hours.clamp(1, MAX_HOURS);
        let since = bucket(now - hours * 3_600_000);
        let c = &self.conn;
        // one pass over the buckets of the range
        let mut st = c.prepare_cached(
            "SELECT bucket_ms, channel_hz, link_type, base_id, packets, last_ms FROM itc_stat_buckets
             WHERE bucket_ms >= ?1 ORDER BY bucket_ms",
        )?;
        let rows = st.query_map([since], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })?;
        let mut series: BTreeMap<i64, BTreeMap<i64, i64>> = BTreeMap::new();
        let mut types: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        #[derive(Default)]
        struct Ch {
            packets: i64,
            last: i64,
            bases: BTreeSet<String>,
            by_bucket: BTreeMap<i64, i64>,
        }
        let mut chans: BTreeMap<i64, Ch> = BTreeMap::new();
        #[derive(Default)]
        struct Base {
            packets: i64,
            last: i64,
            types: BTreeMap<i64, i64>,
            channels: BTreeMap<i64, i64>,
        }
        let mut bases: BTreeMap<String, Base> = BTreeMap::new();
        let mut total = 0;
        for r in rows {
            let (b, hz, lt, base, n, last) = r?;
            total += n;
            *series.entry(b).or_default().entry(lt).or_default() += n;
            let t = types.entry(lt).or_insert((0, i64::MIN));
            t.0 += n;
            t.1 = t.1.max(last);
            let ch = chans.entry(hz).or_default();
            ch.packets += n;
            ch.last = ch.last.max(last);
            *ch.by_bucket.entry(b).or_default() += n;
            if !base.is_empty() {
                ch.bases.insert(base.clone());
                let e = bases.entry(base).or_default();
                e.packets += n;
                e.last = e.last.max(last);
                *e.types.entry(lt).or_default() += n;
                *e.channels.entry(hz).or_default() += n;
            }
        }
        drop(st);
        let buckets: Vec<i64> = (0..)
            .map(|k| since + k * BUCKET_MS)
            .take_while(|&b| b <= bucket(now))
            .collect();
        let name = |lt: i64| crate::itc::type_name(lt);
        let series_json: Vec<Value> = buckets
            .iter()
            .map(|b| {
                let m = series.get(b);
                let by: serde_json::Map<String, Value> = m
                    .into_iter()
                    .flatten()
                    .map(|(lt, n)| (format!("0x{lt:02x}"), json!(n)))
                    .collect();
                json!({"ms": b, "by_type": by, "packets": m.map_or(0, |m| m.values().sum::<i64>())})
            })
            .collect();
        let types_json: Vec<Value> = types
            .iter()
            .map(|(lt, (n, last))| {
                json!({"type": lt, "hex": format!("0x{lt:02x}"), "name": name(*lt), "packets": n,
                       "share": if total > 0 { (*n as f64 / total as f64 * 10_000.0).round() / 10_000.0 } else { 0.0 },
                       "last_ms": last})
            })
            .collect();
        // fredd-itc's counters over the range, per channel
        let mut rx: BTreeMap<i64, Value> = BTreeMap::new();
        {
            let mut st = c.prepare_cached(
                "SELECT freq_hz, SUM(packets), SUM(crc_fail), SUM(gate_opens), SUM(floor_sum), SUM(duty_sum), SUM(n)
                 FROM itc_rx_buckets WHERE bucket_ms >= ?1 GROUP BY freq_hz",
            )?;
            let r = st.query_map([since], |r| {
                let (p, crc, n): (i64, i64, i64) = (r.get(1)?, r.get(2)?, r.get(6)?);
                let avg = |x: f64| (n > 0).then(|| (x / n as f64 * 1000.0).round() / 1000.0);
                Ok((
                    r.get::<_, i64>(0)?,
                    json!({"packets": p, "crc_fail": crc, "gate_opens": r.get::<_, i64>(3)?,
                           "crc_fail_share": (p + crc > 0).then(|| (crc as f64 / (p + crc) as f64 * 10_000.0).round() / 10_000.0),
                           "floor_dbfs": avg(r.get(4)?).map(|v| (v * 10.0).round() / 10.0),
                           "duty": avg(r.get(5)?), "reports": n}),
                ))
            })?;
            for x in r {
                let (hz, v) = x?;
                rx.insert(hz, v);
            }
        }
        let minutes = ((now - since) as f64 / 60_000.0).max(1.0);
        let mut all_hz: BTreeSet<i64> = chans.keys().copied().collect();
        all_hz.extend(rx.keys().copied());
        let channels_json: Vec<Value> = all_hz
            .iter()
            .map(|hz| {
                let ch = chans.get(hz);
                let spark: Vec<i64> = buckets
                    .iter()
                    .map(|b| ch.and_then(|c| c.by_bucket.get(b)).copied().unwrap_or(0))
                    .collect();
                json!({
                    "freq_hz": hz,
                    "packets": ch.map_or(0, |c| c.packets),
                    "per_min": ch.map_or(0.0, |c| (c.packets as f64 / minutes * 10.0).round() / 10.0),
                    "bases": ch.map(|c| c.bases.iter().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                    "last_ms": ch.map(|c| c.last),
                    "series": spark,
                    "rx": rx.get(hz),
                })
            })
            .collect();
        // beacon rows, the newest beacon and base timing of each base
        let beacon_rows = self.itc_bases()?;
        // the newest beacon (0x02) and base timing (0x07) of each base: the base is read from
        // the payload bytes, and only the packets kept are parsed
        let latest = |lt: i64| -> Result<BTreeMap<String, Value>> {
            // the bases that sent this type in the range: the scan stops when all are found
            let want = bases.values().filter(|b| b.types.contains_key(&lt)).count();
            let mut newest: BTreeMap<String, i64> = BTreeMap::new();
            if want > 0 {
                let mut st = c.prepare_cached(
                    "SELECT id, payload FROM itc_packets WHERE link_type = ?1 AND ts_ms >= ?2
                     ORDER BY ts_ms DESC LIMIT 20000",
                )?;
                let mut r = st.query(params![lt, since])?;
                while let Some(row) = r.next()? {
                    let p = row.get_ref(1)?.as_blob().unwrap_or_default();
                    let id = match (lt, p) {
                        (2, [tag, a, b, c, ..]) if BEACON_TAGS.contains(tag) => [*a, *b, *c],
                        (7, [a, b, c, ..]) => [*a, *b, *c],
                        _ => continue,
                    };
                    let base = format!("{:02x}{:02x}{:02x}", id[0], id[1], id[2]);
                    newest.entry(base).or_insert(row.get(0)?);
                    if newest.len() >= want {
                        break;
                    }
                }
            }
            let mut out = BTreeMap::new();
            let mut st = c.prepare_cached(&format!(
                "SELECT {} FROM {} WHERE p.id = ?1",
                crate::itc_store::RAW_COLS,
                crate::itc_store::RAW_FROM
            ))?;
            for (base, id) in newest {
                let raw = st.query_row([id], crate::itc_store::raw_row)?;
                let m = raw.message();
                // a payload that does not parse (a misread header) is left out
                if packet_base(c, &m["fields"]).as_deref() != Some(base.as_str()) {
                    continue;
                }
                let mut f = m["fields"].clone();
                if let Some(o) = f.as_object_mut() {
                    o.remove("kind");
                }
                out.insert(
                    base,
                    json!({"ms": raw.ts_ms, "channel_hz": raw.channel_hz, "fields": f}),
                );
            }
            Ok(out)
        };
        let (beacons, timing) = (latest(2)?, latest(7)?);
        let mut ids: BTreeSet<String> = bases.keys().cloned().collect();
        ids.extend(beacon_rows.iter().map(|b| b.base_id.clone()));
        let bases_json: Vec<Value> = ids
            .iter()
            .map(|id| {
                let row = beacon_rows.iter().find(|b| &b.base_id == id);
                let s = bases.get(id);
                let last = beacons.get(id);
                let pos = row.map(|b| (b.lat, b.lon)).or_else(|| {
                    let f = &last?["fields"];
                    Some((f["lat"]["v"].as_f64()?, f["lon"]["v"].as_f64()?))
                });
                let dist = pos
                    .zip(station)
                    .map(|((blat, blon), (lat, lon))| (dist_m(lat, lon, blat, blon) / 1609.344 * 10.0).round() / 10.0);
                let beacon = match (row, last) {
                    (None, None) => Value::Null,
                    _ => json!({
                        "lat": pos.map(|p| p.0), "lon": pos.map(|p| p.1),
                        "local_channel": row.and_then(|b| b.local_channel), "util_raw": row.and_then(|b| b.util_raw),
                        "channel": row.and_then(|b| b.channel), "first_ms": row.map(|b| b.first_ms),
                        "last_ms": row.map(|b| b.last_ms).or(last.and_then(|l| l["ms"].as_i64())),
                        "beacons": row.map(|b| b.beacons), "last": last,
                    }),
                };
                json!({
                    "base_id": id,
                    "packets": s.map_or(0, |s| s.packets),
                    "last_ms": s.map(|s| s.last).or(row.map(|b| b.last_ms)),
                    "types": s.map(|s| s.types.iter().map(|(lt, n)| json!({"type": lt, "name": name(*lt), "packets": n})).collect::<Vec<_>>()).unwrap_or_default(),
                    "channels": s.map(|s| s.channels.iter().map(|(hz, n)| json!({"freq_hz": hz, "packets": n})).collect::<Vec<_>>()).unwrap_or_default(),
                    "beacons": s.and_then(|s| s.types.get(&2)).copied().unwrap_or(0),
                    "distance_mi": dist,
                    "beacon": beacon,
                    "base_timing": timing.get(id),
                })
            })
            .collect();
        let rx_last: Vec<Value> = {
            let mut st =
                c.prepare_cached("SELECT station, ms, stats FROM itc_rx_last ORDER BY station")?;
            let r = st.query_map([], |r| {
                let s: String = r.get(2)?;
                let v: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
                Ok(json!({"station": r.get::<_, String>(0)?, "ms": r.get::<_, i64>(1)?,
                    "packets": v["itc_packets"], "crc_fail": v["itc_crc_fail"], "offset_hz": v["itc_offset_hz"],
                    "offset_beacons": v["itc_offset_beacons"], "gate_duty": v["itc_gate_duty"],
                    "channels": v["itc_channels"]}))
            })?;
            r.collect::<rusqlite::Result<_>>()?
        };
        let locos_now: i64 = c.query_row(
            "SELECT COUNT(DISTINCT radio_id) FROM itc_visits WHERE end_ms >= ?1",
            [now - visit_gap_ms],
            |r| r.get(0),
        )?;
        let last_ms: Option<i64> = types.values().map(|t| t.1).max();
        let recent: i64 = series
            .range(bucket(now) - BUCKET_MS..)
            .flat_map(|(_, m)| m.values())
            .sum();
        let recent_min = ((now - (bucket(now) - BUCKET_MS)) as f64 / 60_000.0).max(1.0);
        Ok(json!({
            "now_ms": now,
            "hours": hours,
            "since_ms": since,
            "bucket_ms": BUCKET_MS,
            "packets": total,
            "per_min": (total as f64 / minutes * 10.0).round() / 10.0,
            "recent_per_min": (recent as f64 / recent_min * 10.0).round() / 10.0,
            "last_ms": last_ms,
            "locos_now": locos_now,
            "series": series_json,
            "link_types": types_json,
            "channels": channels_json,
            "bases": bases_json,
            "receiver": rx_last,
        }))
    }
}

#[cfg(test)]
mod tests;
