//! The Trains list (`/api/trains` with the 0.15.0 parameters; docs/archive/ui-design.md A1, A5, A12):
//! records whose span overlaps a time range, sorted by when the train was at the station, with
//! a record class, a search, counts per class and a CSV export.
//!
//! Everything here is computed when the list is read, from the stored record, so records built
//! by an older model version get it too and the model version does not change.

use crate::db::Db;
use anyhow::Result;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The record classes, in the order of the filter chips.
pub const CLASSES: [&str; 5] = ["train", "locos_only", "polling", "idle", "dpu_only"];

/// What a record is: `train` (a wayside track, or a moving train's EOT), `locos_only` (ITC
/// locomotive visits on no train), `polling` (HOT commands to an EOT not heard), `idle` (an EOT
/// that never moved: a parked train or a unit not on a train), `dpu_only` (a DPU train alone).
pub fn class(r: &Value) -> &'static str {
    let track = r["parts"].as_array().is_some_and(|p| {
        p.iter()
            .any(|k| k.as_str().is_some_and(|k| k.starts_with("track:")))
    });
    if track {
        return "train";
    }
    match r["eot"]["kind"].as_str() {
        Some("train") => "train",
        Some("polling") => "polling",
        Some("idle") => "idle",
        _ if r["locos"].as_array().is_some_and(|l| !l.is_empty()) => "locos_only",
        _ if r["dpu"].is_object() => "dpu_only",
        _ => "locos_only",
    }
}

/// The record as a list row: `class`, and in `none` a reason for each list value a part could
/// have given but did not (A5), next to the model's own (`at_station`, `speed_wayside`,
/// `length`, `eot`): `locos`, `direction`, `doppler`, `hot`, `dpu`, `brake_pipe`.
pub fn row(mut r: Value) -> Value {
    let c = class(&r);
    r["class"] = json!(c);
    if !r["none"].is_object() {
        r["none"] = json!({});
    }
    let track = r["waysides"].as_array().is_some_and(|w| !w.is_empty());
    let has_eot = r["eot"].is_object();
    let has_locos = r["locos"].as_array().is_some_and(|l| !l.is_empty());
    let mut add: Vec<(&str, String)> = Vec::new();
    let mut set = |k: &'static str, why: &str| add.push((k, why.to_owned()));
    if track && !has_locos {
        let amb = r["notes"].as_array().is_some_and(|n| {
            n.iter().any(|x| {
                x.as_str()
                    .is_some_and(|x| x.starts_with("locomotive radio") && x.ends_with("not joined"))
            })
        });
        set(
            "locos",
            if amb {
                "ambiguous"
            } else {
                "no_handover_near_head"
            },
        );
    }
    if r["direction"].is_null() && (track || has_locos) {
        set("direction", "not_measured");
    }
    if has_eot {
        let early = r["eot"]["join"] == "presence_overlap";
        if r["speeds"]["doppler"].is_null() {
            let why = match r["eot"]["kind"].as_str() {
                Some("polling") => "no_eot_frames".into(),
                Some("idle") => "not_moving".into(),
                // joined while approaching: no pass to fit yet
                _ if early => "eot_joined_early".into(),
                _ => r["speed"]["none"]
                    .as_str()
                    .unwrap_or("no_clear_pass")
                    .to_owned(),
            };
            set("doppler", &why);
        }
        if r["min_pressure"].is_null() {
            set("brake_pipe", "no_eot_frames");
        }
        if r["hot_frames"].as_i64().unwrap_or(0) == 0 {
            set("hot", "no_hot_command");
        }
    }
    if r["dpu"].is_null() && (track || has_eot) {
        set("dpu", "no_dpu");
    }
    for (k, why) in add {
        if r["none"].get(k).is_none() {
            r["none"][k] = json!(why);
        }
    }
    r
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// When the train was at the station (head, else EOT closest approach, else first heard).
    #[default]
    Anchor,
    /// The end of the record's span: the order before 0.15.0.
    End,
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Records whose span overlaps [since, until] (ms).
    pub since: i64,
    pub until: i64,
    pub sort: Sort,
    /// Only these classes (empty = all).
    pub classes: Vec<String>,
    /// Road number ("4417", "XR 4417"), EOT unit or locomotive radio ID; case ignored.
    pub q: Option<String>,
    /// Only this direction (`direction.value`, e.g. "north").
    pub dir: Option<String>,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct List {
    pub trains: Vec<Value>,
    /// Records that pass the search and direction, per class (the chips' counts).
    pub counts: BTreeMap<String, usize>,
    /// Records that pass every filter (`trains` is one page of them).
    pub total: usize,
    /// Of `total`: records whose notes list a part that fit more than one train.
    pub ambiguous: usize,
}

fn matches(r: &Value, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let digits = q.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
    if r["unit_addr"].as_i64().is_some_and(|u| u.to_string() == q) {
        return true;
    }
    r["locos"].as_array().is_some_and(|ls| {
        ls.iter().any(|l| {
            let num = l["number"].as_str().unwrap_or("").to_lowercase();
            let rr = l["railroad"].as_str().unwrap_or("").to_lowercase();
            let radio = l["radio_id"].as_str().unwrap_or("").to_lowercase();
            radio == q
                || (!num.is_empty()
                    && (num == q || format!("{rr} {num}") == q || format!("{rr}{num}") == q))
                || (!num.is_empty() && digits.len() >= 3 && digits == q && num.contains(&q))
        })
    })
}

fn ambiguous(r: &Value) -> bool {
    r["notes"].as_array().is_some_and(|n| {
        n.iter().any(|x| {
            x.as_str()
                .is_some_and(|x| x.ends_with(": not joined") && x.contains(" fits "))
        })
    })
}

impl Query {
    /// Whether the record passes the search and the direction.
    fn finds(&self, r: &Value) -> bool {
        let dir = self.dir.as_deref().filter(|d| !d.is_empty());
        self.q.as_deref().map_or(true, |x| matches(r, x))
            && dir.map_or(true, |d| {
                r["direction"]["value"]
                    .as_str()
                    .is_some_and(|v| v.eq_ignore_ascii_case(d))
            })
    }

    fn has_class(&self, c: &str) -> bool {
        self.classes.is_empty() || self.classes.iter().any(|x| x == c)
    }

    fn order(&self) -> &'static str {
        match self.sort {
            Sort::Anchor => "anchor_ms DESC, id DESC",
            Sort::End => "end_ms DESC, id DESC",
        }
    }
}

