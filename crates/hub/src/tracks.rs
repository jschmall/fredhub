//! Railway lines near the station, from OpenStreetMap (Overpass API), cached on disk.
//!
//! Used for the map and for the distance from the station to the nearest track, which the
//! speed estimate needs. Fetched once, refreshed every `REFRESH_DAYS`; a failed fetch keeps
//! the cached copy and is retried after 1, 2, 5, 15 minutes, then hourly.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

const REFRESH_DAYS: i64 = 30;
/// Waits after failed fetches (Overpass servers are often busy), then hourly.
const RETRY_MIN: [u64; 5] = [1, 2, 5, 15, 60];
const EARTH_R: f64 = 6_371_000.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub id: i64,
    pub name: Option<String>,
    /// OSM `usage`: main, branch, industrial, ... (None for sidings, yards and spurs too)
    pub usage: Option<String>,
    /// OSM `service`: siding, yard, spur, crossover
    pub service: Option<String>,
    /// [lat, lon] points
    pub coords: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tracks {
    pub fetched_ms: i64,
    pub radius_m: f64,
    pub lat: f64,
    pub lon: f64,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Nearest {
    pub distance_m: f64,
    pub line_id: i64,
    pub name: Option<String>,
    pub usage: Option<String>,
    /// Closest point of the line, [lat, lon].
    pub point: [f64; 2],
}

impl Line {
    fn is_main(&self) -> bool {
        self.usage.as_deref() == Some("main") && self.service.is_none()
    }
}

impl Tracks {
    /// Nearest line of any kind and nearest main line.
    pub fn nearest(&self) -> (Option<Nearest>, Option<Nearest>) {
        let mut any: Option<Nearest> = None;
        let mut main: Option<Nearest> = None;
        for l in &self.lines {
            let Some((d, p)) = distance_to(self.lat, self.lon, &l.coords) else {
                continue;
            };
            let n = Nearest {
                distance_m: d.round(),
                line_id: l.id,
                name: l.name.clone(),
                usage: l.usage.clone(),
                point: p,
            };
            if any.as_ref().map_or(true, |a| d < a.distance_m) {
                any = Some(n.clone());
            }
            if l.is_main() && main.as_ref().map_or(true, |a| d < a.distance_m) {
                main = Some(n);
            }
        }
        (any, main)
    }
}

/// Distance (m) from a point to a polyline and the closest point on it (local flat projection,
/// fine within tens of km).
pub fn distance_to(lat: f64, lon: f64, coords: &[[f64; 2]]) -> Option<(f64, [f64; 2])> {
    let kx = EARTH_R * lat.to_radians().cos() * std::f64::consts::PI / 180.0;
    let ky = EARTH_R * std::f64::consts::PI / 180.0;
    let xy = |c: &[f64; 2]| ((c[1] - lon) * kx, (c[0] - lat) * ky);
    let mut best: Option<(f64, [f64; 2])> = None;
    let pts: Vec<(f64, f64)> = coords.iter().map(xy).collect();
    let segs: Vec<((f64, f64), (f64, f64))> = if pts.len() == 1 {
        vec![(pts[0], pts[0])]
    } else {
        pts.windows(2).map(|w| (w[0], w[1])).collect()
    };
    for (a, b) in segs {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 {
            (-(a.0 * dx + a.1 * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (px, py) = (a.0 + t * dx, a.1 + t * dy);
        let d = (px * px + py * py).sqrt();
        if best.map_or(true, |(bd, _)| d < bd) {
            best = Some((d, [lat + py / ky, lon + px / kx]));
        }
    }
    best
}

/// Parse an Overpass `out geom tags` answer.
pub fn parse_overpass(v: &serde_json::Value) -> Vec<Line> {
    let mut out = Vec::new();
    for e in v["elements"].as_array().into_iter().flatten() {
        if e["type"] != "way" {
            continue;
        }
        let coords: Vec<[f64; 2]> = e["geometry"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some([p["lat"].as_f64()?, p["lon"].as_f64()?]))
            .collect();
        if coords.is_empty() {
            continue;
        }
        let tag = |k: &str| e["tags"][k].as_str().map(str::to_owned);
        out.push(Line {
            id: e["id"].as_i64().unwrap_or(0),
            name: tag("name").or_else(|| tag("ref")),
            usage: tag("usage"),
            service: tag("service"),
            coords,
        });
    }
    out
}

pub struct Source {
    pub cache: PathBuf,
    pub url: String,
    pub lat: f64,
    pub lon: f64,
    pub radius_m: f64,
}

impl Source {
    /// The cached copy, if it is for this location and radius.
    pub fn load_cache(&self) -> Option<Tracks> {
        let t: Tracks = serde_json::from_slice(&std::fs::read(&self.cache).ok()?).ok()?;
        let same = (t.lat - self.lat).abs() < 1e-6
            && (t.lon - self.lon).abs() < 1e-6
            && (t.radius_m - self.radius_m).abs() < 1.0;
        same.then_some(t)
    }

    fn fetch(&self) -> Result<Tracks> {
        let q = format!(
            "[out:json][timeout:60];way[\"railway\"=\"rail\"](around:{:.0},{:.6},{:.6});out geom tags;",
            self.radius_m, self.lat, self.lon
        );
        let body: serde_json::Value = ureq::post(&self.url)
            .set("User-Agent", concat!("fredhub/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(90))
            .send_form(&[("data", &q)])
            .context("overpass request")?
            .into_json()
            .context("overpass answer")?;
        let t = Tracks {
            fetched_ms: chrono::Utc::now().timestamp_millis(),
            radius_m: self.radius_m,
            lat: self.lat,
            lon: self.lon,
            lines: parse_overpass(&body),
        };
        let tmp = self.cache.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&t)?)?;
        std::fs::rename(&tmp, &self.cache)?;
        Ok(t)
    }

    /// Keep `slot` filled: use the cache, fetch when missing or older than `REFRESH_DAYS`.
    pub async fn run(self, slot: std::sync::Arc<std::sync::Mutex<Option<Tracks>>>) {
        let src = std::sync::Arc::new(self);
        if let Some(t) = src.load_cache() {
            *slot.lock().unwrap() = Some(t);
        }
        let mut failures = 0usize;
        loop {
            let age_ms = slot
                .lock()
                .unwrap()
                .as_ref()
                .map(|t| chrono::Utc::now().timestamp_millis() - t.fetched_ms);
            let wait = match age_ms {
                Some(a) if a < REFRESH_DAYS * 86_400_000 => {
                    Duration::from_millis((REFRESH_DAYS * 86_400_000 - a) as u64)
                }
                _ => {
                    let s = src.clone();
                    match tokio::task::spawn_blocking(move || s.fetch()).await {
                        Ok(Ok(t)) => {
                            eprintln!(
                                "fredhub: {} railway lines within {:.0} km from OpenStreetMap",
                                t.lines.len(),
                                t.radius_m / 1000.0
                            );
                            *slot.lock().unwrap() = Some(t);
                            failures = 0;
                            continue;
                        }
                        Ok(Err(e)) => eprintln!("fredhub: railway lines not fetched: {e:#}"),
                        Err(e) => eprintln!("fredhub: railway lines not fetched: {e}"),
                    }
                    failures += 1;
                    Duration::from_secs(60 * RETRY_MIN[(failures - 1).min(RETRY_MIN.len() - 1)])
                }
            };
            tokio::time::sleep(wait).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_to_a_line() {
        // a north-south line 0.01 deg of longitude east of the point, at 45 N: ~786 m
        let c = [[44.9, -99.99], [45.1, -99.99]];
        let (d, p) = distance_to(45.0, -100.0, &c).unwrap();
        assert!((d - 786.0).abs() < 5.0, "{d}");
        assert!(
            (p[0] - 45.0).abs() < 1e-6 && (p[1] + 99.99).abs() < 1e-9,
            "{p:?}"
        );
        // beyond the end of the line: distance to the end point
        let (d, _) = distance_to(45.2, -99.99, &c).unwrap();
        assert!((d - 11_119.0).abs() < 20.0, "{d}");
    }

    #[test]
    fn parses_overpass_and_finds_the_nearest_main_line() {
        let v = serde_json::json!({"elements": [
            {"type": "way", "id": 1, "tags": {"railway": "rail", "service": "siding"},
             "geometry": [{"lat": 45.0, "lon": -99.999}, {"lat": 45.001, "lon": -99.999}]},
            {"type": "way", "id": 2, "tags": {"railway": "rail", "usage": "main", "name": "Example Subdivision"},
             "geometry": [{"lat": 44.99, "lon": -99.99}, {"lat": 45.01, "lon": -99.99}]},
            {"type": "node", "id": 3}
        ]});
        let t = Tracks {
            fetched_ms: 0,
            radius_m: 1000.0,
            lat: 45.0,
            lon: -100.0,
            lines: parse_overpass(&v),
        };
        assert_eq!(t.lines.len(), 2);
        let (any, main) = t.nearest();
        assert_eq!(any.unwrap().line_id, 1);
        let m = main.unwrap();
        assert_eq!(
            (m.line_id, m.name.as_deref()),
            (2, Some("Example Subdivision"))
        );
        assert!((m.distance_m - 786.0).abs() < 5.0);
    }
}
