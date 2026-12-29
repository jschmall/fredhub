//! Road numbers that the radio ID suggests ([`link::inferred_road`]). Worked out on each read and
//! never stored: only a decoded address binds a number to a radio ([`super::bind_loco`]).

use anyhow::Result;
use fredhub_core::itc::link;
use serde_json::{json, Value};

use super::{known_base, VisitTables, LOCO_VISITS, RADIO_VISITS};
use crate::db::Db;

/// A radio that nothing shows to be a locomotive counts from this many sightings in one visit.
pub const MIN_SIGHTINGS: i64 = 3;

/// `{railroad, number}` for a radio ID (6 hex digits), if it is of a known form.
pub fn of(radio: &str) -> Option<Value> {
    let id = u32::from_str_radix(radio, 16).ok()?;
    let (rr, n) = link::inferred_road(id)?;
    Some(json!({"railroad": rr, "number": n.to_string()}))
}

/// Give an object with `radio_id` and no decoded `number` its `inferred` number.
pub fn add(v: &mut Value) {
    if v["number"].is_null() {
        if let Some(i) = v["radio_id"].as_str().and_then(of) {
            v["inferred"] = i;
        }
    }
}

/// The same for the locomotives of train records.
pub fn add_to_trains<'a>(trains: impl IntoIterator<Item = &'a mut Value>) {
    for t in trains {
        for l in t
            .get_mut("locos")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            add(l);
        }
    }
}

/// SQL: `col` is a radio ID of a known form.
fn in_ranges(col: &str) -> String {
    let r: Vec<String> = link::ROAD_RANGES
        .iter()
        .map(|(_, a, b, _)| format!("{col} BETWEEN '{a:06x}' AND '{b:06x}'"))
        .collect();
    format!("({})", r.join(" OR "))
}

/// A radio with an inferred number that gave no address yet: its visits are in the table of the
/// radios that nothing shows to be locomotives.
pub struct Kept {
    pub radio_id: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub visits: i64,
    pub sightings: i64,
}

impl Db {
    /// The [`Kept`] radios heard since `since`, newest first.
    pub fn inferred_radios(&self, since: i64) -> Result<Vec<Kept>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT radio_id, MIN(start_ms), MAX(end_ms), COUNT(*), SUM(sightings) FROM itc_radio_visits
             WHERE {} GROUP BY radio_id HAVING MAX(sightings) >= ?1 AND MAX(end_ms) >= ?2
             ORDER BY MAX(end_ms) DESC",
            in_ranges("radio_id")
        ))?;
        let rows = st
            .query_map([MIN_SIGHTINGS, since], |r| {
                Ok(Kept {
                    radio_id: r.get(0)?,
                    first_ms: r.get(1)?,
                    last_ms: r.get(2)?,
                    visits: r.get(3)?,
                    sightings: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for k in rows {
            if !known_base(&self.conn, &k.radio_id)? {
                out.push(k);
            }
        }
        Ok(out)
    }

    /// Where the visits of `radio` are, for the reads. The other table only for a radio of a known
    /// form, because most of its radios are waysides.
    pub(super) fn visit_tables(&self, radio: &str) -> Result<VisitTables> {
        let kept = of(radio).is_some()
            && !known_base(&self.conn, radio)?
            && !self
                .conn
                .prepare_cached("SELECT 1 FROM itc_visits WHERE radio_id = ?1")?
                .exists([radio])?;
        Ok(if kept { RADIO_VISITS } else { LOCO_VISITS })
    }

    /// The names of the tables of [`Self::visit_tables`]: visits, bases.
    pub fn visit_table_names(&self, radio: &str) -> Result<(&'static str, &'static str)> {
        let t = self.visit_tables(radio)?;
        Ok((t.visits, t.bases))
    }
}
