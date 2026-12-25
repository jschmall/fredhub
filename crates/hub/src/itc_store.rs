//! Compact storage of raw ITC packets (0.10.2): typed columns and blobs instead of the
//! message JSON. The parsed `fields` are rebuilt on read with the same parser fredd uses,
//! so a stored packet reads back as the `itc_packet` message fredd sent (without
//! `stream_offset_s`, which only means something inside one fredd run).

use crate::db::Db;
use crate::raw::Where;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub const SCHEMA: &str = "
-- Every ITC packet with a good CRC from fredd. CNTL, QSTAT, ACK and wayside packets that did
-- not change a wayside's state are kept FREDHUB_ITC_RAW_DAYS, the rest FREDHUB_ITC_RETENTION_DAYS.
CREATE TABLE IF NOT EXISTS itc_packets (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    -- receive time minus ts_ms
    rx_delay_ms INTEGER,
    src INTEGER,
    -- ITC channel number (217.5875 MHz + n x 25 kHz), or Hz for a frequency off that grid
    channel INTEGER NOT NULL,
    -- 0 HR, 1 FR
    fr INTEGER NOT NULL,
    link_type INTEGER NOT NULL,
    len INTEGER NOT NULL,
    payload BLOB NOT NULL,
    tail BLOB,
    -- RS corrections per block (signed bytes)
    rs BLOB,
    sync_errors INTEGER,
    header_errors INTEGER,
    -- dB x 10 and Hz x 10
    level_d INTEGER,
    offset_d INTEGER
);
-- station and fredd name of the packets' sender
CREATE TABLE IF NOT EXISTS itc_sources (
    id INTEGER PRIMARY KEY,
    station TEXT,
    name TEXT,
    UNIQUE (station, name)
);
";

/// Created after [`migrate`] (an old table has other columns).
pub const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS itc_packets_type ON itc_packets(link_type, ts_ms);
";

/// Link types whose raw packets are kept only FREDHUB_ITC_RAW_DAYS (high volume; their content
/// lives on in sightings and visits).
pub const SHORT_TYPES: &str = "1, 3, 5";

/// Deletes old ITC packets in small steps ([`Db::prune_itc_step`]), so that new messages are stored
/// between them: a shorter FREDHUB_ITC_RAW_DAYS can delete some million packets.
///
/// It deletes CNTL, QSTAT, ACK, and wayside packets that changed no state, sent before
/// `raw_cutoff_ms`, and every packet sent before `cutoff_ms`.
#[derive(Debug)]
pub struct ItcPrune {
    cutoff_ms: i64,
    raw_cutoff_ms: i64,
    /// Wayside packets from before this time were looked at in an earlier run.
    from_ms: i64,
    stage: usize,
    /// Time and id of the last wayside packet looked at.
    after: (i64, i64),
    /// The id that belongs to `cutoff_ms`.
    below: Option<i64>,
    /// Packets for one step.
    step: i64,
    pub deleted: usize,
    /// The packets deleted since the caller last took this, by link type.
    pub by_type: std::collections::BTreeMap<i64, i64>,
}

impl ItcPrune {
    /// [`SHORT_TYPES`]
    const SHORT: [i64; 3] = [1, 3, 5];
    const WAYSIDE: [i64; 2] = [51, 52];

    fn count(&mut self, link_type: i64, n: usize) {
        self.deleted += n;
        if n > 0 {
            *self.by_type.entry(link_type).or_default() += n as i64;
        }
    }

    pub fn new(cutoff_ms: i64, raw_cutoff_ms: i64, from_ms: i64) -> ItcPrune {
        ItcPrune {
            cutoff_ms,
            raw_cutoff_ms,
            from_ms,
            stage: 0,
            after: (from_ms, i64::MIN),
            below: None,
            step: 5_000,
            deleted: 0,
            by_type: Default::default(),
        }
    }
}

/// `link_type` filter value for both wayside types (0x33 half rate, 0x34 full rate).
pub const ANY_WAYSIDE: i64 = -1;

/// A link type with fewer stored packets than this is read with its index.
const FEW: i64 = 20_000;

/// A search for an ID or a channel looks at this much time for one page.
const SEARCH_MS: i64 = 86_400_000;

const CH0: i64 = 217_587_500;

fn channel_of(hz: i64) -> i64 {
    if hz > CH0 && (hz - CH0) % 25_000 == 0 && (hz - CH0) / 25_000 < 100_000 {
        (hz - CH0) / 25_000
    } else {
        hz
    }
}