impl Db {
    /// The Trains list: rows of the records overlapping the range, filtered, one page.
    pub fn train_list(&self, q: &Query) -> Result<List> {
        let mut st = self.conn.prepare(&format!(
            "SELECT record FROM train_records WHERE end_ms >= ?1 AND start_ms <= ?2 ORDER BY {}",
            q.order()
        ))?;
        let rows = st.query_map(params![q.since, q.until], |r| r.get::<_, String>(0))?;
        let mut out = List::default();
        for c in CLASSES {
            out.counts.insert(c.into(), 0);
        }
        for s in rows {
            let Ok(r) = serde_json::from_str::<Value>(&s?) else {
                continue;
            };
            if !q.finds(&r) {
                continue;
            }
            let c = class(&r);
            *out.counts.entry(c.into()).or_default() += 1;
            if !q.has_class(c) {
                continue;
            }
            out.total += 1;
            out.ambiguous += usize::from(ambiguous(&r));
            if out.total > q.offset && out.trains.len() < q.limit {
                out.trains.push(row(r));
            }
        }
        Ok(out)
    }

    /// The ids of the records in the time range, in the order of the list. (The filters that need
    /// the record itself come later, in [`Db::train_csv`].)
    pub fn train_ids(&self, q: &Query) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT id FROM train_records WHERE end_ms >= ?1 AND start_ms <= ?2 ORDER BY {}",
            q.order()
        ))?;
        let ids = st.query_map(params![q.since, q.until], |r| r.get(0))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    /// The CSV lines of these records, without those that the filters leave out.
    pub fn train_csv(&self, q: &Query, ids: &[i64]) -> Result<String> {
        let mut st = self
            .conn
            .prepare_cached("SELECT record FROM train_records WHERE id = ?1")?;
        let mut out = String::new();
        for id in ids {
            // (a record can be gone since its id was read)
            let mut rows = st.query([id])?;
            let Some(s) = rows.next()? else { continue };
            let Ok(r) = serde_json::from_str::<Value>(s.get_ref(0)?.as_str()?) else {
                continue;
            };
            if q.finds(&r) && q.has_class(class(&r)) {
                out.push_str(&csv_line(&row(r)));
                out.push('\n');
            }
        }
        Ok(out)
    }
}

