//! The Train page's record (`GET /api/trains/{id}`; docs/technical/web-ui.md "Train", A5).
//!
//! The stored record as a list row (`class` and the list's reasons, [`train_list::row`]), and
//! for the page: a reason in `none` for every value the page shows that the record has not,
//! the signal aspects of each wayside passed (from the railroad's code table), continuous
//! mileposts for the time-and-position chart, the leg speed of each wayside, the join notes
//! in a form the page can word, and the active state of a train still in range.
//!
//! Computed when the record is read, like the list's fields, so records built by an older
//! model version get them too and the model version does not change.

use crate::db::Db;
use crate::train_list;
use crate::train_model::Line;
use fredhub_core::itc::codes;
use serde_json::{json, Value};

impl Db {
    /// One visit of a radio, by its id, as in [`Db::itc_visits`].
    pub fn itc_visit(&self, radio: &str, id: i64) -> anyhow::Result<Option<Value>> {
        use rusqlite::OptionalExtension;
        let span: Option<(i64, i64)> = self
            .conn
            .query_row(
                "SELECT start_ms, end_ms FROM itc_visits WHERE id = ?1 AND radio_id = ?2",
                rusqlite::params![id, radio],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((start, end)) = span else {
            return Ok(None);
        };
        // the visits of a radio do not overlap, so this is only a few rows
        let near = self.itc_visits(Some(radio), Some(end), Some(start), 1, 1000)?;
        Ok(near.into_iter().find(|v| v["id"].as_i64() == Some(id)))
    }
}

/// The fields of an active train (`/api/trains/active`) that the page uses.
const ACTIVE_FIELDS: [&str; 12] = [
    "state",
    "position",
    "rear_position",
    "eta_s",
    "eta_error_s",
    "eta_ms",
    "distance_mi",
    "hidden",
    "last_ms",
    "nearby",
    "parked",
    "was_parked",
];

/// Every value the Train page shows (a JSON pointer into the record) and the key of `none`
/// that says why it is missing. A record has each value or its reason (tested).
#[cfg(test)]
pub const SHOWN: [(&str, &str); 15] = [
    ("/at_station/head_ms", "at_station"),
    ("/speeds/wayside/mph", "speed_wayside"),
    ("/length/block/miles", "length"),
    ("/length/eot/miles", "length_eot"),
    ("/eot/closest/ms", "rear"),
    ("/speeds/doppler/mph", "doppler"),
    ("/direction/value", "direction"),
    ("/locos/0", "locos"),
    ("/waysides/0", "waysides"),
    ("/legs/0", "legs"),
    ("/eot", "eot"),
    ("/min_pressure", "brake_pipe"),
    ("/transmitters/0", "transmitters"),
    ("/dpu", "dpu"),
    ("/hot_frames", "hot"),
];

/// The values of [`SHOWN`] that a record has neither a value nor a reason for (HOT: a
/// value means at least one HOT command).
#[cfg(test)]
pub fn uncovered(r: &Value) -> Vec<&'static str> {
    SHOWN
        .iter()
        .filter(|(ptr, k)| {
            let v = r.pointer(ptr).unwrap_or(&Value::Null);
            let has = match *k {
                "hot" => v.as_i64().unwrap_or(0) > 0,
                _ => !v.is_null(),
            };
            !has && r["none"][*k].as_str().is_none()
        })
        .map(|(_, k)| *k)
        .collect()
}

fn set(r: &mut Value, k: &str, why: &str) {
    if r["none"].get(k).map_or(true, Value::is_null) {
        r["none"][k] = json!(why);
    }
}

fn reason(r: &Value, k: &str) -> Option<String> {
    r["none"][k].as_str().map(str::to_owned)
}

