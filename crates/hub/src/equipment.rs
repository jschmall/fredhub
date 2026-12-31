//! Equipment (docs/archive/ui-design.md, A9 and A10): every locomotive radio and every EOT unit the site
//! has heard, with the train records they were on. Reads what is stored; it changes no join rule
//! and no record.
//!
//! A locomotive is linked to its trains by radio and time, not only by the visit the model
//! joined: one presence of a locomotive is often split into several visits (gaps longer than the
//! visit gap), and only the visit with the base handover joins the train. So each visit of a
//! radio is one of:
//! - `joined`: the model joined this visit to a train record;
//! - `fragment`: the radio is joined to a train whose span is no more than [`FRAGMENT_GAP_MS`]
//!   away from this visit (the nearest such train);
//! - `fits`: the model noted the radio "fits N trains: not joined" on train records near this
//!   visit (a unit near all day, a local or yard unit): shown as that, not as N trains;
//! - none: not on a train.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::params;
use serde_json::{json, Value};

use crate::db::Db;
use crate::itc::inferred;

const MIN: i64 = 60_000;

/// A visit of a radio no further than this from a train that radio is joined to is part of
/// that train's presence (Session 11 on a day of prod records: visit gaps of 12 to 60 min).
pub const FRAGMENT_GAP_MS: i64 = 60 * MIN;

/// A train record as the links need it.
#[derive(Debug, Clone, PartialEq)]
pub struct TrainRef {
    pub id: i64,
    pub anchor_ms: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub direction: Option<String>,
    pub class: &'static str,
}

impl TrainRef {
    fn json(&self) -> Value {
        json!({"id": self.id, "anchor_ms": self.anchor_ms, "direction": self.direction,
               "class": self.class, "span": {"start_ms": self.start_ms, "end_ms": self.end_ms}})
    }
    /// Time between the train's span and [start, end] (0 when they overlap).
    fn gap(&self, start: i64, end: i64) -> i64 {
        (self.start_ms - end).max(start - self.end_ms).max(0)
    }
}

/// What the stored records say about the locomotive radios.
#[derive(Debug, Default)]
pub struct Links {
    pub trains: Vec<TrainRef>,
    /// radio -> (index in `trains`, joined visit id), for records that are not locos_only.
    pub joined: HashMap<String, Vec<(usize, i64)>>,
    /// radio -> (index in `trains`, N) of the "fits N trains: not joined" notes.
    pub fits: HashMap<String, Vec<(usize, i64)>>,
    /// visit id -> its own locos_only record.
    pub own: HashMap<i64, i64>,
}

/// A radio's latest visit: id, start, end, and the serving base by then with since when.
type LatestVisit = (i64, i64, i64, Option<(String, i64)>);

/// A visit's place: what [`link_visit`] returns.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Joined(usize),
    Fragment { train: usize, gap_ms: i64 },
    Fits { n: i64, records: Vec<usize> },
    None,
}

/// "locomotive radio 49f001 fits 4 trains: not joined" -> ("49f001", 4).
pub fn fits_note(s: &str) -> Option<(&str, i64)> {
    let rest = s.strip_prefix("locomotive radio ")?;
    let (radio, rest) = rest.split_once(" fits ")?;
    let (n, rest) = rest.split_once(' ')?;
    rest.starts_with("trains").then_some(())?;
    Some((radio, n.parse().ok()?))
}

/// Where the visit `id` of `radio`, heard over [start, end], belongs (see the module comment).
pub fn link_visit(links: &Links, radio: &str, id: i64, start: i64, end: i64) -> Link {
    let joined = links.joined.get(radio).map(Vec::as_slice).unwrap_or(&[]);
    if let Some(&(t, _)) = joined.iter().find(|x| x.1 == id) {
        return Link::Joined(t);
    }
    let near = joined
        .iter()
        .map(|&(t, _)| (links.trains[t].gap(start, end), t))
        .filter(|x| x.0 <= FRAGMENT_GAP_MS)
        .min();
    if let Some((gap_ms, train)) = near {
        return Link::Fragment { train, gap_ms };
    }
    let mut n = 0;
    let mut records = Vec::new();
    for &(t, k) in links.fits.get(radio).map(Vec::as_slice).unwrap_or(&[]) {
        if links.trains[t].gap(start, end) <= FRAGMENT_GAP_MS {
            n = n.max(k);
            records.push(t);
        }
    }
    if records.is_empty() {
        Link::None
    } else {
        records.sort_by_key(|&t| links.trains[t].anchor_ms);
        records.dedup();
        Link::Fits { n, records }
    }
}