fn hz_of(channel: i64) -> i64 {
    if channel < 100_000 {
        CH0 + 25_000 * channel
    } else {
        channel
    }
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn tenths(v: Option<f64>) -> Option<i64> {
    v.map(|x| (x * 10.0).round() as i64)
}

/// The parsed fields of a packet, as fredd makes them.
pub fn parse_fields(link_type: i64, payload: &[u8]) -> Value {
    serde_json::to_value(fredhub_core::itc::link::parse(link_type as u8, payload))
        .unwrap_or(Value::Null)
}

/// Which stored packets to read. Without `since`, a search for an ID or a channel looks at one day
/// for each page, except in a link type with few packets.
#[derive(Debug, Default, Clone)]
pub struct PacketQuery<'a> {
    pub link_type: Option<i64>,
    pub channel_hz: Option<i64>,
    pub since: Option<i64>,
    /// An ID in the packet: searched in the payload, then checked in the parsed fields.
    pub id: Option<&'a str>,
    /// Only packets with a lower id.
    pub before: Option<i64>,
    pub limit: i64,
}

/// One page of stored packets, newest first.
#[derive(Debug, Default)]
pub struct PacketPage {
    pub items: Vec<Value>,
    /// `before` of the next page (none: this is the last one). A page can have no packets and
    /// still have a next one.
    pub next_before: Option<i64>,
}

/// One stored packet, as read back.
pub struct Raw {
    pub id: i64,
    pub ts_ms: i64,
    pub rx_delay_ms: Option<i64>,
    pub station: Option<String>,
    pub name: Option<String>,
    pub channel_hz: i64,
    pub fr: bool,
    pub link_type: i64,
    pub len: i64,
    pub payload: Vec<u8>,
    pub tail: Option<Vec<u8>>,
    pub rs: Option<Vec<u8>>,
    pub sync_errors: Option<i64>,
    pub header_errors: Option<i64>,
    pub level_d: Option<i64>,
    pub offset_d: Option<i64>,
}

pub const RAW_COLS: &str =
    "p.id, p.ts_ms, p.rx_delay_ms, s.station, s.name, p.channel, p.fr, p.link_type,
    p.len, p.payload, p.tail, p.rs, p.sync_errors, p.header_errors, p.level_d, p.offset_d";
pub const RAW_FROM: &str = "itc_packets p LEFT JOIN itc_sources s ON s.id = p.src";

pub fn raw_row(r: &rusqlite::Row) -> rusqlite::Result<Raw> {
    Ok(Raw {
        id: r.get(0)?,
        ts_ms: r.get(1)?,
        rx_delay_ms: r.get(2)?,
        station: r.get(3)?,
        name: r.get(4)?,
        channel_hz: hz_of(r.get(5)?),
        fr: r.get::<_, i64>(6)? != 0,
        link_type: r.get(7)?,
        len: r.get(8)?,
        payload: r.get(9)?,
        tail: r.get(10)?,
        rs: r.get(11)?,
        sync_errors: r.get(12)?,
        header_errors: r.get(13)?,
        level_d: r.get(14)?,
        offset_d: r.get(15)?,
    })
}

impl Raw {
    /// Payload and tail as the current decoder splits them. fredd before 0.11.0 kept the last 4
    /// body bytes of a type 0x07 packet apart as a tail; a length-10 0x07 has none (its payload
    /// is L-2 = 8 bytes), so the stored blobs are joined again here.
    pub fn body(&self) -> (Vec<u8>, &[u8]) {
        let tail = self.tail.as_deref().unwrap_or_default();
        if self.link_type == fredhub_core::itc::link::BASE_TIMING as i64
            && self.len == 10
            && self.payload.len() == 4
            && tail.len() == 4
        {
            return ([&self.payload[..], tail].concat(), &[]);
        }
        (self.payload.clone(), tail)
    }

    /// The `itc_packet` message, with `fields` parsed again from the payload.
    pub fn message(&self) -> Value {
        let rs: Vec<i64> = self
            .rs
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|&b| b as i8 as i64)
            .collect();
        let time = chrono::DateTime::from_timestamp_millis(self.ts_ms)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        let (payload, tail) = self.body();
        json!({
            "schema": 1, "type": "itc_packet", "time": time,
            "station": self.station, "name": self.name, "channel_hz": self.channel_hz,
            "mode": if self.fr { "FR" } else { "HR" }, "link_type": self.link_type,
            "link_type_name": crate::itc::type_name(self.link_type), "len": self.len,
            "payload": hex(&payload), "tail": hex(tail),
            "rs": rs, "rs_corrected": rs.iter().map(|&c| c.max(0)).sum::<i64>(),
            "sync_errors": self.sync_errors, "header_errors": self.header_errors,
            "level_dbfs": self.level_d.map(|v| v as f64 / 10.0),
            "freq_offset_hz": self.offset_d.map(|v| v as f64 / 10.0),
            "fields": parse_fields(self.link_type, &payload),
            "id": self.id, "ts_ms": self.ts_ms,
            "rx_ms": self.rx_delay_ms.map(|d| self.ts_ms + d),
        })
    }
}