/// The join notes of the model (`notes`, plain sentences) as `{kind, ...}` objects: kinds
/// `loco_ambiguous` (radio_id, fits), `eot_ambiguous` (unit, fits), `eot_also_fits` (unit),
/// `eot_approach_ambiguous` (unit, fits), `direction_disagree`, `speed_disagree`, else `note`
/// with the text. An EOT joined while the train approached adds `eot_possible`.
pub fn join_notes(r: &Value) -> Vec<Value> {
    let num = |s: &str| s.trim().parse::<i64>().ok();
    let mut out = Vec::new();
    for n in r["notes"].as_array().into_iter().flatten() {
        let Some(n) = n.as_str() else { continue };
        let words: Vec<&str> = n.split_whitespace().collect();
        let v = if let Some(rest) = n.strip_prefix("locomotive radio ") {
            // locomotive radio ID fits N trains: not joined
            json!({"kind": "loco_ambiguous", "radio_id": words.get(2),
                   "fits": rest.split(" fits ").nth(1).and_then(|x| num(x.split(' ').next()?))})
        } else if n.starts_with("EOT ") && n.contains(" also fits") {
            json!({"kind": "eot_also_fits", "unit": words.get(1).and_then(|u| num(u))})
        } else if n.starts_with("EOT ") && n.contains(" trains approach") {
            // EOT U heard while N trains approach: not joined
            json!({"kind": "eot_approach_ambiguous", "unit": words.get(1).and_then(|u| num(u)),
                   "fits": n.split(" while ").nth(1).and_then(|x| num(x.split(' ').next()?))})
        } else if n.starts_with("EOT ") && n.contains(" fits ") {
            // EOT U (closest HH:MM:SSZ) fits N trains: not joined (the time is the record's)
            json!({"kind": "eot_ambiguous", "unit": words.get(1).and_then(|u| num(u)),
                   "fits": n.split(" fits ").nth(1).and_then(|x| num(x.split(' ').next()?))})
        } else if n.starts_with("direction:") {
            json!({"kind": "direction_disagree"})
        } else if n.starts_with("Doppler speed") {
            json!({"kind": "speed_disagree"})
        } else {
            json!({"kind": "note", "text": n})
        };
        out.push(v);
    }
    if r["eot"]["join"] == "presence_overlap" {
        out.push(
            json!({"kind": "eot_possible", "unit": r["eot"]["unit_addr"],
            "start_ms": r["eot"]["start_ms"], "end_ms": r["eot"]["end_ms"],
            "confidence": r["eot"]["confidence"]}),
        );
    }
    out
}