impl Link {
    pub fn json(&self, links: &Links) -> Value {
        let t = |i: usize| &links.trains[i];
        match self {
            Link::Joined(i) => json!({"link": "joined", "train": t(*i).json()}),
            Link::Fragment { train, gap_ms } => {
                json!({"link": "fragment", "train": t(*train).json(), "gap_s": gap_ms / 1000})
            }
            Link::Fits { n, records } => json!({"link": "fits", "fits": {"n": n,
                "records": records.iter().map(|&i| t(i).json()).collect::<Vec<_>>()}}),
            Link::None => json!({"link": Value::Null}),
        }
    }
}

/// The class of a stored record from its keys and EOT kind (the list's rule, `train_list::class`).
fn class_of(keys: &str, eot_kind: Option<&str>, has_locos: bool, has_dpu: bool) -> &'static str {
    let r = json!({
        "parts": keys.split(' ').collect::<Vec<_>>(),
        "eot": {"kind": eot_kind},
        "locos": if has_locos { json!([{}]) } else { json!([]) },
        "dpu": if has_dpu { json!({}) } else { Value::Null },
    });
    crate::train_list::class(&r)
}

/// One EOT unit's trains: records of class `train` (moving), with their parts.
fn eot_units_of(keys: &str) -> impl Iterator<Item = i64> + '_ {
    keys.split(' ')
        .filter_map(|k| k.strip_prefix("eot:")?.split(':').next()?.parse().ok())
}

