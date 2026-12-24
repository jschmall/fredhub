//! Raw data page (`#/raw/{kind}`): the stored EOT and HOT frames, DPU messages, ITC packets and
//! probe frames, newest first and paged by id (`GET /api/raw/{kind}`), and the filter of the
//! live socket's opt-in `itc_packet` topic (`/api/live?topics=itc_packet&type=&channel=`), so a
//! page that tails one link type or channel is not sent every packet of a busy network.

use crate::db::Db;
use crate::itc_store::{self, PacketQuery};
use anyhow::Result;
use rusqlite::types::Value as Sql;
use serde::Deserialize;
use serde_json::{json, Value};

/// The kinds of `/api/raw/{kind}`, in the order of the page's tabs.
pub const KINDS: [&str; 5] = ["eot", "hot", "dpu", "itc", "probe"];

/// Rows per page: default and most.
pub const LIMIT: i64 = 100;
pub const MAX_LIMIT: i64 = 500;

/// ITC channel 0 (217.5875 MHz); channels are 25 kHz apart.
const CH0: i64 = 217_587_500;

/// A link type given as a number (decimal or 0x hex) or a name (cntl, wayside, unicast, ...).
/// `wayside` is [`itc_store::ANY_WAYSIDE`] (0x33 and 0x34).
pub fn parse_link_type(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix("0x") {
        return i64::from_str_radix(h, 16)
            .ok()
            .filter(|t| (0..=255).contains(t));
    }
    if let Ok(n) = s.parse() {
        return (0..=255).contains(&n).then_some(n);
    }
    if s == "wayside" {
        return Some(itc_store::ANY_WAYSIDE);
    }
    (0..=255).find(|&t| crate::itc::type_name(t) == s && s != "raw")
}

/// A frequency given as MHz with a decimal point (`220.1375`, `457.9375`), as Hz (`220137500`),
/// or as an ITC channel number (`102`), in Hz.
pub fn parse_channel(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.contains('.') {
        let mhz: f64 = s.parse().ok()?;
        return (mhz > 1.0 && mhz < 10_000.0).then(|| (mhz * 1e6).round() as i64);
    }
    let n: i64 = s.parse().ok()?;
    match n {
        0..=999 => Some(CH0 + 25_000 * n),
        1_000_000.. => Some(n),
        _ => None,
    }
}

/// One stored ITC packet as sent on the live socket, with what the topic filter looks at.
#[derive(Debug)]
pub struct LivePacket {
    pub link_type: i64,
    pub channel_hz: i64,
    pub text: String,
}

/// The extra topics of one live socket.
#[derive(Debug, Default, PartialEq)]
pub struct Topics {
    /// `itc_packet`: stored ITC packets.
    pub itc_packet: bool,
    /// Only these link types (none: all).
    pub types: Option<Vec<i64>>,
    /// Only this channel, Hz (none: all).
    pub channel_hz: Option<i64>,
}

impl Topics {
    /// From the query of `/api/live`: `topics` (comma-separated), `type` (link types,
    /// comma-separated, numbers or names) and `channel` (MHz, Hz or channel number). A bad
    /// `type` or `channel` is an error, so a page never tails more than it asked for.
    pub fn parse(
        topics: Option<&str>,
        types: Option<&str>,
        channel: Option<&str>,
    ) -> Result<Topics, String> {
        let itc_packet = topics
            .unwrap_or("")
            .split(',')
            .any(|t| t.trim() == "itc_packet");
        let types = match types.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(s) => {
                let mut v = Vec::new();
                for t in s.split(',') {
                    match parse_link_type(t) {
                        Some(itc_store::ANY_WAYSIDE) => v.extend([0x33, 0x34]),
                        Some(n) => v.push(n),
                        None => return Err(format!("type: unknown link type {t:?}")),
                    }
                }
                Some(v)
            }
        };
        let channel_hz = match channel.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(s) => Some(parse_channel(s).ok_or_else(|| format!("channel: {s:?}"))?),
        };
        Ok(Topics {
            itc_packet,
            types,
            channel_hz,
        })
    }

    /// Whether this socket gets the packet.
    pub fn wants(&self, p: &LivePacket) -> bool {
        self.itc_packet
            && self
                .types
                .as_ref()
                .map_or(true, |t| t.contains(&p.link_type))
            && self.channel_hz.map_or(true, |c| c == p.channel_hz)
    }
}

