//! The Waysides page's history (A11, 0.18.0; docs/technical/web-ui.md "Signals").
//!
//! `GET /api/itc/waysides/history?line=&since=&until=` gives the changes of every wayside of one
//! line in one call (instead of one `/api/itc/waysides/{wiu}` call per wayside), with what the
//! page draws from them:
//! - per wayside its aspect `segments` over the range: the most restrictive aspect of the
//!   signals facing each way (the imported line data) and of all its signals;
//! - the trains that passed (`passages`): head and block clear at each wayside, from the stored
//!   records. A block clear more than 3 times the median delay of the train's clears after the
//!   head (at least 10 min) is `late`: the signal behind stayed at stop for something else (a
//!   following train, a held route). `clear_rear` is what the train model says: whether the clear
//!   is the rear passing ([`crate::train_model::rear_clears`], which has more rules than `late`). The page
//!   uses `clear_rear`, and `late` only for its texts and for an old record without `clear_rear`.
//!   The record spans and the join rules do not change here.

use crate::db::Db;
use crate::itc::CHANGE_COLS;
use crate::train_model::{station_on_line, station_on_lines, way, Inputs, Line};
use anyhow::Result;
use fredhub_core::itc::codes;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const MIN: i64 = 60_000;
const H: i64 = 60 * MIN;
/// The longest range one call gives: 7 days and a margin.
pub const MAX_RANGE_MS: i64 = 8 * 24 * H;
/// The range when the call gives no `since`.
pub const DEFAULT_RANGE_MS: i64 = 2 * H;
/// A record anchored this long before the range can still have a (late) block clear in it.
const CLEAR_LOOKBACK_MS: i64 = 12 * H;
/// Late block clears: more than this many times the median delay after the head...
pub const LATE_FACTOR: f64 = 3.0;
/// ... and at least this long (s).
pub const LATE_MIN_S: f64 = 600.0;

/// A block clear later than this after the head (s) is not the rear passing: 3 times the median
/// delay of the train's block clears, at least 10 minutes (as `lateClearS` of the Train page).
pub fn late_clear_s(delays: &[f64]) -> f64 {
    let mut d: Vec<f64> = delays.iter().copied().filter(|x| *x >= 0.0).collect();
    d.sort_by(f64::total_cmp);
    let med = d.get(d.len() / 2).copied().unwrap_or(0.0);
    (LATE_FACTOR * med).max(LATE_MIN_S)
}

/// Aspect class of a signal (the design's aspect colours and shapes): `none` when no code was
/// heard, `unknown` for a code the railroad's table does not name.
pub fn aspect_class(code: Option<i64>, aspect: Option<&str>) -> &'static str {
    if code.is_none() {
        return "none";
    }
    match aspect.unwrap_or("") {
        "clear" => "clear",
        "approach" | "middle" => "approach",
        "restricting" => "restricting",
        "stop" => "stop",
        "dark" => "dark",
        a if a.starts_with("diverging") => "diverging",
        _ => "unknown",
    }
}

fn rank(c: &str) -> u8 {
    match c {
        "dark" | "unknown" => 1,
        "clear" => 2,
        "diverging" => 3,
        "approach" => 4,
        "restricting" => 5,
        "stop" => 6,
        _ => 0,
    }
}

/// The most restrictive class (the first of equals); None when there is none.
fn worst(it: impl Iterator<Item = &'static str>) -> Option<&'static str> {
    it.fold(None, |a, c| match a {
        Some(a) if rank(a) >= rank(c) => Some(a),
        _ => Some(c),
    })
}

/// Which way signal `i` (from 0) of a wayside faces ([`Line::signal_rising`], as the wayside
/// tracks use it). None without line data.
pub fn facing(line: Option<&Line>, wiu: &str, i: usize) -> Option<&'static str> {
    line.map(|l| way(l.signal_rising(wiu, i)))
}