/// The record for the Train page. `lines`: the imported line data (milepost equations and
/// direction names); `active`: the train's entry in the active set while it is in range.
pub fn detail(r: Value, lines: &[Line], active: Option<&Value>) -> Value {
    let mut r = train_list::row(r);
    let line = lines.iter().find(|l| {
        Some(l.railroad) == r["line"]["railroad"].as_i64()
            && Some(l.line) == r["line"]["line"].as_i64()
    });
    let cont = |mp: f64| line.map_or(mp, |l| l.cont(mp));
    let r2 = |x: f64| (x * 1000.0).round() / 1000.0;
    if let Some(l) = line {
        r["line"]["rising"] = json!(l.rising);
        r["line"]["falling"] = json!(l.falling);
    }
    let is_active = active.is_some();
    let table = r["line"]["railroad"]
        .as_i64()
        .and_then(|rr| u16::try_from(rr).ok())
        .and_then(codes::table);

    // waysides: aspects, continuous mileposts, leg speeds, why a clear time or leg is missing
    let legs = r["legs"].as_array().cloned().unwrap_or_default();
    let mut first = true;
    if let Some(ws) = r["waysides"].as_array_mut() {
        ws.sort_by_key(|w| w["head_ms"].as_i64().unwrap_or(i64::MAX));
        for w in ws.iter_mut() {
            if let Some(mp) = w["milepost"].as_f64() {
                w["mp_cont"] = json!(r2(cont(mp)));
            }
            for (code, k) in [("from", "from_aspect"), ("to", "to_aspect")] {
                let c = w[code].as_u64().and_then(|c| u8::try_from(c).ok());
                if let (Some(t), Some(c)) = (table, c) {
                    if let Some((a, st)) = t.aspect(c) {
                        w[k] = json!(a);
                        if code == "to" {
                            w["aspect_status"] = json!(st.as_str());
                        }
                    }
                }
            }
            if let Some(l) = legs.iter().find(|l| l["to_wiu"] == w["wiu"]) {
                w["leg"] = json!({"mph": l["mph"], "error_mph": l["error_mph"], "miles": l["miles"],
                    "seconds": l["seconds"], "source": "itc", "confidence": "estimated"});
            } else {
                let why = if first {
                    "first_wayside"
                } else if w["milepost"].is_null() {
                    "no_milepost"
                } else {
                    "not_measured"
                };
                w["none"]["leg"] = json!(why);
            }
            if w["clear_ms"].is_null() {
                w["none"]["clear"] = json!(if is_active {
                    "not_yet"
                } else {
                    "no_block_clear_heard"
                });
            }
            first = false;
        }
    }
    if let Some(mp) = r["at_station"]["station_milepost"].as_f64() {
        r["at_station"]["station_mp_cont"] = json!(r2(cont(mp)));
    }

    // A5: a reason for each value the page shows that this record has not
    let track = r["waysides"].as_array().is_some_and(|w| !w.is_empty());
    if !track {
        for k in ["at_station", "speed_wayside", "length", "waysides", "legs"] {
            set(&mut r, k, "no_wayside_track");
        }
    } else if legs.is_empty() {
        set(&mut r, "legs", "too_few_waysides");
    }
    let has_eot = r["eot"].is_object();
    let early = r["eot"]["join"] == "presence_overlap";
    if !has_eot {
        set(&mut r, "eot", "no_eot_presence_fits");
    }
    let eot_why = reason(&r, "eot").unwrap_or_else(|| "no_eot_presence_fits".into());
    // the rear at the station: the EOT's closest approach
    if r["eot"]["closest"]["ms"].is_null() {
        let why = match r["eot"]["kind"].as_str() {
            _ if !has_eot => eot_why.clone(),
            Some("polling") => "no_eot_frames".into(),
            Some("idle") => "not_moving".into(),
            _ if early => "eot_joined_early".into(),
            _ => "no_closest_approach".into(),
        };
        set(&mut r, "rear", &why);
    }
    // length from the EOT's closest approach after the head
    if r["length"]["eot"].is_null() {
        let why = if !has_eot {
            eot_why.clone()
        } else if early {
            "eot_joined_early".into()
        } else if r["at_station"]["head_ms"].is_null() {
            reason(&r, "at_station").unwrap_or_else(|| "not_at_station".into())
        } else if r["eot"]["closest"]["ms"].is_null() {
            reason(&r, "rear").unwrap_or_else(|| "no_closest_approach".into())
        } else {
            "eot_closest_before_head".into()
        };
        set(&mut r, "length_eot", &why);
    }
    if has_eot {
        if r["transmitters"].as_array().map_or(true, |t| t.is_empty()) {
            set(&mut r, "transmitters", "no_eot_frames");
        }
        if r["moving_frames"].is_null() && r["eot_frames"].as_i64().unwrap_or(0) == 0 {
            set(&mut r, "motion", "no_eot_frames");
        }
    } else {
        for k in ["doppler", "brake_pipe", "transmitters", "motion", "hot"] {
            set(&mut r, k, &eot_why);
        }
    }
    if r["dpu"].is_null() {
        set(&mut r, "dpu", "no_dpu");
    }
    if r["locos"].as_array().map_or(true, |l| l.is_empty()) {
        set(&mut r, "locos", "not_heard");
    }
    if r["direction"].is_null() {
        set(&mut r, "direction", "not_measured");
    }

    r["join_notes"] = json!(join_notes(&r));
    if let Some(a) = active {
        let mut x = json!({});
        for k in ACTIVE_FIELDS {
            if !a[k].is_null() {
                x[k] = a[k].clone();
            }
        }
        r["active"] = x;
    }
    r
}

#[cfg(test)]
mod tests;