/// The query of `GET /api/raw/{kind}`. Every filter is optional; those that do not apply to a
/// kind are refused (400), so a typo does not return everything.
#[derive(Debug, Default, Deserialize)]
pub struct RawQuery {
    /// Rows with an id below this (the previous page's `next_before`).
    pub before: Option<i64>,
    pub limit: Option<i64>,
    /// Time range, ms (`since` inclusive, `until` exclusive).
    pub since: Option<i64>,
    pub until: Option<i64>,
    /// EOT unit address (eot, hot: the unit; probe: the unit as decoded).
    pub unit: Option<i64>,
    /// Pass id (eot, hot): the frames of one unit pass.
    pub pass: Option<i64>,
    /// DPU train: the id of its first message (as `/api/dpu/{id}`).
    pub train: Option<i64>,
    /// DPU radio address.
    pub addr: Option<String>,
    /// ITC link type(s), numbers or names, comma-separated.
    #[serde(rename = "type")]
    pub link_type: Option<String>,
    /// Frequency: MHz, Hz or ITC channel number (itc, dpu, probe).
    pub channel: Option<String>,
    /// ITC: radio ID, WIU or address in the packet (as `/api/itc/packets?id=`).
    pub id: Option<String>,
}

impl RawQuery {
    fn limit(&self) -> i64 {
        self.limit.unwrap_or(LIMIT).clamp(1, MAX_LIMIT)
    }

    /// Filters given that `kind` does not take.
    fn misplaced(&self, kind: &str) -> Option<&'static str> {
        let given = [
            ("unit", self.unit.is_some(), &["eot", "hot", "probe"][..]),
            ("pass", self.pass.is_some(), &["eot", "hot"][..]),
            ("train", self.train.is_some(), &["dpu"][..]),
            ("addr", self.addr.is_some(), &["dpu"][..]),
            ("type", self.link_type.is_some(), &["itc"][..]),
            (
                "channel",
                self.channel.is_some(),
                &["itc", "dpu", "probe"][..],
            ),
            ("id", self.id.is_some(), &["itc"][..]),
        ];
        given
            .iter()
            .find(|(_, on, kinds)| *on && !kinds.contains(&kind))
            .map(|(name, _, _)| *name)
    }
}

/// One page of `kind`, newest first: `{kind, items, next_before}` (`next_before` null on the
/// last page; an ITC page can have no items and still have a next one, see [`PacketQuery`]). The outer error is a database error, the inner one a bad request.
pub fn query(db: &Db, kind: &str, q: &RawQuery, dpu_gap_ms: i64) -> Result<Result<Value, String>> {
    if !KINDS.contains(&kind) {
        return Ok(Err(format!("kind: one of {}", KINDS.join(", "))));
    }
    if let Some(f) = q.misplaced(kind) {
        return Ok(Err(format!("{f}: not a filter of {kind}")));
    }
    let channel = match q.channel.as_deref().filter(|s| !s.trim().is_empty()) {
        None => None,
        Some(s) => match parse_channel(s) {
            Some(c) => Some(c),
            None => {
                return Ok(Err(
                    "channel: MHz (220.1375), Hz or an ITC channel number".into()
                ))
            }
        },
    };
    let limit = q.limit();
    let mut next = None;
    let items = match kind {
        "eot" | "hot" => db.raw_frames(kind, q, limit)?,
        "probe" => db.raw_probes(q, channel, limit)?,
        "dpu" => db.raw_dpu(q, channel, limit, dpu_gap_ms)?,
        _ => {
            let ty = match q.link_type.as_deref().filter(|s| !s.trim().is_empty()) {
                None => None,
                Some(s) => match parse_link_type(s) {
                    Some(t) => Some(t),
                    None => return Ok(Err("type: a link type number or name".into())),
                },
            };
            let id = q.id.as_deref().map(str::to_ascii_lowercase);
            let before = match q.until {
                Some(u) => Some(itc_store::id_at(&db.conn, u)?.min(q.before.unwrap_or(i64::MAX))),
                None => q.before,
            };
            let page = db.itc_packets(&PacketQuery {
                link_type: ty,
                channel_hz: channel,
                since: q.since,
                id: id.as_deref(),
                before,
                limit,
            })?;
            next = page.next_before;
            page.items
        }
    };
    if kind != "itc" && items.len() as i64 == limit {
        next = items.last().and_then(|p| p["id"].as_i64());
    }
    Ok(Ok(
        json!({ "kind": kind, "items": items, "next_before": next }),
    ))
}

/// `AND`-joined conditions with their parameters, for a query built from the filters given (so
/// SQLite can use the index of the one that is there).
#[derive(Default)]
pub struct Where {
    pub conds: Vec<&'static str>,
    pub params: Vec<Sql>,
}

impl Where {
    pub fn add(&mut self, cond: &'static str, v: impl Into<Sql>) {
        self.conds.push(cond);
        self.params.push(v.into());
    }

    pub fn opt(&mut self, cond: &'static str, v: Option<i64>) {
        if let Some(v) = v {
            self.add(cond, v);
        }
    }

    pub fn sql(&self) -> String {
        if self.conds.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", self.conds.join(" AND "))
        }
    }
}