/// One device of a stored change, as much as the lanes need (borrowed from the stored text).
#[derive(serde::Deserialize)]
struct Dev<'a> {
    #[serde(borrow)]
    device: std::borrow::Cow<'a, str>,
    code: Option<i64>,
    #[serde(borrow)]
    aspect: Option<std::borrow::Cow<'a, str>>,
}

/// The lane's look for one set of devices: signal codes, and the most restrictive aspect
/// facing each way and overall. `heard` false before the wayside's first state.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneState {
    pub heard: bool,
    pub rising: Option<&'static str>,
    pub falling: Option<&'static str>,
    pub all: Option<&'static str>,
    pub codes: Vec<Option<i64>>,
}

impl LaneState {
    /// From a change's stored `devices` text (None: not heard yet).
    pub fn of(devices: Option<&str>, line: Option<&Line>, wiu: &str) -> LaneState {
        let devs: Vec<Dev> = devices
            .and_then(|d| serde_json::from_str(d).ok())
            .unwrap_or_default();
        let sigs: Vec<&Dev> = devs.iter().filter(|d| d.device == "signal").collect();
        let cls: Vec<&'static str> = sigs
            .iter()
            .map(|d| aspect_class(d.code, d.aspect.as_deref()))
            .collect();
        let side = |f: &str| {
            worst(
                cls.iter()
                    .enumerate()
                    .filter(|(i, _)| facing(line, wiu, *i) == Some(f))
                    .map(|(_, c)| *c),
            )
        };
        LaneState {
            heard: devices.is_some(),
            rising: side("rising"),
            falling: side("falling"),
            all: worst(cls.iter().copied()),
            codes: sigs.iter().map(|d| d.code).collect(),
        }
    }

    fn json(&self, start: i64, end: i64) -> Value {
        json!({"start_ms": start, "end_ms": end, "heard": self.heard, "rising": self.rising,
            "falling": self.falling, "all": self.all, "codes": self.codes})
    }
}

/// A wayside's lane over [since, until]: stretches of time with the same signal codes, each
/// with its most restrictive aspect facing each way and overall. `before`: the devices of the
/// last change before the range (the state at `since`); `changes`: (time, devices) of the
/// range's changes, oldest first. A change of switches only does not start a stretch.
pub fn segments(
    before: Option<&str>,
    changes: &[(i64, &str)],
    since: i64,
    until: i64,
    line: Option<&Line>,
    wiu: &str,
) -> Vec<Value> {
    let mut out: Vec<(i64, i64, LaneState)> = Vec::new();
    let push = |out: &mut Vec<(i64, i64, LaneState)>, start: i64, end: i64, st: &LaneState| {
        if let Some(last) = out.last_mut() {
            if last.1 == start && last.2 == *st {
                last.1 = end;
                return;
            }
        }
        out.push((start, end, st.clone()));
    };
    // a wayside shows few states, again and again: read each text once
    let mut seen: HashMap<&str, LaneState> = HashMap::new();
    let mut cur = LaneState::of(before, line, wiu);
    let mut start = since;
    for &(ts, devices) in changes {
        let ts = ts.clamp(since, until);
        let next = seen
            .entry(devices)
            .or_insert_with(|| LaneState::of(Some(devices), line, wiu))
            .clone();
        if next == cur {
            continue;
        }
        if ts > start {
            push(&mut out, start, ts, &cur);
        }
        cur = next;
        start = ts;
    }
    if until > start || out.is_empty() {
        push(&mut out, start, until.max(start), &cur);
    }
    out.iter().map(|(a, b, s)| s.json(*a, *b)).collect()
}

/// A stored change as read for the history: the columns of [`CHANGE_COLS`], text unparsed.
struct RawChange {
    ts_ms: i64,
    link_type: i64,
    status: String,
    devices: String,
    changed: String,
    packet_id: Option<i64>,
}