/// The id of a source (station, fredd name), made on first use.
fn source_id(conn: &Connection, station: Option<&str>, name: Option<&str>) -> Result<i64> {
    let find = || -> rusqlite::Result<Option<i64>> {
        conn.prepare_cached("SELECT id FROM itc_sources WHERE station IS ?1 AND name IS ?2")?
            .query_row(params![station, name], |r| r.get(0))
            .optional()
    };
    if let Some(id) = find()? {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO itc_sources (station, name) VALUES (?1, ?2)",
        params![station, name],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Store one packet message (with `id` given: keep that id, as the migration does).
pub fn insert(
    conn: &Connection,
    id: Option<i64>,
    rx_ms: i64,
    ts_ms: i64,
    msg: &Value,
) -> Result<i64> {
    let src = source_id(conn, msg["station"].as_str(), msg["name"].as_str())?;
    let payload = msg["payload"].as_str().and_then(unhex).unwrap_or_default();
    let tail = msg["tail"]
        .as_str()
        .and_then(unhex)
        .filter(|t| !t.is_empty());
    let rs: Option<Vec<u8>> = msg["rs"].as_array().map(|a| {
        a.iter()
            .map(|v| v.as_i64().unwrap_or(0).clamp(-128, 127) as i8 as u8)
            .collect()
    });
    conn.prepare_cached(
        "INSERT INTO itc_packets (id, ts_ms, rx_delay_ms, src, channel, fr, link_type, len, payload, tail, rs,
                                  sync_errors, header_errors, level_d, offset_d)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?
    .execute(params![
        id,
        ts_ms,
        rx_ms - ts_ms,
        src,
        channel_of(msg["channel_hz"].as_i64().unwrap_or(0)),
        (msg["mode"] == "FR") as i64,
        msg["link_type"].as_i64(),
        msg["len"].as_i64(),
        payload,
        tail,
        rs,
        msg["sync_errors"].as_i64(),
        msg["header_errors"].as_i64(),
        tenths(msg["level_dbfs"].as_f64()),
        tenths(msg["freq_offset_hz"].as_f64()),
    ])?;
    Ok(conn.last_insert_rowid())
}

/// An id bound for a time: packets below it were sent before `ts_ms`, packets from it on at or
/// after (packets are stored in arrival order, so their times rise with the id, give or take the
/// few seconds fredd holds a packet).
pub fn id_at(conn: &Connection, ts_ms: i64) -> Result<i64> {
    if ts_ms <= 0 {
        return Ok(0);
    }
    // two subqueries: SQLite reads MIN and MAX from the key only one aggregate at a time
    // (`SELECT MIN(id), MAX(id)` scans the whole table: 70 ms at 0.9 M packets)
    let bounds: (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT (SELECT MIN(id) FROM itc_packets), (SELECT MAX(id) FROM itc_packets)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (Some(mut lo), Some(max)) = bounds else {
        return Ok(0);
    };
    let mut hi = max + 1;
    let mut st = conn
        .prepare_cached("SELECT id, ts_ms FROM itc_packets WHERE id >= ?1 ORDER BY id LIMIT 1")?;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let row: Option<(i64, i64)> = st
            .query_row([mid], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match row {
            Some((id, ts)) if ts < ts_ms => lo = id + 1,
            _ => hi = mid,
        }
    }
    Ok(lo)
}

/// Bytes of an ID as it appears in a payload: a radio ID (6 hex digits) as 3 bytes, a WIU
/// address (12 digits) as 5 bytes, anything else (addresses) as its text.
pub fn id_bytes(id: &str) -> Vec<u8> {
    if id.len() == 6 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return unhex(id).unwrap_or_default();
    }
    if id.len() == 12 && id.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(v) = id.parse::<u64>() {
            return v.to_be_bytes()[3..].to_vec();
        }
    }
    id.as_bytes().to_vec()
}

/// Was this database's packet table made by 0.10.0/0.10.1 (with the message JSON)?
fn has_column(conn: &Connection, table: &str, col: &str) -> Result<bool> {
    Ok(conn
        .prepare(&format!(
            "SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"
        ))?
        .exists([col])?)
}

/// Bring the ITC tables of an older database to this version, in place: the packets of
/// 0.10.0/0.10.1 (message JSON) to the compact table (ids kept), and the sightings to their
/// condensed form (rebuilt by the model, see `itc::MODEL_VERSION`). Returns whether the
/// packets were converted (then the caller can VACUUM).
pub fn migrate(conn: &mut Connection) -> Result<bool> {
    if has_column(conn, "itc_sightings", "offset")? {
        conn.execute_batch("DROP TABLE itc_sightings;")?;
        conn.execute_batch(crate::itc::SCHEMA)?;
    }
    if !has_column(conn, "itc_packets", "msg")? {
        return Ok(false);
    }
    let t0 = std::time::Instant::now();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "ALTER TABLE itc_packets RENAME TO itc_packets_v1;
         DROP INDEX IF EXISTS itc_packets_ts; DROP INDEX IF EXISTS itc_packets_type;",
    )?;
    tx.execute_batch(SCHEMA)?;
    let mut n = 0u64;
    {
        let mut st = tx.prepare("SELECT id, ts_ms, rx_ms, msg FROM itc_packets_v1 ORDER BY id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (id, ts, rx, msg): (i64, i64, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            if let Ok(v) = serde_json::from_str::<Value>(&msg) {
                insert(&tx, Some(id), rx, ts, &v)?;
                n += 1;
            }
        }
    }
    tx.execute_batch("DROP TABLE itc_packets_v1; DROP TABLE IF EXISTS itc_packet_ids;")?;
    tx.commit()?;
    eprintln!(
        "fredhub: ITC packets converted to the compact table: {n} in {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    Ok(true)
}

