//! The Playback page's data (`GET /api/playback`): the trains and the signals of one line over at most
//! a day, from the stored train records and signal changes. No table of its own.
//!
//! The answer has evidence only: the times when the front (`points`) and the rear (`rear`) of a train
//! were at a signal site. The page moves a train between two of them and says that this is estimated
//! (js/playback-model.js). Nothing here goes past the first or the last evidence of a train.

use crate::db::Db;
use crate::itc_stats::BUCKET_MS;
use crate::train_list;
use crate::train_model::{station_on_lines, way, Inputs};
use crate::waysides_page::{parse_line, LaneState};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

/// The longest range of one answer.
pub const MAX_RANGE_MS: i64 = 24 * 3_600_000;
/// The most trains in one answer: the newest ones stay.
pub const MAX_TRAINS: usize = 500;
/// The most stored records that one answer reads (trains and the others).
const MAX_RECORDS: usize = 3_000;
/// The most signal changes read for one signal site: the newest ones stay.
const MAX_CHANGES: usize = 2_000;
/// The front was at the site at the stored time when the signal change was heard at most this long
/// after it could have come (as `RETIME_MS` of the train model). Else the time is an estimate.
const SURE_S: i64 = 8;

/// The parts of [from, to] without an entry in `have` (starts of 10-minute buckets, in order). A bucket
/// counts only when all of it is inside the range: the newest one is not complete yet.
fn gaps(have: &[i64], from: i64, to: i64) -> Vec<[i64; 2]> {
    let mut out: Vec<[i64; 2]> = Vec::new();
    let mut b = from.div_euclid(BUCKET_MS) * BUCKET_MS;
    if b < from {
        b += BUCKET_MS;
    }
    while b + BUCKET_MS <= to {
        if have.binary_search(&b).is_err() {
            match out.last_mut() {
                Some(g) if g[1] == b => g[1] = b + BUCKET_MS,
                _ => out.push([b, b + BUCKET_MS]),
            }
        }
        b += BUCKET_MS;
    }
    out
}

/// A record as the page needs it, or None when nothing of the train itself was heard in the range.
/// `on_line`: its signal sites are on the line of the answer.
fn train(r: &Value, on_line: bool, since: i64, until: i64) -> Option<Value> {
    let ws: Vec<&Value> = r["waysides"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| w["wiu"].is_string() && w["head_ms"].is_i64())
        .collect();
    let points: Vec<Value> = ws
        .iter()
        .map(|w| {
            let sure =
                w["head_heard_ms"].is_null() && w["head_window_s"].as_i64().unwrap_or(0) <= SURE_S;
            json!({"ms": w["head_ms"], "wiu": w["wiu"], "sure": sure})
        })
        .collect();
    // a clear that is the rear: the rear is then at the next site, when no site is missing between them
    let rear: Vec<Value> = ws
        .windows(2)
        .filter(|p| p[0]["clear_rear"] == true)
        .filter(|p| match (p[0]["group"].as_i64(), p[1]["group"].as_i64()) {
            (Some(a), Some(b)) => (a - b).abs() == 1,
            _ => false,
        })
        .filter(|p| p[0]["clear_ms"].as_i64() >= p[1]["head_ms"].as_i64())
        .map(|p| json!({"ms": p[0]["clear_ms"], "wiu": p[1]["wiu"]}))
        .collect();
    // when the train itself was heard. Not the visits of its locomotives: a radio can stay near for hours
    let mut heard: Vec<Value> = Vec::new();
    let mut add = |src: &str, a: Option<i64>, b: Option<i64>| {
        if let (Some(a), Some(b)) = (a, b) {
            if b >= since && a <= until {
                heard.push(json!({"source": src, "start_ms": a, "end_ms": b}));
            }
        }
    };
    let times = |v: &[Value]| -> Vec<i64> { v.iter().filter_map(|p| p["ms"].as_i64()).collect() };
    let t: Vec<i64> = times(&points).into_iter().chain(times(&rear)).collect();
    add("itc", t.iter().min().copied(), t.iter().max().copied());
    let e = &r["eot"];
    add(
        e["source"].as_str().unwrap_or("eot"),
        e["start_ms"].as_i64(),
        e["end_ms"].as_i64(),
    );
    let d = &r["dpu"];
    add("dpu", d["start_ms"].as_i64(), d["end_ms"].as_i64());
    if heard.is_empty() {
        return None;
    }
    // the locomotive that names the train, as on the other pages: a likely one with a number first
    let locos: &[Value] = r["locos"].as_array().map_or(&[], |v| v);
    let numbered = || locos.iter().filter(|l| l["number"].is_string());
    let l = numbered()
        .find(|l| l["confidence"] != "possible")
        .or_else(|| numbered().next())
        .or(locos.first())
        .unwrap_or(&Value::Null);
    Some(json!({
        "id": r["id"],
        "class": train_list::class(r),
        "direction": {"value": r["direction"]["value"], "towards": r["direction"]["towards"]},
        "lead": l.is_object().then(|| json!({"radio_id": l["radio_id"], "number": l["number"],
            "railroad": l["railroad"], "confidence": l["confidence"]})),
        "locos": locos.len(),
        "unit_addr": r["unit_addr"],
        "heard": heard,
        "points": if on_line { points } else { vec![] },
        "rear": if on_line { rear } else { vec![] },
    }))
}