impl RawChange {
    fn row(r: &rusqlite::Row) -> rusqlite::Result<RawChange> {
        Ok(RawChange {
            ts_ms: r.get(0)?,
            link_type: r.get(1)?,
            status: r.get(2)?,
            devices: r.get(3)?,
            changed: r.get(4)?,
            packet_id: r.get(5)?,
        })
    }

    /// As [`crate::itc::change_json`] gives it, the stored JSON texts passed through.
    fn out(self) -> ChangeOut {
        let raw = |s: String| RawValue::from_string(s).unwrap_or_else(|_| null_raw());
        ChangeOut {
            ts_ms: self.ts_ms,
            link_type: self.link_type,
            status: self.status,
            devices: raw(self.devices),
            changed: raw(self.changed),
            packet_id: self.packet_id,
        }
    }
}

fn null_raw() -> Box<RawValue> {
    RawValue::from_string("null".into()).unwrap()
}

/// One change in the history (the fields of `/api/itc/waysides/{wiu}`'s history).
#[derive(Serialize)]
pub struct ChangeOut {
    ts_ms: i64,
    link_type: i64,
    status: String,
    devices: Box<RawValue>,
    changed: Box<RawValue>,
    packet_id: Option<i64>,
}

/// One wayside of the history: its fields, lanes and (unless left out) changes.
#[derive(Serialize)]
pub struct WaysideOut {
    #[serde(flatten)]
    info: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<Option<ChangeOut>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<Vec<ChangeOut>>,
}

/// The answer of `/api/itc/waysides/history` (A11).
#[derive(Serialize)]
pub struct History {
    pub line: Value,
    pub lines: Vec<Value>,
    pub since_ms: i64,
    pub until_ms: i64,
    pub late_clear: Value,
    pub waysides: Vec<WaysideOut>,
    pub passages: Vec<Value>,
    pub trains: Vec<Value>,
}

fn late_clear_json() -> Value {
    json!({"factor": LATE_FACTOR, "min_s": LATE_MIN_S})
}

/// "802:999" -> (Some(802), 999); "999" -> (None, 999).
pub fn parse_line(s: &str) -> Option<(Option<i64>, i64)> {
    match s.split_once(':') {
        Some((rr, l)) => Some((Some(rr.trim().parse().ok()?), l.trim().parse().ok()?)),
        None => Some((None, s.trim().parse().ok()?)),
    }
}