impl Db {
    /// Store one `itc_packet` message without the model (tests that apply it later). Returns its id.
    #[cfg(test)]
    pub fn insert_itc_packet(&mut self, rx_ms: i64, ts_ms: i64, msg: &Value) -> Result<i64> {
        let id = insert(&self.conn, None, rx_ms, ts_ms, msg)?;
        crate::itc_stats::count_new(&self.conn, id, ts_ms, msg)?;
        Ok(id)
    }

    /// One step of [`ItcPrune`]: delete some packets. False: nothing is left to delete.
    pub fn prune_itc_step(&mut self, p: &mut ItcPrune) -> Result<bool> {
        let tx = self.conn.transaction()?;
        if p.stage == 0 {
            // a new model version reads the packets from here on, also when this delete does not end
            crate::itc::raise(&tx, "packets_from", p.raw_cutoff_ms)?;
        }
        match p.stage {
            // these types are deleted from the start of their index
            s if s < ItcPrune::SHORT.len() => {
                let n = tx
                    .prepare_cached(
                        "DELETE FROM itc_packets WHERE id IN
                         (SELECT id FROM itc_packets WHERE link_type = ?1 AND ts_ms < ?2 LIMIT ?3)",
                    )?
                    .execute(params![ItcPrune::SHORT[s], p.raw_cutoff_ms, p.step])?;
                p.count(ItcPrune::SHORT[s], n);
                if (n as i64) < p.step {
                    p.stage += 1;
                }
            }
            // packets that changed a signal stay, so go on after the last one looked at
            s if s < ItcPrune::SHORT.len() + ItcPrune::WAYSIDE.len() => {
                let ty = ItcPrune::WAYSIDE[s - ItcPrune::SHORT.len()];
                let seen: Vec<(i64, i64)> = tx
                    .prepare_cached(
                        "SELECT ts_ms, id FROM itc_packets
                         WHERE link_type = ?1 AND ts_ms < ?2 AND (ts_ms, id) > (?3, ?4)
                         ORDER BY ts_ms, id LIMIT ?5",
                    )?
                    .query_map(
                        params![ty, p.raw_cutoff_ms, p.after.0, p.after.1, p.step],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?
                    .collect::<rusqlite::Result<_>>()?;
                if let (Some(first), Some(last)) = (seen.first(), seen.last()) {
                    // a change has the time of its packet
                    let keep: std::collections::HashSet<i64> = tx
                        .prepare_cached(
                            "SELECT packet_id FROM itc_wayside_changes
                             WHERE ts_ms BETWEEN ?1 AND ?2 AND packet_id IS NOT NULL",
                        )?
                        .query_map([first.0, last.0], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    let mut del = tx.prepare_cached("DELETE FROM itc_packets WHERE id = ?1")?;
                    for (_, id) in seen.iter().filter(|(_, id)| !keep.contains(id)) {
                        p.count(ty, del.execute([id])?);
                    }
                    p.after = *last;
                }
                if (seen.len() as i64) < p.step {
                    p.stage += 1;
                    p.after = (p.from_ms, i64::MIN);
                }
            }
            _ => {
                let below = match p.below {
                    Some(b) => b,
                    None => *p.below.insert(id_at(&tx, p.cutoff_ms)?),
                };
                let mut n = 0;
                {
                    let mut del = tx.prepare_cached(
                        "DELETE FROM itc_packets WHERE id IN
                         (SELECT id FROM itc_packets WHERE id < ?1 ORDER BY id LIMIT ?2)
                         RETURNING link_type",
                    )?;
                    let mut rows = del.query([below, p.step])?;
                    while let Some(r) = rows.next()? {
                        p.count(r.get(0)?, 1);
                        n += 1;
                    }
                }
                if n < p.step {
                    tx.commit()?;
                    return Ok(false);
                }
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// All steps of an [`ItcPrune`] at once. Returns how many packets were deleted.
    #[cfg(test)]
    pub fn prune_itc(&mut self, cutoff_ms: i64, raw_cutoff_ms: i64) -> Result<usize> {
        let mut p = ItcPrune::new(cutoff_ms, raw_cutoff_ms, i64::MIN);
        while self.prune_itc_step(&mut p)? {}
        Ok(p.deleted)
    }

    /// Stored packets, newest first.
    pub fn itc_packets(&self, q: &PacketQuery) -> Result<PacketPage> {
        let types = match q.link_type {
            Some(ANY_WAYSIDE) => "p.link_type IN (51, 52)",
            _ => "p.link_type = ?",
        };
        let ty = q.link_type.filter(|t| *t != ANY_WAYSIDE);
        // the type index gives the packets of a type by time and not by id, so they must be sorted:
        // good for a type with few packets, too much work for one with a million
        let few = q.link_type.is_some()
            && {
                let mut w = Where::default();
                match ty {
                    Some(t) => w.add(types, t),
                    None => w.conds.push(types),
                }
                w.opt("p.ts_ms >= ?", q.since);
                let n: i64 = self.conn.query_row(
                &format!(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM itc_packets p INDEXED BY itc_packets_type {} LIMIT {FEW})",
                    w.sql()
                ),
                rusqlite::params_from_iter(&w.params),
                |r| r.get(0),
            )?;
                n < FEW
            };
        let mut w = Where::default();
        match ty {
            Some(t) => w.add(types, t),
            None if q.link_type.is_some() => w.conds.push(types),
            None => (),
        }
        w.opt("p.ts_ms >= ?", q.since);
        w.opt("p.id < ?", q.before);
        w.opt("p.channel = ?", q.channel_hz.map(channel_of));
        if let Some(id) = q.id {
            w.add("instr(p.payload, ?) > 0", id_bytes(id));
        }
        // where this page stops looking, when older packets are left
        let mut stop = None;
        let from = if few {
            RAW_FROM.replacen(" p ", " p INDEXED BY itc_packets_type ", 1)
        } else {
            if let Some(s) = q.since {
                w.add("p.id >= ?", id_at(&self.conn, s)?);
            } else if q.id.is_some() || q.channel_hz.is_some() {
                let newest: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT ts_ms FROM itc_packets WHERE id < ?1 ORDER BY id DESC LIMIT 1",
                        [q.before.unwrap_or(i64::MAX)],
                        |r| r.get(0),
                    )
                    .optional()?;
                let first = newest.map_or(Ok(0), |t| id_at(&self.conn, t - SEARCH_MS))?;
                w.add("p.id >= ?", first);
                stop = Some(first).filter(|f| {
                    self.conn
                        .prepare_cached("SELECT 1 FROM itc_packets WHERE id < ?1")
                        .and_then(|mut st| st.exists([f]))
                        .unwrap_or(false)
                });
            }
            RAW_FROM.replacen(" p ", " p NOT INDEXED ", 1)
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT {RAW_COLS} FROM {from} {} ORDER BY p.id DESC",
            w.sql()
        ))?;
        let mut rows = st.query(rusqlite::params_from_iter(&w.params))?;
        let mut items = Vec::new();
        while let Some(r) = rows.next()? {
            let raw = raw_row(r)?;
            let row = raw.id;
            let m = raw.message();
            if let Some(id) = q.id {
                if !crate::db::itc_ids(&m).iter().any(|x| x == id) {
                    continue;
                }
            }
            items.push(m);
            if items.len() as i64 >= q.limit {
                stop = Some(row);
                break;
            }
        }
        Ok(PacketPage {
            items,
            next_before: stop,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_read_back_as_sent() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let fields = parse_fields(5, &unhex("48aa01fd00040000c100000049aaaa04").unwrap());
        let msg = json!({"schema":1,"type":"itc_packet","time":"2026-12-10T23:17:55.479Z","station":"my-station",
            "name":"itc","channel_hz":220712500,"mode":"FR","link_type":5,"link_type_name":"cntl","len":18,
            "payload":"48aa01fd00040000c100000049aaaa04","tail":"","rs":[0,-1],"rs_corrected":0,"sync_errors":2,
            "header_errors":1,"level_dbfs":-42.3,"freq_offset_hz":-54.1,"fields":fields});
        let ts = 1_796_944_675_479;
        let id = db.insert_itc_packet(ts + 30, ts, &msg).unwrap();
        let find = |link_type, id| {
            db.itc_packets(&PacketQuery {
                link_type,
                id,
                limit: 10,
                ..Default::default()
            })
            .unwrap()
            .items
        };
        let mut back = find(None, Some("49aaaa"));
        assert_eq!(back.len(), 1);
        let b = back[0].as_object_mut().unwrap();
        assert_eq!(b.remove("id"), Some(json!(id)));
        assert_eq!(b.remove("ts_ms"), Some(json!(ts)));
        assert_eq!(b.remove("rx_ms"), Some(json!(ts + 30)));
        assert_eq!(Value::Object(b.clone()), msg);
        // the ID is searched in the payload, then checked in the fields
        assert!(find(None, Some("aaaa04")).is_empty());
        assert!(find(Some(1), None).is_empty());
        assert_eq!(id_bytes("780299901203"), 780299901203u64.to_be_bytes()[3..]);
        // an off-grid frequency keeps its Hz
        assert_eq!(hz_of(channel_of(220_700_000)), 220_700_000);
        assert_eq!(channel_of(220_712_500), 125);
    }

    /// fredd before 0.11.0 split a 0x07 body into a 4-byte payload and a 4-byte tail; the stored
    /// blobs read back as one 8-byte payload with the base timing fields.
    #[test]
    fn stored_base_timing_packets_are_parsed_again() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let old = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":10,
            "payload":"480ff1b7","tail":"00077100","rs":[3]});
        let new = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":10,
            "payload":"480ff1b800057100","tail":"","rs":[0]});
        let odd = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":14,
            "payload":"480ff1b80005710011","tail":"aabbccdd","rs":[0, 0]});
        for (t, m) in [(1, &old), (2, &new), (3, &odd)] {
            db.insert_itc_packet(t, t, m).unwrap();
        }
        let q = PacketQuery {
            link_type: Some(7),
            limit: 10,
            ..Default::default()
        };
        let back = db.itc_packets(&q).unwrap().items;
        let f = |i: usize| &back[i]["fields"];
        // newest first
        assert_eq!(f(2)["kind"], "base_timing");
        assert_eq!(back[2]["payload"], "480ff1b700077100");
        assert_eq!(back[2]["tail"], "");
        assert_eq!(
            (f(2)["seq"]["v"].as_i64(), f(2)["offset_ms"]["v"].as_i64()),
            (Some(0xb7), Some(28))
        );
        assert_eq!(f(2)["base_id"]["v"], "480ff1");
        assert_eq!(f(1)["seq"]["v"].as_i64(), Some(0xb8));
        assert_eq!(f(1)["local_channel"]["v"].as_i64(), Some(113));
        // other lengths stay raw
        assert_eq!(f(0)["kind"], "raw");
        assert_eq!(back[0]["tail"], "aabbccdd");
        assert_eq!(back[0]["link_type_name"], "base_timing");
    }

    #[test]
    fn id_at_splits_the_packets_at_a_time() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        assert_eq!(id_at(&db.conn, 5).unwrap(), 0);
        let m = json!({"channel_hz":220712500,"mode":"HR","link_type":2,"len":3,"payload":"00"});
        for t in [10, 20, 20, 30, 40] {
            db.insert_itc_packet(t, t, &m).unwrap();
        }
        db.conn
            .execute("DELETE FROM itc_packets WHERE id = 2", [])
            .unwrap();
        let count =
            |sql: &str, v: i64| -> i64 { db.conn.query_row(sql, [v], |r| r.get(0)).unwrap() };
        for t in [0, 10, 15, 20, 25, 40, 41] {
            let b = id_at(&db.conn, t).unwrap();
            assert_eq!(
                count("SELECT COUNT(*) FROM itc_packets WHERE id >= ?1", b),
                count("SELECT COUNT(*) FROM itc_packets WHERE ts_ms >= ?1", t),
                "t {t}"
            );
        }
    }

    #[test]
    fn a_0_10_1_database_is_converted_in_place() {
        let path =
            std::env::temp_dir().join(format!("fredhub-itc-0101-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let c = Connection::open(&path).unwrap();
            // the 0.10.1 tables that change
            c.execute_batch(
                "CREATE TABLE itc_packets (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL, rx_ms INTEGER NOT NULL,
                   station TEXT, name TEXT, channel_hz INTEGER NOT NULL, mode TEXT NOT NULL, link_type INTEGER NOT NULL,
                   len INTEGER NOT NULL, payload TEXT NOT NULL, tail TEXT, level_dbfs REAL, freq_offset_hz REAL, msg TEXT NOT NULL);
                 CREATE INDEX itc_packets_ts ON itc_packets(ts_ms);
                 CREATE INDEX itc_packets_type ON itc_packets(link_type, ts_ms);
                 CREATE TABLE itc_packet_ids (packet_id INTEGER NOT NULL, id TEXT NOT NULL, ts_ms INTEGER NOT NULL);
                 CREATE TABLE itc_sightings (ts_ms INTEGER NOT NULL, radio_id TEXT NOT NULL, base_id TEXT,
                   channel_hz INTEGER NOT NULL, link_type INTEGER NOT NULL, offset INTEGER, packet_id INTEGER NOT NULL);
                 CREATE INDEX itc_sightings_ts ON itc_sightings(ts_ms);",
            )
            .unwrap();
            c.execute_batch(crate::itc::SCHEMA).unwrap();
            c.execute_batch(
                "INSERT INTO itc_model VALUES ('version', 1), ('cursor', 9);
                 INSERT INTO itc_locos (radio_id, railroad, number, address, first_ms, last_ms, packets, source)
                   VALUES ('49aaaa', 'xx', '100', 'l.xx.xx+100', 1, 2, 3, 'import');
                 INSERT INTO itc_sightings VALUES (1, '49aaaa', '48aa01', 220712500, 5, 12, 9);",
            )
            .unwrap();
            let msg = json!({"schema":1,"type":"itc_packet","time":"2026-12-10T23:17:55.479Z","channel_hz":220712500,
                "mode":"FR","link_type":5,"len":18,"payload":"48aa01fd00040000c100000049aaaa04","tail":"","rs":[0,0]});
            c.execute(
                "INSERT INTO itc_packets (id, ts_ms, rx_ms, channel_hz, mode, link_type, len, payload, msg)
                 VALUES (9, 1000, 1100, 220712500, 'FR', 5, 18, '', ?1)",
                [msg.to_string()],
            )
            .unwrap();
        }
        let mut db = Db::open(path.to_str().unwrap(), 120_000).unwrap();
        assert!(!has_column(&db.conn, "itc_packets", "msg").unwrap());
        assert!(!has_column(&db.conn, "itc_sightings", "offset").unwrap());
        let gone: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('itc_packet_ids', 'itc_packets_v1', 'itc_packets_ts')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(gone, 0);
        // the imported locomotive is kept; the model starts again from the stored packets
        assert_eq!(
            db.itc_binding_at("49aaaa", 5).unwrap().unwrap().source,
            "import"
        );
        assert_eq!(db.itc_model_prepare().unwrap(), 0);
        let q = PacketQuery {
            since: Some(0),
            limit: 10,
            ..Default::default()
        };
        let p = db.itc_packets(&q).unwrap().items;
        assert_eq!(
            (p.len(), p[0]["id"].as_i64(), p[0]["rx_ms"].as_i64()),
            (1, Some(9), Some(1100))
        );
        assert_eq!(db.itc_model_catch_up(0, 10, 600_000).unwrap(), (9, 1));
        let v = db.itc_visits(Some("49aaaa"), None, None, 1, 10).unwrap();
        assert_eq!(v[0]["loco"]["number"], "100");
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    /// 30,000 packets in 10 days: type 5 on two channels, a type 6 packet each 1,000, and a radio
    /// that is heard on the first and the last day only.
    fn ten_days() -> Db {
        let d = Db::open(":memory:", 120_000).unwrap();
        d.conn.execute_batch("BEGIN").unwrap();
        for i in 0..30_000i64 {
            let radio = if i % 100 == 7 && !(3_000..27_000).contains(&i) {
                "49bbbb"
            } else {
                "49aaaa"
            };
            let t = i * 28_800;
            let m = json!({"channel_hz": if i % 3_000 == 5 { 220_712_500 } else { 220_137_500 }, "mode": "FR",
                "link_type": if i % 1_000 == 9 { 6 } else { 5 }, "len": 18,
                "payload": format!("48aa01fd00040000c1000000{radio}04")});
            insert(&d.conn, None, t, t, &m).unwrap();
        }
        d.conn.execute_batch("COMMIT").unwrap();
        d
    }

    #[test]
    fn a_search_goes_back_one_day_for_each_page() {
        let d = ten_days();
        let all = |q: PacketQuery| {
            let (mut q, mut n, mut pages, mut last) = (q, 0, 0, i64::MAX);
            loop {
                let p = d.itc_packets(&q).unwrap();
                for m in &p.items {
                    let id = m["id"].as_i64().unwrap();
                    assert!(id < last, "newest first, each one once");
                    last = id;
                }
                (n, pages) = (n + p.items.len(), pages + 1);
                match p.next_before {
                    Some(b) => q.before = Some(b),
                    None => return (n, pages),
                }
            }
        };
        let q = |link_type, channel_hz, id, since| PacketQuery {
            link_type,
            channel_hz,
            since,
            id,
            before: None,
            limit: 50,
        };
        // 30 packets on the first day and 30 on the last: pages without packets lie between
        assert_eq!(all(q(None, None, Some("49bbbb"), None)).0, 60);
        let first = d.itc_packets(&q(None, None, Some("49bbbb"), None)).unwrap();
        assert_eq!(first.items.len(), 30);
        let day2 = PacketQuery {
            before: first.next_before,
            ..q(None, None, Some("49bbbb"), None)
        };
        let day2 = d.itc_packets(&day2).unwrap();
        assert!(day2.items.is_empty() && day2.next_before.is_some());
        assert_eq!(all(q(None, Some(220_712_500), None, None)).0, 10);
        assert_eq!(all(q(Some(5), Some(220_712_500), None, None)).0, 10);
        // with a start time, one page has all of it
        assert_eq!(all(q(None, Some(220_712_500), None, Some(0))), (10, 1));
        // a type with few packets: all of it at once
        assert_eq!(all(q(Some(6), None, None, None)), (30, 1));
        assert_eq!(all(q(Some(6), Some(220_137_500), None, None)), (30, 1));
        assert_eq!(all(q(Some(6), None, None, Some(15_000 * 28_800))), (15, 1));
        assert_eq!(all(q(Some(5), None, None, None)).0, 29_970);
        assert_eq!(all(q(None, None, None, None)), (30_000, 601));
    }

    #[test]
    fn old_packets_go_in_small_steps() {
        let mut d = Db::open(":memory:", 120_000).unwrap();
        d.conn.execute_batch("BEGIN").unwrap();
        for i in 0..4_000i64 {
            let ty = [1, 3, 5, 51, 52, 112][i as usize % 6];
            // (some packets come out of order)
            let t = 10_000 + i * 10 - if i % 50 == 0 { 95 } else { 0 };
            let m = json!({"channel_hz": 220_137_500, "mode": "FR", "link_type": ty, "len": 2, "payload": "00"});
            let id = insert(&d.conn, None, t, t, &m).unwrap();
            if ty > 50 && ty < 100 && i % 7 == 0 {
                d.conn
                    .execute(
                        "INSERT INTO itc_wayside_changes (wiu, ts_ms, packet_id, link_type, status, devices, changed)
                         VALUES ('x', ?1, ?2, ?3, '', '[]', '[]')",
                        params![t, id, ty],
                    )
                    .unwrap();
            }
        }
        d.conn.execute_batch("COMMIT").unwrap();
        let left = |d: &Db| -> Vec<i64> {
            let mut st = d
                .conn
                .prepare("SELECT id FROM itc_packets ORDER BY id")
                .unwrap();
            let v = st.query_map([], |r| r.get(0)).unwrap();
            v.collect::<rusqlite::Result<_>>().unwrap()
        };
        let mut from = i64::MIN;
        for raw in [20_000, 30_000, 45_000] {
            let cutoff = raw - 15_000;
            let cut = id_at(&d.conn, cutoff).unwrap();
            let expect: Vec<i64> = {
                let mut st = d
                    .conn
                    .prepare(
                        "SELECT id FROM itc_packets p WHERE id >= ?2 AND (link_type = 112 OR ts_ms >= ?1
                         OR id IN (SELECT packet_id FROM itc_wayside_changes)) ORDER BY id",
                    )
                    .unwrap();
                let v = st.query_map([raw, cut], |r| r.get(0)).unwrap();
                v.collect::<rusqlite::Result<_>>().unwrap()
            };
            let mut p = ItcPrune::new(cutoff, raw, from);
            p.step = 37;
            let mut before = left(&d).len();
            while d.prune_itc_step(&mut p).unwrap() {
                let n = left(&d).len();
                assert!(before - n <= 37);
                before = n;
            }
            assert_eq!(left(&d), expect);
            from = raw - 1_000;
        }
        assert!(!left(&d).is_empty());
    }
}