impl Db {
    /// The links of every stored record that names a locomotive (or of `radio`'s only).
    pub fn loco_links(&self, radio: Option<&str>) -> Result<Links> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.anchor_ms, json_extract(t.record, '$.span.start_ms'), json_extract(t.record, '$.span.end_ms'),
                    t.start_ms, t.end_ms, json_extract(t.record, '$.direction.value'), t.keys,
                    json_extract(t.record, '$.eot.kind'), json_type(t.record, '$.dpu') = 'object',
                    json_extract(l.value, '$.radio_id'), json_extract(l.value, '$.visit_id'), 'loco'
             FROM train_records t, json_each(t.record, '$.locos') l
             WHERE ?1 IS NULL OR json_extract(l.value, '$.radio_id') = ?1
             UNION ALL
             SELECT t.id, t.anchor_ms, json_extract(t.record, '$.span.start_ms'), json_extract(t.record, '$.span.end_ms'),
                    t.start_ms, t.end_ms, json_extract(t.record, '$.direction.value'), t.keys,
                    json_extract(t.record, '$.eot.kind'), json_type(t.record, '$.dpu') = 'object',
                    NULL, NULL, n.value
             FROM train_records t, json_each(t.record, '$.notes') n
             WHERE n.value LIKE 'locomotive radio % fits % trains%'
               AND (?1 IS NULL OR n.value LIKE 'locomotive radio ' || ?1 || ' %')",
        )?;
        type Row = (
            i64,
            i64,
            Option<i64>,
            Option<i64>,
            i64,
            i64,
            Option<String>,
            String,
            Option<String>,
            Option<bool>,
            Option<String>,
            Option<i64>,
            String,
        );
        let rows: Vec<Row> = st
            .query_map(params![radio], |r| {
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
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut links = Links::default();
        let mut idx: HashMap<i64, usize> = HashMap::new();
        for (id, anchor, ss, se, s, e, dir, keys, kind, dpu, rid, vid, what) in rows {
            let i = *idx.entry(id).or_insert_with(|| {
                links.trains.push(TrainRef {
                    id,
                    anchor_ms: anchor,
                    start_ms: ss.unwrap_or(s),
                    end_ms: se.unwrap_or(e),
                    direction: dir,
                    class: class_of(&keys, kind.as_deref(), true, dpu.unwrap_or(false)),
                });
                links.trains.len() - 1
            });
            match (rid, vid) {
                (Some(r), Some(v)) => {
                    if links.trains[i].class == "locos_only" {
                        links.own.insert(v, id);
                    } else {
                        links.joined.entry(r).or_default().push((i, v));
                    }
                }
                _ => {
                    if let Some((r, n)) = fits_note(&what) {
                        links.fits.entry(r.to_owned()).or_default().push((i, n));
                    }
                }
            }
        }
        Ok(links)
    }

    /// The radios heard without a road number (a visit of `min_sightings` or more), newest first.
    fn radios_without_number(&self, min_sightings: i64) -> Result<Vec<Value>> {
        let mut st = self.conn.prepare(
            "SELECT v.radio_id, MIN(v.start_ms), MAX(v.end_ms), COUNT(*), SUM(v.sightings) FROM itc_visits v
             WHERE NOT EXISTS (SELECT 1 FROM itc_locos l WHERE l.radio_id = v.radio_id)
             GROUP BY v.radio_id HAVING MAX(v.sightings) >= ?1 ORDER BY MAX(v.end_ms) DESC",
        )?;
        let rows = st.query_map([min_sightings], |r| {
            Ok(
                json!({"radio_id": r.get::<_, String>(0)?, "first_ms": r.get::<_, i64>(1)?,
                      "last_sighting_ms": r.get::<_, i64>(2)?, "visits": r.get::<_, i64>(3)?,
                      "sightings": r.get::<_, i64>(4)?, "number": Value::Null}),
            )
        })?;
        let mut out: Vec<Value> = rows.collect::<rusqlite::Result<_>>()?;
        for k in self.inferred_radios(0)? {
            out.push(json!({"radio_id": k.radio_id, "first_ms": k.first_ms,
                "last_sighting_ms": k.last_ms, "visits": k.visits, "sightings": k.sightings,
                "number": Value::Null}));
        }
        out.iter_mut().for_each(inferred::add);
        out.sort_by_key(|r| std::cmp::Reverse(r["last_sighting_ms"].as_i64()));
        Ok(out)
    }

    /// The radio's latest visit that started by `now_ms`: (id, start, end, the serving base by
    /// then and since when).
    fn latest_visit(&self, radio: &str, now_ms: i64) -> Result<Option<LatestVisit>> {
        use rusqlite::OptionalExtension;
        let (visits, bases) = self.visit_table_names(radio)?;
        let v: Option<(i64, i64, i64)> = self
            .conn
            .query_row(
                &format!(
                    "SELECT id, start_ms, end_ms FROM {visits} WHERE radio_id = ?1 AND start_ms <= ?2
                     ORDER BY end_ms DESC LIMIT 1"
                ),
                params![radio, now_ms],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((id, s, e)) = v else { return Ok(None) };
        let base = self
            .conn
            .query_row(
                &format!(
                    "SELECT base_id, start_ms FROM {bases} WHERE visit_id = ?1 AND start_ms <= ?2
                     ORDER BY seq DESC LIMIT 1"
                ),
                params![id, now_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(Some((id, s, e, base)))
    }

    /// `now` (the open visit: heard within `open_ms` of `now_ms`) and `serving_base` (the last
    /// base of the latest visit) of a radio, with the train the open visit is on.
    fn now_and_base(
        &self,
        radio: &str,
        links: &Links,
        now_ms: i64,
        open_ms: i64,
    ) -> Result<(Value, Value)> {
        let Some((id, s, e, base)) = self.latest_visit(radio, now_ms)? else {
            return Ok((Value::Null, Value::Null));
        };
        let serving = base
            .as_ref()
            .map(
                |(b, since)| json!({"base_id": b, "since_ms": since, "last_ms": e, "visit_id": id}),
            )
            .unwrap_or(Value::Null);
        let now = if now_ms - e <= open_ms {
            let l = link_visit(links, radio, id, s, e);
            let mut v = json!({"visit_id": id, "start_ms": s, "last_ms": e,
                               "base_id": base.map(|b| b.0)});
            if let Link::Joined(t) | Link::Fragment { train: t, .. } = l {
                v["train"] = links.trains[t].json();
            }
            v
        } else {
            Value::Null
        };
        Ok((now, serving))
    }

    /// `/api/itc/locos` (A9): every binding with `now`, `serving_base` and `trains` (the train
    /// records the radio is joined to); `without_number`: radios heard with no road number yet.
    pub fn equipment_locos(&self, now_ms: i64, open_ms: i64) -> Result<Value> {
        let links = self.loco_links(None)?;
        let mut locos = self.itc_locos()?;
        let mut without = self.radios_without_number(3)?;
        let mut cache: HashMap<String, (Value, Value)> = HashMap::new();
        let trains_of = |radio: &str| -> usize {
            let mut ids: Vec<i64> = links
                .joined
                .get(radio)
                .into_iter()
                .flatten()
                .map(|&(t, _)| links.trains[t].id)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            ids.len()
        };
        let fits_of = |radio: &str| links.fits.get(radio).map_or(0, |f| f.len());
        for l in locos.iter_mut().chain(without.iter_mut()) {
            let radio = l["radio_id"].as_str().unwrap_or_default().to_owned();
            if !cache.contains_key(&radio) {
                let nb = self.now_and_base(&radio, &links, now_ms, open_ms)?;
                cache.insert(radio.clone(), nb);
            }
            let (now, base) = cache[&radio].clone();
            l["now"] = now;
            l["serving_base"] = base;
            l["trains"] = json!(trains_of(&radio));
            l["fits_notes"] = json!(fits_of(&radio));
        }
        Ok(json!({"locos": locos, "without_number": without}))
    }

    /// `/api/itc/locos/{radio}` (A9): the radio's bindings and visits as before, each visit with
    /// its link (`joined` / `fragment` / `fits` / null) and its own locos_only record; `trains`
    /// (the train records its visits joined: `id`, `anchor_ms`, `direction`, with the visits that
    /// joined and the fragments), `number_history` (other radios that carried the same road
    /// numbers), `now`, `serving_base`, `first_ms`, `packets`.
    pub fn equipment_loco(
        &self,
        radio: &str,
        limit: i64,
        now_ms: i64,
        open_ms: i64,
    ) -> Result<Option<Value>> {
        let Some(mut v) = self.itc_loco(radio, limit)? else {
            return Ok(None);
        };
        let links = self.loco_links(Some(radio))?;
        let mut per_train: BTreeMap<usize, (Vec<i64>, Vec<i64>)> = BTreeMap::new();
        if let Some(j) = links.joined.get(radio) {
            for &(t, vid) in j {
                per_train.entry(t).or_default().0.push(vid);
            }
        }
        let mut fits_records: Vec<usize> = Vec::new();
        let mut fits_n = 0;
        for vis in v["visits"].as_array_mut().into_iter().flatten() {
            let id = vis["id"].as_i64().unwrap_or(-1);
            let l = link_visit(
                &links,
                radio,
                id,
                vis["start_ms"].as_i64().unwrap_or(0),
                vis["end_ms"].as_i64().unwrap_or(0),
            );
            match &l {
                Link::Fragment { train, .. } => per_train.entry(*train).or_default().1.push(id),
                Link::Fits { n, records } => {
                    fits_n = fits_n.max(*n);
                    fits_records.extend(records);
                }
                _ => {}
            }
            let lj = l.json(&links);
            for (k, x) in lj.as_object().unwrap() {
                vis[k] = x.clone();
            }
            vis["record_id"] = json!(links.own.get(&id));
        }
        fits_records.sort_unstable();
        fits_records.dedup();
        let mut trains: Vec<Value> = per_train
            .into_iter()
            .map(|(t, (joined, frag))| {
                let mut x = links.trains[t].json();
                x["visits_joined"] = json!(joined);
                x["fragments"] = json!(frag);
                x
            })
            .collect();
        trains.sort_by_key(|x| std::cmp::Reverse(x["anchor_ms"].as_i64()));
        v["trains"] = json!(trains);
        v["fits"] = if fits_records.is_empty() {
            Value::Null
        } else {
            json!({"n": fits_n, "records": fits_records.len()})
        };
        let (now, base) = self.now_and_base(radio, &links, now_ms, open_ms)?;
        v["now"] = now;
        v["serving_base"] = base;
        // the same road numbers on other radios (numbers are reused, radios swapped)
        let mut st = self.conn.prepare(
            "SELECT DISTINCT o.radio_id FROM itc_locos o
             WHERE o.radio_id <> ?1 AND EXISTS (SELECT 1 FROM itc_locos m WHERE m.radio_id = ?1
                   AND m.railroad = o.railroad AND m.number = o.number)",
        )?;
        let others: Vec<String> = st
            .query_map([radio], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mine = self.itc_bindings(radio)?;
        let mut hist = Vec::new();
        for o in others {
            hist.extend(self.itc_bindings(&o)?.into_iter().filter(|b| {
                mine.iter()
                    .any(|m| m.railroad == b.railroad && m.number == b.number)
            }));
        }
        hist.sort_by_key(|b| b.first_ms);
        let hist: Vec<Value> = hist
            .iter()
            .map(|b| {
                json!({"radio_id": b.radio_id, "railroad": b.railroad, "number": b.number,
                       "first_ms": b.first_ms, "last_ms": b.last_ms, "source": b.source})
            })
            .collect();
        v["number_history"] = json!(hist);
        let (first, packets): (Option<i64>, i64) = self.conn.query_row(
            "SELECT MIN(f), (SELECT COALESCE(SUM(packets), 0) FROM itc_locos WHERE radio_id = ?1) FROM (
                SELECT MIN(first_ms) f FROM itc_locos WHERE radio_id = ?1
                UNION ALL SELECT MIN(first_ms) FROM itc_sightings WHERE radio_id = ?1)",
            [radio],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        v["first_ms"] = json!(first);
        v["packets"] = json!(packets);
        let (n, last): (i64, Option<i64>) = self.conn.query_row(
            "SELECT COALESCE(SUM(n), 0), MAX(last_ms) FROM itc_sightings WHERE radio_id = ?1",
            [radio],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        v["sightings_total"] = json!(n);
        v["last_sighting_ms"] = json!(last);
        Ok(Some(v))
    }

    /// The train records of every EOT unit: unit -> records (class `train`, newest first).
    fn eot_trains(&self, unit: Option<i64>) -> Result<HashMap<i64, Vec<TrainRef>>> {
        let pat = unit.map(|u| format!("% eot:{u}:%"));
        let mut st = self.conn.prepare(
            "SELECT id, anchor_ms, json_extract(record, '$.span.start_ms'), json_extract(record, '$.span.end_ms'),
                    start_ms, end_ms, json_extract(record, '$.direction.value'), keys,
                    json_extract(record, '$.eot.kind'), json_array_length(record, '$.locos') > 0,
                    json_type(record, '$.dpu') = 'object'
             FROM train_records WHERE ' ' || keys LIKE COALESCE(?1, '% eot:%') ORDER BY anchor_ms DESC",
        )?;
        let mut out: HashMap<i64, Vec<TrainRef>> = HashMap::new();
        let rows = st.query_map(params![pat], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<bool>>(9)?,
                r.get::<_, Option<bool>>(10)?,
            ))
        })?;
        for row in rows {
            let (id, anchor, ss, se, s, e, dir, keys, kind, locos, dpu) = row?;
            let t = TrainRef {
                id,
                anchor_ms: anchor,
                start_ms: ss.unwrap_or(s),
                end_ms: se.unwrap_or(e),
                direction: dir,
                class: class_of(
                    &keys,
                    kind.as_deref(),
                    locos.unwrap_or(false),
                    dpu.unwrap_or(false),
                ),
            };
            for u in eot_units_of(&keys) {
                if unit.is_none_or(|x| x == u) {
                    out.entry(u).or_default().push(t.clone());
                }
            }
        }
        Ok(out)
    }

    /// `/api/units` (A10): the units as before, with `trains` (records of class `train` with
    /// this unit), `records` (all its records), `hot_frames`, `last_polling_ms` (the last HOT
    /// command to it), `min_pressure` / `max_pressure` over its passes.
    pub fn equipment_units(&self, limit: i64) -> Result<Vec<Value>> {
        let units = self.units(limit)?;
        let recs = self.eot_trains(None)?;
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT COALESCE(SUM(hot_frames), 0), MIN(min_pressure), MAX(max_pressure),
                    (SELECT MAX(ts_ms) FROM frames WHERE unit_addr = ?1 AND kind = 'hot')
             FROM passes WHERE unit_addr = ?1 AND {}",
            crate::db::CORROBORATED
        ))?;
        let mut out = Vec::new();
        for u in units {
            let (hot, lo, hi, poll): (i64, Option<i64>, Option<i64>, Option<i64>) = st
                .query_row([u.unit_addr], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
            let r = recs.get(&u.unit_addr).map(Vec::as_slice).unwrap_or(&[]);
            let mut v = serde_json::to_value(&u)?;
            v["trains"] = json!(r.iter().filter(|t| t.class == "train").count());
            v["records"] = json!(r.len());
            v["last_train"] = r
                .iter()
                .find(|t| t.class == "train")
                .map_or(Value::Null, TrainRef::json);
            v["hot_frames"] = json!(hot);
            v["last_polling_ms"] = json!(poll);
            v["min_pressure"] = json!(lo);
            v["max_pressure"] = json!(hi);
            out.push(v);
        }
        Ok(out)
    }

    /// The records of one EOT unit (newest first), for `/api/units/{addr}` (A10).
    pub fn unit_records(&self, unit: i64) -> Result<Vec<Value>> {
        Ok(self
            .eot_trains(Some(unit))?
            .remove(&unit)
            .unwrap_or_default()
            .iter()
            .map(TrainRef::json)
            .collect())
    }

    /// The last HOT command to a unit and how many its passes hold.
    pub fn unit_polling(&self, unit: i64) -> Result<(Option<i64>, i64)> {
        Ok(self.conn.query_row(
            &format!(
                "SELECT (SELECT MAX(ts_ms) FROM frames WHERE unit_addr = ?1 AND kind = 'hot'),
                        (SELECT COALESCE(SUM(hot_frames), 0) FROM passes WHERE unit_addr = ?1 AND {})",
                crate::db::CORROBORATED
            ),
            [unit],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}

#[cfg(test)]
mod tests;