impl Db {
    /// Every line with waysides (heard or imported), most waysides first: `key`
    /// ("railroad:line"), `railroad`, `line`, `waysides`, `label` (the waysides' most common
    /// subdivision, else "line N"), `line_data` (imported), `line_pack` (that is
    /// from a data pack) and `station` (the station's line).
    pub fn wayside_lines(&self, station: Option<(f64, f64)>) -> Result<Vec<Value>> {
        let lines = self.itc_lines()?;
        let inp = Inputs {
            lines: lines.clone(),
            waysides: self.model_waysides()?,
            station,
            ..Default::default()
        };
        let st = station_on_line(&inp).map(|s| (lines[s.line].railroad, lines[s.line].line));
        let mut q = self.conn.prepare_cached(
            "SELECT railroad, line, COUNT(*),
                (SELECT subdivision FROM sites_used w2 WHERE w2.railroad = w.railroad AND w2.line = w.line
                   AND subdivision IS NOT NULL AND subdivision != '' GROUP BY subdivision ORDER BY COUNT(*) DESC LIMIT 1)
             FROM sites_used w WHERE railroad IS NOT NULL AND line IS NOT NULL
             GROUP BY railroad, line ORDER BY COUNT(*) DESC, railroad, line",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let packs: HashSet<(i64, i64)> = self
            .conn
            .prepare_cached("SELECT railroad, line FROM lines_used WHERE pack")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out: Vec<Value> = rows
            .into_iter()
            .map(|(rr, l, n, sub)| {
                let data = lines.iter().find(|x| x.railroad == rr && x.line == l);
                json!({"key": format!("{rr}:{l}"), "railroad": rr, "line": l, "waysides": n,
                    "label": sub.unwrap_or_else(|| format!("line {l}")),
                    "line_data": data.is_some(), "line_pack": packs.contains(&(rr, l)), "station": st == Some((rr, l)),
                    "rising": data.map(|d| d.rising.clone()), "falling": data.map(|d| d.falling.clone())})
            })
            .collect();
        // the station's line first
        out.sort_by_key(|v| v["station"] != true);
        Ok(out)
    }

    /// A11: the changes of every wayside of a line over [since, until], newest first per
    /// wayside as `/api/itc/waysides/{wiu}` gives them, with the lanes and the trains that
    /// passed. `line`: "railroad:line" or "line" (default: the station's line, else the line
    /// with the most waysides); `wiu`: that wayside alone (its line). None: no such line or
    /// wayside.
    pub fn wayside_history(
        &self,
        line: Option<&str>,
        wiu: Option<&str>,
        station: Option<(f64, f64)>,
        since: i64,
        until: i64,
        with_changes: bool,
    ) -> Result<Option<History>> {
        let lines = self.wayside_lines(station)?;
        let key = match (wiu, line.filter(|s| !s.is_empty())) {
            (Some(w), _) => {
                let Some((rr, l)) = self
                    .conn
                    .query_row(
                        "SELECT railroad, line FROM sites_used WHERE wiu = ?1",
                        [w],
                        |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)),
                    )
                    .optional()?
                else {
                    return Ok(None);
                };
                (rr, l)
            }
            (None, Some(s)) => {
                let Some((rr, l)) = parse_line(s) else {
                    return Ok(None);
                };
                let hit = lines
                    .iter()
                    .find(|v| v["line"] == l && rr.map_or(true, |rr| v["railroad"] == rr));
                match hit {
                    Some(v) => (v["railroad"].as_i64(), v["line"].as_i64()),
                    None => return Ok(None),
                }
            }
            (None, None) => match lines.first() {
                Some(v) => (v["railroad"].as_i64(), v["line"].as_i64()),
                None => {
                    return Ok(Some(History {
                        line: Value::Null,
                        lines: vec![],
                        since_ms: since,
                        until_ms: until,
                        late_clear: late_clear_json(),
                        waysides: vec![],
                        passages: vec![],
                        trains: vec![],
                    }))
                }
            },
        };
        let model_lines = self.itc_lines()?;
        let ldata = model_lines
            .iter()
            .find(|l| Some(l.railroad) == key.0 && Some(l.line) == key.1);
        let info = lines
            .iter()
            .find(|v| v["railroad"].as_i64() == key.0 && v["line"].as_i64() == key.1)
            .cloned()
            .unwrap_or(Value::Null);