/// CSV columns, one row per record (times in UTC, ISO 8601, and ms).
pub const CSV_HEADER: &str = "id,class,anchor_utc,anchor_ms,at_station_ms,direction,locomotives,radio_ids,\
wayside_mph,wayside_mph_error,length_mi,length_mi_error,eot_unit,eot_join,eot_confidence,eot_start_ms,eot_end_ms,\
bp_min,bp_max,doppler_mph,hot_frames,dpu_units,span_start_ms,span_end_ms,sources,notes";

fn csv_field(v: String) -> String {
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

/// One CSV line of a list row.
pub fn csv_line(r: &Value) -> String {
    let s = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    let mut locos: Vec<&Value> = r["locos"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    locos.sort_by_key(|l| l["handover"]["ms"].as_i64().unwrap_or(i64::MAX));
    let names: Vec<String> = locos
        .iter()
        .map(|l| match l["number"].as_str() {
            Some(n) => format!(
                "{} {n}",
                l["railroad"].as_str().unwrap_or("").to_uppercase()
            )
            .trim()
            .to_owned(),
            None => format!("radio {}", s(&l["radio_id"])),
        })
        .collect();
    let radios: Vec<String> = locos.iter().map(|l| s(&l["radio_id"])).collect();
    let anchor = r["anchor_ms"].as_i64().unwrap_or(0);
    let utc = chrono::DateTime::from_timestamp_millis(anchor)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default();
    let dpu_units = r["dpu"]["units"]
        .as_array()
        .map(|u| u.len().to_string())
        .unwrap_or_default();
    let f = [
        s(&r["id"]),
        s(&r["class"]),
        utc,
        anchor.to_string(),
        s(&r["at_station"]["head_ms"]),
        s(&r["direction"]["value"]),
        names.join("; "),
        radios.join("; "),
        s(&r["speeds"]["wayside"]["mph"]),
        s(&r["speeds"]["wayside"]["error_mph"]),
        s(&r["length"]["block"]["miles"]),
        s(&r["length"]["block"]["error_miles"]),
        s(&r["eot"]["unit_addr"]),
        s(&r["eot"]["join"]),
        s(&r["eot"]["confidence"]),
        s(&r["eot"]["start_ms"]),
        s(&r["eot"]["end_ms"]),
        if r["eot"].is_object() {
            s(&r["min_pressure"])
        } else {
            String::new()
        },
        if r["eot"].is_object() {
            s(&r["max_pressure"])
        } else {
            String::new()
        },
        s(&r["speeds"]["doppler"]["mph"]),
        if r["eot"].is_object() {
            s(&r["hot_frames"])
        } else {
            String::new()
        },
        dpu_units,
        s(&r["span"]["start_ms"]),
        s(&r["span"]["end_ms"]),
        r["sources"]
            .as_array()
            .map(|a| a.iter().map(s).collect::<Vec<_>>().join(" "))
            .unwrap_or_default(),
        r["notes"]
            .as_array()
            .map(|a| a.iter().map(s).collect::<Vec<_>>().join("; "))
            .unwrap_or_default(),
    ];
    f.into_iter().map(csv_field).collect::<Vec<_>>().join(",")
}

/// The whole list as CSV (header, then the rows).
#[cfg(test)]
pub fn csv(rows: &[Value]) -> String {
    let mut out = String::from(CSV_HEADER);
    out.push('\n');
    for r in rows {
        out.push_str(&csv_line(r));
        out.push('\n');
    }
    out
}

#[cfg(test)]
pub(crate) mod tests;
