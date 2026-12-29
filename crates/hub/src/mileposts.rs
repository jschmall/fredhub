//! Rail mileposts near the station: the Rail Mileposts of the Federal Railroad Administration, in the
//! copy of the Bureau of Transportation Statistics (US government work, no key), cached on disk
//! (`mileposts.json`).
//!
//! The same areas, tries and times as the rail crossings ([`crate::crossings`]). The file has whole
//! miles, and its positions are approximate. It does not tell the railroad, and its subdivision is
//! often a filler value, so only the number and the position are kept.

use crate::crossings::{areas, ask, in_reach, keep_current, Area, Slot, MAX_ROWS, PAUSE};
use crate::tracks::CorridorFn;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Milepost {
    pub mp: i64,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mileposts {
    pub fetched_ms: i64,
    pub radius_m: f64,
    pub lat: f64,
    pub lon: f64,
    pub corridor: Vec<[f64; 2]>,
    pub mileposts: Vec<Milepost>,
}

/// Everything the background task needs. `url` is the address of the ArcGIS layer.
pub struct Source {
    pub cache: PathBuf,
    pub url: String,
    pub lat: f64,
    pub lon: f64,
    pub radius_m: f64,
    pub corridor: CorridorFn,
}

/// A row of the file with its number there, or None without a milepost or a position.
fn milepost(r: &Value) -> Option<(i64, Milepost)> {
    let a = &r["attributes"];
    let deg = |k: &str, max: f64| {
        let x = a[k].as_f64().filter(|x| x.abs() <= max)?;
        Some((x * 1e6).round() / 1e6)
    };
    let m = Milepost {
        mp: a["MILEPOST"].as_i64().filter(|n| *n >= 0)?,
        lat: deg("LAT", 90.0)?,
        lon: deg("LON", 180.0)?,
    };
    Some((a["OBJECTID"].as_i64()?, m))
}

impl Source {
    /// The cached mileposts, if they are for this position and radius.
    pub fn load_cache(&self) -> Option<Mileposts> {
        let c: Mileposts = serde_json::from_slice(&std::fs::read(&self.cache).ok()?).ok()?;
        let same = (c.lat - self.lat).abs() < 1e-6
            && (c.lon - self.lon).abs() < 1e-6
            && (c.radius_m - self.radius_m).abs() < 1.0;
        same.then_some(c)
    }

    /// One request for a box. ArcGIS sends its errors with status 200.
    fn get(&self, a: &Area, more: &[(&str, &str)], pause: Duration) -> Result<Value> {
        let b = format!("{},{},{},{}", a.w, a.s, a.e, a.n);
        let mut q = vec![
            ("f", "json"),
            ("where", "1=1"),
            ("geometry", &b),
            ("geometryType", "esriGeometryEnvelope"),
            ("inSR", "4326"),
        ];
        q.extend_from_slice(more);
        let v: Value = ask(&format!("{}/query", self.url), &q, pause).context("milepost file")?;
        let error = v["error"]["code"].as_i64();
        anyhow::ensure!(error.is_none(), "milepost file: error {error:?}");
        Ok(v)
    }

    /// Every row of a box: as many as the server counts there. It sends 2,000 at most in one answer.
    fn rows(&self, a: &Area, pause: Duration) -> Result<Vec<Value>> {
        let n = self.get(a, &[("returnCountOnly", "true")], pause)?["count"]
            .as_u64()
            .context("the milepost file gave no count")? as usize;
        anyhow::ensure!(n <= MAX_ROWS, "{n} mileposts in one box are too many");
        let mut rows = Vec::new();
        while rows.len() < n {
            let from = rows.len().to_string();
            let page = [
                ("outFields", "OBJECTID,MILEPOST,LAT,LON"),
                ("returnGeometry", "false"),
                ("orderByFields", "OBJECTID"),
                ("resultOffset", from.as_str()),
            ];
            let mut v = self.get(a, &page, pause)?;
            match v["features"].as_array_mut() {
                Some(f) if !f.is_empty() => rows.append(f),
                _ => break,
            }
        }
        anyhow::ensure!(
            rows.len() == n,
            "the answer is not complete: {} of {n} mileposts",
            rows.len()
        );
        Ok(rows)
    }

    fn fetch(&self, corridor: Vec<[f64; 2]>, pause: Duration) -> Result<Mileposts> {
        let mut found = std::collections::BTreeMap::new();
        for a in areas(self.lat, self.lon, self.radius_m, &corridor) {
            for (id, m) in self.rows(&a, pause)?.iter().filter_map(milepost) {
                let station = [self.lat, self.lon];
                if in_reach([m.lat, m.lon], station, self.radius_m, &corridor) {
                    found.insert(id, m);
                }
            }
        }
        let c = Mileposts {
            fetched_ms: chrono::Utc::now().timestamp_millis(),
            radius_m: self.radius_m,
            lat: self.lat,
            lon: self.lon,
            corridor,
            mileposts: found.into_values().collect(),
        };
        let tmp = self.cache.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&c)?)?;
        std::fs::rename(&tmp, &self.cache)?;
        Ok(c)
    }

    /// Keep `slot` current, for as long as the hub runs.
    pub fn run(self, slot: Slot<Mileposts>) {
        keep_current(
            slot,
            &self.corridor,
            "mileposts",
            |c| (c.fetched_ms, &c.corridor),
            |c| c.mileposts.len(),
            |line| self.fetch(line, PAUSE),
        );
    }
}

#[cfg(test)]
mod tests;