        // the line's waysides (or the one asked for), in continuous milepost order
        let mut st = self.conn.prepare_cached(
            "SELECT wiu, name, milepost, grp, last_ms, since_ms, devices FROM sites_used
             WHERE railroad IS ?1 AND line IS ?2",
        )?;
        type Row = (
            String,
            Option<String>,
            Option<f64>,
            Option<i64>,
            Option<i64>,
            Option<i64>,
            Option<String>,
        );
        let mut ws: Vec<Row> = st
            .query_map(params![key.0, key.1], |r| {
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
        if let Some(w) = wiu {
            ws.retain(|r| r.0 == w);
        }
        let cont = |mp: Option<f64>| mp.map(|m| ldata.map_or(m, |l| l.cont(m)));
        ws.sort_by(|a, b| match (cont(a.2), cont(b.2)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => (a.3, &a.0).cmp(&(b.3, &b.0)),
        });

        let mut before_q = self.conn.prepare_cached(&format!(
            "SELECT {CHANGE_COLS} FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms < ?2
             ORDER BY ts_ms DESC, id DESC LIMIT 1"
        ))?;
        let mut range_q = self.conn.prepare_cached(&format!(
            "SELECT {CHANGE_COLS} FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms >= ?2 AND ts_ms <= ?3
             ORDER BY ts_ms DESC, id DESC"
        ))?;
        let mut count_q = self.conn.prepare_cached(
            "SELECT COUNT(*) FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms > ?2 AND ts_ms <= ?3",
        )?;
        let r2 = |x: f64| (x * 100.0).round() / 100.0;
        let mut out = Vec::new();
        for (w, name, mp, grp, last, since_ms, devices) in &ws {
            let before: Option<RawChange> = before_q
                .query_row(params![w, since], RawChange::row)
                .optional()?;
            let history: Vec<RawChange> = range_q
                .query_map(params![w, since, until], RawChange::row)?
                .collect::<rusqlite::Result<_>>()?;
            let n24: i64 = count_q.query_row(params![w, until - 24 * H, until], |r| r.get(0))?;
            let oldest_first: Vec<(i64, &str)> = history
                .iter()
                .rev()
                .map(|c| (c.ts_ms, c.devices.as_str()))
                .collect();
            let segs = segments(
                before.as_ref().map(|b| b.devices.as_str()),
                &oldest_first,
                since,
                until,
                ldata,
                w,
            );
            // as many signals as the wayside has shown in the range or before (else now)
            let n_sig = segs
                .iter()
                .map(|s| s["codes"].as_array().map_or(0, Vec::len))
                .chain(std::iter::once(
                    LaneState::of(devices.as_deref(), None, w).codes.len(),
                ))
                .max()
                .unwrap_or(0);
            let v = json!({
                "wiu": w, "name": name, "milepost": mp, "mp_cont": cont(*mp).map(r2), "group": grp,
                "last_ms": last, "since_ms": since_ms, "changes": history.len(), "changes_24h": n24,
                "signals": (0..n_sig).map(|i| json!({"n": i + 1, "facing": facing(ldata, w, i)})).collect::<Vec<_>>(),
                "segments": segs,
            });
            let (before, history) = if with_changes {
                (
                    Some(before.map(RawChange::out)),
                    Some(history.into_iter().map(RawChange::out).collect()),
                )
            } else {
                (None, None)
            };
            out.push(WaysideOut {
                info: v,
                before,
                history,
            });
        }
        let wius: HashSet<String> = ws.iter().map(|r| r.0.clone()).collect();
        let (passages, trains) = self.wayside_passages(&wius, since, until)?;
        let station_mp = ldata.and(station).and_then(|_| {
            let inp = Inputs {
                lines: model_lines.clone(),
                waysides: self.model_waysides().ok()?,
                station,
                ..Default::default()
            };
            station_on_lines(&inp)
                .into_iter()
                .find(|s| {
                    let l = &model_lines[s.line];
                    Some(l.railroad) == key.0 && Some(l.line) == key.1
                })
                .map(|s| r2(s.mp))
        });
        let mut line_v = info;
        if let Some(l) = ldata {
            line_v["first_signal"] = json!(way(l.first_signal_rising));
            line_v["status"] = json!(l.status);
        }
        line_v["station_mp_cont"] = json!(station_mp);
        Ok(Some(History {
            line: line_v,
            lines,
            since_ms: since,
            until_ms: until,
            late_clear: late_clear_json(),
            waysides: out,
            passages,
            trains,
        }))
    }

    /// The trains that passed these waysides with the head or the block clear in [since,
    /// until], from the stored records' wayside tracks. `passages`, in head order: the record,
    /// the wayside, the signal that dropped and its aspects, the head and block clear times,
    /// the clear's delay, whether it is late ([`late_clear_s`] over the record's clears) and
    /// whether the model takes it as the rear passing (`clear_rear` as stored: null without a
    /// clear, or in a record from before the model stored it).
    /// `trains`, one per record: its anchor, direction, lead locomotive, number of
    /// locomotives, EOT unit, sources and late threshold.
    pub fn wayside_passages(
        &self,
        wius: &HashSet<String>,
        since: i64,
        until: i64,
    ) -> Result<(Vec<Value>, Vec<Value>)> {
        // only the fields used (SQLite reads the record; serde parses the waysides only)
        let mut st = self.conn.prepare_cached(
            "SELECT id, anchor_ms, json_extract(record, '$.waysides'), json_extract(record, '$.line.railroad'),
                    json_extract(record, '$.direction.value'), json_extract(record, '$.locos[0]'),
                    json_array_length(record, '$.locos'), json_extract(record, '$.unit_addr'),
                    json_extract(record, '$.sources')
             FROM train_records WHERE anchor_ms BETWEEN ?1 AND ?2 AND keys LIKE '%track:%'",
        )?;
        type Row = (
            i64,
            i64,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<i64>,
            Option<String>,
        );
        let rows = st
            .query_map(params![since - CLEAR_LOOKBACK_MS, until + 2 * H], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<Row>>>()?;
        let (mut out, mut trains) = (Vec::new(), Vec::new());
        for (id, anchor, ws, rr, dir, lead, n_locos, unit, sources) in rows {
            let Some(ws) = ws.and_then(|w| serde_json::from_str::<Vec<Value>>(&w).ok()) else {
                continue;
            };
            let parse = |s: Option<String>| {
                s.and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .unwrap_or(Value::Null)
            };
            let (lead, sources) = (parse(lead), parse(sources));
            let after = |w: &Value| -> Option<f64> {
                Some((w["clear_ms"].as_i64()? - w["head_ms"].as_i64()?) as f64 / 1000.0)
            };
            let late_s = late_clear_s(&ws.iter().filter_map(after).collect::<Vec<_>>());
            let table = rr
                .and_then(|rr| u16::try_from(rr).ok())
                .and_then(codes::table);
            let aspect = |c: &Value| {
                let c = c.as_u64().and_then(|c| u8::try_from(c).ok())?;
                table?.aspect(c).map(|(a, _)| a.to_owned())
            };
            let lead = (!lead.is_null()).then(
                || json!({"radio_id": lead["radio_id"], "number": lead["number"], "railroad": lead["railroad"]}),
            );
            let n0 = out.len();
            for w in &ws {
                let Some(wiu) = w["wiu"].as_str().filter(|x| wius.contains(*x)) else {
                    continue;
                };
                let (head, clear) = (w["head_ms"].as_i64(), w["clear_ms"].as_i64());
                let inside = |t: Option<i64>| t.is_some_and(|t| (since..=until).contains(&t));
                if !inside(head) && !inside(clear) {
                    continue;
                }
                let a = after(w);
                out.push(json!({
                    "record_id": id, "wiu": wiu, "signal": w["signal"],
                    "head_ms": head, "clear_ms": clear, "clear_after_s": a.map(f64::round),
                    "late": a.map(|a| a < 0.0 || a > late_s),
                    "clear_rear": clear.and(w["clear_rear"].as_bool()),
                    "from": w["from"], "to": w["to"], "from_aspect": aspect(&w["from"]), "to_aspect": aspect(&w["to"]),
                }));
            }
            if out.len() > n0 {
                trains.push(json!({
                    "id": id, "anchor_ms": anchor, "direction": dir, "lead": lead,
                    "locos": n_locos.unwrap_or(0), "unit_addr": unit, "sources": sources,
                    "late_after_s": late_s.round(),
                }));
            }
        }
        out.sort_by_key(|p| {
            (
                p["head_ms"].as_i64().or(p["clear_ms"].as_i64()),
                p["record_id"].as_i64(),
            )
        });
        trains.sort_by_key(|t| t["anchor_ms"].as_i64());
        Ok((out, trains))
    }
}

#[cfg(test)]
mod tests;