impl Db {
    /// EOT or HOT frames, newest first: `{id, ts_ms, unit_addr, pass_id, msg}` as on the live
    /// socket, for HOT also `probable_repeat_of` when it applies.
    fn raw_frames(&self, kind: &str, q: &RawQuery, limit: i64) -> Result<Vec<Value>> {
        let mut w = Where::default();
        w.add("kind = ?", kind.to_owned());
        w.opt("id < ?", q.before);
        w.opt("ts_ms >= ?", q.since);
        w.opt("ts_ms < ?", q.until);
        w.opt("unit_addr = ?", q.unit);
        w.opt("pass_id = ?", q.pass);
        w.params.push(limit.into());
        let mut st = self.conn.prepare(&format!(
            "SELECT id, ts_ms, unit_addr, pass_id, msg FROM frames {} ORDER BY id DESC LIMIT ?",
            w.sql()
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(&w.params), |r| {
            let msg: String = r.get(4)?;
            let msg = serde_json::from_str::<Value>(&msg).unwrap_or(Value::Null);
            let (id, ts_ms, unit) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let repeat = crate::hot_repeat::probable_repeat_of(&self.conn, id, ts_ms, unit, &msg)?;
            let mut v = json!({
                "id": id, "ts_ms": ts_ms, "unit_addr": unit, "pass_id": r.get::<_, i64>(3)?,
                "msg": msg,
            });
            if let Some(first) = repeat {
                v["probable_repeat_of"] = first.into();
            }
            Ok(v)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Probe frames, newest first: the message with `id` and `ts_ms`, as `/api/probe`.
    fn raw_probes(&self, q: &RawQuery, channel: Option<i64>, limit: i64) -> Result<Vec<Value>> {
        let mut w = Where::default();
        w.opt("id < ?", q.before);
        w.opt("ts_ms >= ?", q.since);
        w.opt("ts_ms < ?", q.until);
        w.opt("unit_addr = ?", q.unit);
        w.opt("freq_hz = ?", channel);
        w.params.push(limit.into());
        let mut st = self.conn.prepare(&format!(
            "SELECT id, ts_ms, msg FROM probe_frames {} ORDER BY id DESC LIMIT ?",
            w.sql()
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(&w.params), |r| {
            let mut v: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null);
            v["id"] = r.get::<_, i64>(0)?.into();
            v["ts_ms"] = r.get::<_, i64>(1)?.into();
            Ok(v)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// DPU messages, newest first: `{id, ts_ms, addr, role, kind, freq_hz, msg}`. With `train`,
    /// the messages of that DPU train only (the grouping of `/api/dpu/{id}`).
    fn raw_dpu(
        &self,
        q: &RawQuery,
        channel: Option<i64>,
        limit: i64,
        gap_ms: i64,
    ) -> Result<Vec<Value>> {
        let keep = |id: i64, ts: i64, addr: &str, freq: i64| {
            q.before.map_or(true, |b| id < b)
                && q.since.map_or(true, |s| ts >= s)
                && q.until.map_or(true, |u| ts < u)
                && q.addr
                    .as_deref()
                    .map_or(true, |a| a.eq_ignore_ascii_case(addr))
                && channel.map_or(true, |c| c == freq)
        };
        let row = |d: &crate::db::DpuRow| {
            json!({
                "id": d.id, "ts_ms": d.ts_ms, "addr": d.addr, "role": d.role, "kind": d.kind,
                "freq_hz": d.freq_hz, "train_key": d.train_key, "msg": d.msg,
            })
        };
        if let Some(t) = q.train {
            let rows = self.dpu_train(t, gap_ms)?;
            return Ok(rows
                .iter()
                .rev()
                .filter(|d| keep(d.id, d.ts_ms, &d.addr, d.freq_hz))
                .take(limit as usize)
                .map(row)
                .collect());
        }
        let mut w = Where::default();
        w.opt("id < ?", q.before);
        w.opt("ts_ms >= ?", q.since);
        w.opt("ts_ms < ?", q.until);
        w.opt("freq_hz = ?", channel);
        if let Some(a) = &q.addr {
            w.add("addr = ? COLLATE NOCASE", a.clone());
        }
        w.params.push(limit.into());
        let mut st = self.conn.prepare(&format!(
            "SELECT id, ts_ms, station, freq_hz, train_key, addr, role, kind, msg FROM dpu_messages {}
             ORDER BY id DESC LIMIT ?",
            w.sql()
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(&w.params), |r| {
            Ok(crate::db::DpuRow {
                id: r.get(0)?,
                ts_ms: r.get(1)?,
                station: r.get(2)?,
                freq_hz: r.get(3)?,
                train_key: r.get(4)?,
                addr: r.get(5)?,
                role: r.get(6)?,
                kind: r.get(7)?,
                msg: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or(Value::Null),
            })
        })?;
        let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        Ok(rows.iter().map(row).collect())
    }
}

#[cfg(test)]
mod tests;