impl Db {
    /// The oldest stored time of a message or a signal change; None in an empty database.
    fn data_from(&self) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MIN(t) FROM (SELECT MIN(ts_ms) AS t FROM frames UNION ALL SELECT MIN(ts_ms) FROM dpu_messages
             UNION ALL SELECT MIN(ts_ms) FROM itc_wayside_changes UNION ALL SELECT MIN(bucket_ms) FROM itc_stat_buckets)",
            [],
            |r| r.get(0),
        )?)
    }

    /// The states of one signal site over the range, oldest first: `[ms, rising, falling, all]`, the most
    /// restrictive signal of each side and of all. The first one is the last state before the range, with
    /// its own time. True: there were more changes than [`MAX_CHANGES`], and the oldest are left out.
    fn site_states(
        &self,
        wiu: &str,
        line: Option<&crate::train_model::Line>,
        since: i64,
        until: i64,
    ) -> Result<(Vec<Value>, bool)> {
        let mut q = self.conn.prepare_cached(
            "SELECT ts_ms, devices FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms >= ?2 AND ts_ms <= ?3
             ORDER BY ts_ms DESC, id DESC LIMIT ?4",
        )?;
        let mut rows: Vec<(i64, String)> = q
            .query_map(params![wiu, since, until, MAX_CHANGES as i64 + 1], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let more = rows.len() > MAX_CHANGES;
        if more {
            rows.truncate(MAX_CHANGES);
        } else {
            let before = self
                .conn
                .prepare_cached(
                    "SELECT ts_ms, devices FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms < ?2
                     ORDER BY ts_ms DESC, id DESC LIMIT 1",
                )?
                .query_row(params![wiu, since], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            rows.extend(before);
        }
        let mut seen: HashMap<&str, [Option<&'static str>; 3]> = HashMap::new();
        let mut last = None;
        let mut out = Vec::new();
        for (ts, devices) in rows.iter().rev() {
            let s = *seen.entry(devices).or_insert_with(|| {
                let s = LaneState::of(Some(devices), line, wiu);
                [s.rising, s.falling, s.all]
            });
            if last != Some(s) {
                out.push(json!([ts, s[0], s[1], s[2]]));
                last = Some(s);
            }
        }
        Ok((out, more))
    }

    /// Playback of one line over [since, until] (the caller keeps it at [`MAX_RANGE_MS`]). `line`:
    /// `railroad:line` or `line`; default: the line of the station, else the one with the most signal
    /// sites. None: no such line. Without any line, `line` is null and the trains have no points.
    pub fn playback(
        &self,
        line: Option<&str>,
        station: Option<(f64, f64)>,
        since: i64,
        until: i64,
    ) -> Result<Option<Value>> {
        let lines = self.wayside_lines(station)?;
        let info = match line.filter(|s| !s.is_empty()) {
            None => lines.first(),
            Some(s) => {
                let hit = parse_line(s).and_then(|(rr, l)| {
                    lines
                        .iter()
                        .find(|v| v["line"] == l && rr.map_or(true, |rr| v["railroad"] == rr))
                });
                if hit.is_none() {
                    return Ok(None);
                }
                hit
            }
        };
        let key = info.map(|v| (v["railroad"].as_i64(), v["line"].as_i64()));
        let inp = Inputs {
            lines: self.itc_lines()?,
            waysides: self.model_waysides()?,
            station,
            ..Default::default()
        };
        let li = inp
            .lines
            .iter()
            .position(|l| key == Some((Some(l.railroad), Some(l.line))));
        let data = li.map(|i| &inp.lines[i]);
        let r2 = |x: f64| (x * 100.0).round() / 100.0;

        let mut cut_signals = false;
        let mut sites = Vec::new();
        if let Some((rr, l)) = key {
            let mut q = self.conn.prepare_cached(
                "SELECT wiu, name, milepost, grp, lat, lon, last_ms FROM sites_used
                 WHERE railroad IS ?1 AND line IS ?2 ORDER BY grp, wiu",
            )?;
            type Row = (
                String,
                Option<String>,
                Option<f64>,
                Option<i64>,
                Option<f64>,
                Option<f64>,
                Option<i64>,
            );
            let rows: Vec<Row> = q
                .query_map(params![rr, l], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            for (wiu, name, mp, group, lat, lon, last_ms) in rows {
                let (states, more) = self.site_states(&wiu, data, since, until)?;
                cut_signals |= more;
                // miles are on one scale only with the line data (its milepost equations)
                let cont = mp.zip(data).map(|(m, l)| r2(l.cont(m)));
                sites.push(json!({"wiu": wiu, "name": name, "milepost": mp, "mp_cont": cont, "group": group,
                    "lat": lat, "lon": lon, "last_ms": last_ms, "states": states}));
            }
        }

        let mut q = self.conn.prepare_cached(
            "SELECT id, record FROM train_records WHERE end_ms >= ?1 AND start_ms <= ?2
             ORDER BY end_ms DESC, id DESC LIMIT ?3",
        )?;
        let rows = q.query_map(params![since, until, MAX_RECORDS as i64 + 1], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut trains = Vec::new();
        let mut others: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut other_lines: BTreeMap<(i64, i64), usize> = BTreeMap::new();
        let mut cut_trains = false;
        for (n, row) in rows.enumerate() {
            if n >= MAX_RECORDS {
                cut_trains = true;
                break;
            }
            let (id, text) = row?;
            let Ok(mut r) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            r["id"] = json!(id);
            let class = train_list::class(&r);
            if !matches!(class, "train" | "dpu_only") {
                *others.entry(class).or_default() += 1;
                continue;
            }
            let at = (r["line"]["railroad"].as_i64(), r["line"]["line"].as_i64());
            let on_line = key == Some(at);
            let Some(t) = train(&r, on_line, since, until) else {
                continue;
            };
            if let ((Some(rr), Some(l)), false) = (at, on_line) {
                *other_lines.entry((rr, l)).or_default() += 1;
                continue;
            }
            if trains.len() == MAX_TRAINS {
                cut_trains = true;
                break;
            }
            trains.push(t);
        }
        trains.sort_by_key(|t| {
            let start = |h: &Value| h["start_ms"].as_i64();
            t["heard"]
                .as_array()
                .and_then(|h| h.iter().filter_map(start).min())
        });

        let data_from = self.data_from()?;
        let have: Vec<i64> = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT bucket_ms FROM itc_stat_buckets WHERE bucket_ms > ?1 AND bucket_ms <= ?2 ORDER BY bucket_ms",
            )?
            .query_map(params![since - BUCKET_MS, until], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let from = data_from.map_or(until, |d| d.max(since));
        let station_mp = station_on_lines(&inp)
            .into_iter()
            .find(|s| Some(s.line) == li)
            .map(|s| r2(s.mp));
        let label = |rr: i64, l: i64| {
            lines
                .iter()
                .find(|v| v["railroad"] == rr && v["line"] == l)
                .map_or(json!(format!("line {l}")), |v| v["label"].clone())
        };
        let line_v = info.map(|v| {
            json!({"key": v["key"], "label": v["label"], "railroad": v["railroad"], "line": v["line"],
                "line_data": data.is_some(), "rising": v["rising"], "falling": v["falling"],
                "first_signal": data.map(|l| way(l.first_signal_rising)), "station_mp_cont": station_mp,
                "equations": data.map(|l| l.equations.iter().map(|(b, a)| json!({"back": b, "ahead": a})).collect::<Vec<_>>())})
        });
        Ok(Some(json!({
            "since_ms": since,
            "until_ms": until,
            "data_from_ms": data_from,
            "line": line_v,
            "lines": lines.iter().map(|v| json!({"key": v["key"], "label": v["label"], "waysides": v["waysides"],
                "station": v["station"]})).collect::<Vec<_>>(),
            "waysides": sites,
            "trains": trains,
            "other_lines": other_lines.iter().map(|((rr, l), n)| json!({"key": format!("{rr}:{l}"),
                "label": label(*rr, *l), "trains": n})).collect::<Vec<_>>(),
            "others": others,
            "itc_gaps": gaps(&have, from, until),
            "truncated": {"trains": cut_trains, "signals": cut_signals},
        })))
    }
}

#[cfg(test)]
mod tests;
