//! Railway lines near the station, from OpenStreetMap (Overpass API), cached on disk.
//!
//! Used for the map and for the distance from the station to the nearest track, which the
//! speed estimate needs. Two areas in one query: a circle around the station, and a corridor
//! `CORRIDOR_M` wide on each side of the station's line (its waysides in milepost order), so
//! the map can draw the whole line along the rail however far it runs (#5). Fetched once,
//! refreshed every `REFRESH_DAYS` and when the line's waysides move (checked every
//! `CHECK_S`); a failed fetch keeps the cached copy and is retried after 1, 2, 5, 15 minutes,
//! then hourly.

use crate::train_model::NEAR_LINE_M;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

const REFRESH_DAYS: i64 = 30;
/// Waits after failed fetches (Overpass servers are often busy), then hourly.
const RETRY_MIN: [u64; 5] = [1, 2, 5, 15, 60];
const EARTH_R: f64 = 6_371_000.0;
/// Half-width of the corridor along the station's line. The rail between two waysides bows
/// away from the straight chord on curves (about 450 m for a 3 km chord that is 6 % longer
/// than the chord, more on longer gaps); 2 km keeps the rail and its sidings inside, and the
/// area stays far smaller than the 25 km circle (80 km of line: about 320 km2 vs 1,960 km2).
pub const CORRIDOR_M: f64 = 2_000.0;
/// At most this many corridor points go into the query (longer lines are thinned).
const CORRIDOR_MAX_PTS: usize = 200;
/// Main lines nearer than this to the nearest track of another one (or than this share of its
/// distance) are tracks of one line for the Doppler speed.
const SAME_LINE_M: f64 = 30.0;
const SAME_LINE_FRAC: f64 = 0.1;
/// How often the line is compared with the cached corridor.
const CHECK_S: u64 = 300;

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
    /// The corridor the lines were fetched for ([lat, lon] points; empty = circle only).
    #[serde(default)]
    pub corridor: Vec<[f64; 2]>,
    #[serde(default)]
    pub corridor_m: f64,
    /// The answer was checked to be complete. Versions before 0.32.0 did not check it.
    #[serde(default)]
    pub complete: bool,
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

    /// The distances that a passing train can have: the nearest main line first (else the nearest
    /// line of any kind, alone), then each other main line within [`NEAR_LINE_M`]. A way counts
    /// where the line comes nearest: its nearest point is not an end, or the line goes on from
    /// that end and gets no nearer. Tracks at about the same distance count as one.
    pub fn distances(&self) -> Vec<f64> {
        let (any, main) = self.nearest();
        let Some(main) = main else {
            return any.map(|n| n.distance_m).into_iter().collect();
        };
        let at = |l: &Line| distance_to(self.lat, self.lon, &l.coords);
        let mut more: Vec<f64> = Vec::new();
        for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.is_main()) {
            let Some((d, p)) = at(l).filter(|(d, _)| *d <= NEAR_LINE_M) else {
                continue;
            };
            let near = |c: &[f64; 2]| (c[0] - p[0]).abs() < 1e-6 && (c[1] - p[1]).abs() < 1e-6;
            if let Some(end) = [l.coords.first(), l.coords.last()]
                .into_iter()
                .flatten()
                .find(|c| near(c))
            {
                let mut on = self
                    .lines
                    .iter()
                    .enumerate()
                    .filter(|(k, o)| *k != i && o.coords.contains(end))
                    .filter_map(|(_, o)| at(o).map(|(x, _)| x))
                    .peekable();
                if on.peek().is_none() || on.any(|x| x < d - 1.0) {
                    continue;
                }
            }
            more.push(d.round());
        }
        more.sort_by(f64::total_cmp);
        let mut out = vec![main.distance_m];
        for d in more {
            let last = out[out.len() - 1];
            if d - last > (SAME_LINE_FRAC * last).max(SAME_LINE_M) {
                out.push(d);
            }
        }
        out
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

/// Overpass reports a query that ran out of time or memory with status 200 and a `remark`; the
/// lines are missing then, all or in part.
fn check_complete(v: &serde_json::Value) -> Result<()> {
    anyhow::ensure!(v["elements"].is_array(), "the answer has no list of lines");
    let remark = v["remark"].as_str().unwrap_or("");
    let low = remark.to_ascii_lowercase();
    let failed = ["error", "timed out", "out of memory"]
        .iter()
        .any(|w| low.contains(w));
    anyhow::ensure!(!failed, "the answer is not complete: {remark}");
    Ok(())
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

/// The corridor of the station's line: its waysides' positions in milepost order, rounded to
/// 1e-4 degrees (about 10 m, so small edits do not refetch), repeats dropped, thinned to
/// `CORRIDOR_MAX_PTS` (first and last kept).
pub fn corridor_from(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let r = |x: f64| (x * 1e4).round() / 1e4;
    let mut v: Vec<[f64; 2]> = Vec::new();
    for p in points {
        let q = [r(p[0]), r(p[1])];
        if v.last() != Some(&q) {
            v.push(q);
        }
    }
    if v.len() > CORRIDOR_MAX_PTS {
        let n = v.len();
        let step = (n - 1) as f64 / (CORRIDOR_MAX_PTS - 1) as f64;
        v = (0..CORRIDOR_MAX_PTS)
            .map(|k| v[((k as f64 * step).round() as usize).min(n - 1)])
            .collect();
    }
    v
}

/// The Overpass query: rail ways around the station, plus (with 2 or more points) along the
/// corridor (`around` with a linestring). One way found by both comes back once.
pub fn query(lat: f64, lon: f64, radius_m: f64, corridor: &[[f64; 2]]) -> String {
    let mut q = format!(
        "[out:json][timeout:90];(way[\"railway\"=\"rail\"](around:{radius_m:.0},{lat:.6},{lon:.6});"
    );
    if corridor.len() >= 2 {
        let pts: Vec<String> = corridor
            .iter()
            .map(|p| format!("{:.4},{:.4}", p[0], p[1]))
            .collect();
        q += &format!(
            "way[\"railway\"=\"rail\"](around:{CORRIDOR_M:.0},{});",
            pts.join(",")
        );
    }
    q + ");out geom tags;"
}

/// The current corridor (the station's line from the database); empty without a line.
pub type CorridorFn = Box<dyn Fn() -> Vec<[f64; 2]> + Send + Sync>;

pub struct Source {
    pub cache: PathBuf,
    pub url: String,
    pub lat: f64,
    pub lon: f64,
    pub radius_m: f64,
    pub corridor: CorridorFn,
}

/// Whether `t` must be fetched again: too old, fetched for another corridor, or without lines and
/// never checked (an older version kept the answer of a query that ran out of time).
pub fn stale(t: &Tracks, corridor: &[[f64; 2]], now_ms: i64) -> bool {
    now_ms - t.fetched_ms >= REFRESH_DAYS * 86_400_000
        || t.corridor != corridor
        || (t.lines.is_empty() && !t.complete)
}

impl Source {
    /// The cached copy, if it is for this location and radius (it is shown even when the
    /// corridor changed; `run` then fetches again).
    pub fn load_cache(&self) -> Option<Tracks> {
        let t: Tracks = serde_json::from_slice(&std::fs::read(&self.cache).ok()?).ok()?;
        let same = (t.lat - self.lat).abs() < 1e-6
            && (t.lon - self.lon).abs() < 1e-6
            && (t.radius_m - self.radius_m).abs() < 1.0;
        same.then_some(t)
    }

    fn fetch(&self, corridor: Vec<[f64; 2]>) -> Result<Tracks> {
        let q = query(self.lat, self.lon, self.radius_m, &corridor);
        let body: serde_json::Value = ureq::post(&self.url)
            .set("User-Agent", concat!("fredhub/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(120))
            .send_form(&[("data", &q)])
            .context("overpass request")?
            .into_json()
            .context("overpass answer")?;
        check_complete(&body)?;
        let t = Tracks {
            fetched_ms: chrono::Utc::now().timestamp_millis(),
            radius_m: self.radius_m,
            lat: self.lat,
            lon: self.lon,
            corridor_m: if corridor.len() >= 2 { CORRIDOR_M } else { 0.0 },
            corridor,
            complete: true,
            lines: parse_overpass(&body),
        };
        let tmp = self.cache.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&t)?)?;
        std::fs::rename(&tmp, &self.cache)?;
        Ok(t)
    }

    /// Keep `slot` filled: use the cache; fetch when missing, older than `REFRESH_DAYS`, or
    /// fetched for another corridor (line data imported or changed: checked every `CHECK_S`).
    pub async fn run(self, slot: std::sync::Arc<std::sync::Mutex<Option<Tracks>>>) {
        let src = std::sync::Arc::new(self);
        if let Some(t) = src.load_cache() {
            *slot.lock().unwrap() = Some(t);
        }
        let mut failures = 0usize;
        let mut retry_at: Option<std::time::Instant> = None;
        loop {
            let s = src.clone();
            let want = tokio::task::spawn_blocking(move || corridor_from(&(s.corridor)()))
                .await
                .unwrap_or_default();
            let now_ms = chrono::Utc::now().timestamp_millis();
            let need = slot
                .lock()
                .unwrap()
                .as_ref()
                .map_or(true, |t| stale(t, &want, now_ms));
            if need && retry_at.map_or(true, |r| std::time::Instant::now() >= r) {
                let s = src.clone();
                let res = tokio::task::spawn_blocking(move || s.fetch(want))
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r);
                match res {
                    Ok(t) => {
                        let along = if t.corridor.len() >= 2 {
                            format!(
                                " and {:.0} km of the station's line ({} points)",
                                t.corridor_m / 1000.0,
                                t.corridor.len()
                            )
                        } else {
                            String::new()
                        };
                        eprintln!(
                            "fredhub: {} railway lines within {:.0} km{along} from OpenStreetMap",
                            t.lines.len(),
                            t.radius_m / 1000.0
                        );
                        *slot.lock().unwrap() = Some(t);
                        failures = 0;
                        retry_at = None;
                    }
                    Err(e) => {
                        eprintln!("fredhub: railway lines not fetched: {e:#}");
                        failures += 1;
                        let m = RETRY_MIN[(failures - 1).min(RETRY_MIN.len() - 1)];
                        retry_at = Some(std::time::Instant::now() + Duration::from_secs(60 * m));
                    }
                }
            }
            // a pending retry may come before the next check
            let check = Duration::from_secs(CHECK_S);
            let wait = retry_at
                .map(|r| {
                    r.saturating_duration_since(std::time::Instant::now())
                        .min(check)
                })
                .unwrap_or(check)
                .max(Duration::from_secs(1));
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
            corridor: vec![],
            corridor_m: 0.0,
            complete: true,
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

    #[test]
    fn query_circle_alone_and_with_the_corridor() {
        let q = query(45.0, -100.0, 25_000.0, &[]);
        assert_eq!(
            q,
            "[out:json][timeout:90];(way[\"railway\"=\"rail\"](around:25000,45.000000,-100.000000););out geom tags;"
        );
        // one point is no corridor
        assert_eq!(query(45.0, -100.0, 25_000.0, &[[45.1, -100.1]]), q);
        let q = query(45.0, -100.0, 25_000.0, &[[45.1, -100.1], [45.2, -100.25]]);
        assert!(
            q.contains(
                "way[\"railway\"=\"rail\"](around:2000,45.1000,-100.1000,45.2000,-100.2500);"
            ),
            "{q}"
        );
        assert!(q.starts_with("[out:json][timeout:90];(way") && q.ends_with(");out geom tags;"));
    }

    #[test]
    fn corridor_rounds_drops_repeats_and_thins() {
        let c = corridor_from(&[
            [45.000_01, -100.000_04],
            [45.000_02, -100.000_03],
            [45.01, -100.0],
        ]);
        assert_eq!(c, vec![[45.0, -100.0], [45.01, -100.0]]);
        let long: Vec<[f64; 2]> = (0..1000)
            .map(|i| [45.0 + i as f64 * 0.001, -100.0])
            .collect();
        let c = corridor_from(&long);
        assert_eq!(c.len(), CORRIDOR_MAX_PTS);
        assert_eq!(
            (c[0], *c.last().unwrap()),
            ([45.0, -100.0], [45.999, -100.0])
        );
        assert!(corridor_from(&[]).is_empty());
    }

    /// The station at 45 N, 100 W; a point `x` metres east and `y` metres north of it.
    fn pt(x: f64, y: f64) -> [f64; 2] {
        [45.0 + y / 111_194.9, -100.0 + x / 78_626.7]
    }

    fn tracks(lines: &[(&str, &[[f64; 2]])]) -> Tracks {
        let lines = lines.iter().zip(1..).map(|((usage, c), id)| Line {
            id,
            name: None,
            usage: Some(usage.to_string()),
            service: None,
            coords: c.to_vec(),
        });
        Tracks {
            fetched_ms: 0,
            radius_m: 25_000.0,
            lat: 45.0,
            lon: -100.0,
            corridor: vec![],
            corridor_m: 0.0,
            complete: true,
            lines: lines.collect(),
        }
    }

    #[test]
    fn distances_of_the_lines_near_the_station() {
        // north-south, `x` metres east
        let ns = |x: f64| [pt(x, -9000.0), pt(x, 9000.0)];
        let d = |l: &[(&str, &[[f64; 2]])]| tracks(l).distances();
        let one = ns(700.0);
        assert_eq!(d(&[("main", &one)]), [700.0]);
        // one line in three ways, with a second track: still one distance
        let (a, b, c) = (
            [pt(700.0, -9000.0), pt(700.0, -2000.0)],
            [pt(700.0, -2000.0), pt(700.0, 2000.0)],
            [pt(700.0, 2000.0), pt(900.0, 9000.0)],
        );
        let second = ns(715.0);
        assert_eq!(
            d(&[("main", &a), ("main", &b), ("main", &c), ("main", &second)]),
            [700.0]
        );
        // the nearest point is where two ways meet
        let (a, b) = (
            [pt(700.0, -9000.0), pt(700.0, 0.0)],
            [pt(700.0, 0.0), pt(700.0, 9000.0)],
        );
        assert_eq!(
            d(&[("main", &ns(200.0)), ("main", &a), ("main", &b)]),
            [200.0, 700.0]
        );
        // a second line beside it, and one across it
        assert_eq!(d(&[("main", &ns(1500.0)), ("main", &one)]), [700.0, 1500.0]);
        let ew = [pt(-9000.0, 2000.0), pt(9000.0, 2000.0)];
        assert_eq!(d(&[("main", &one), ("main", &ew)]), [700.0, 2000.0]);
        // not a main line, too far away, or it ends before the station: only the nearest
        assert_eq!(d(&[("branch", &ns(300.0)), ("main", &one)]), [700.0]);
        assert_eq!(d(&[("main", &one), ("main", &ns(6000.0))]), [700.0]);
        let ends = [pt(2000.0, 2000.0), pt(2000.0, 9000.0)];
        assert_eq!(d(&[("main", &one), ("main", &ends)]), [700.0]);
        // no main line: the nearest line of any kind; no line: nothing
        assert_eq!(d(&[("branch", &ns(300.0)), ("branch", &one)]), [300.0]);
        assert!(d(&[]).is_empty());
    }

    #[test]
    fn refetch_when_old_or_the_line_moved() {
        let day = 86_400_000;
        let t = Tracks {
            fetched_ms: 10 * day,
            radius_m: 25_000.0,
            lat: 45.0,
            lon: -100.0,
            corridor: vec![[45.0, -100.0], [45.1, -100.0]],
            corridor_m: CORRIDOR_M,
            complete: true,
            lines: vec![],
        };
        let c = t.corridor.clone();
        assert!(!stale(&t, &c, 11 * day));
        assert!(stale(&t, &c, (10 + REFRESH_DAYS) * day), "too old");
        assert!(
            stale(&t, &[[45.0, -100.0], [45.2, -100.0]], 11 * day),
            "line changed"
        );
        assert!(stale(&t, &[], 11 * day), "line gone");
        // a cache from 0.22.1 or older (no corridor) is read, then fetched again once there is a line
        let old: Tracks = serde_json::from_str(
            r#"{"fetched_ms": 0, "radius_m": 25000.0, "lat": 45.0, "lon": -100.0,
                "lines": [{"id": 1, "name": null, "usage": null, "service": null, "coords": [[45.0, -100.0]]}]}"#,
        )
        .unwrap();
        assert!(old.corridor.is_empty() && !stale(&old, &[], 1) && stale(&old, &c, 1));
        // and one without lines at once: the query can have run out of time
        let empty = Tracks {
            lines: vec![],
            ..old
        };
        assert!(stale(&empty, &[], 1));
    }

    /// Overpass answers a query that ran out of time with status 200, a `remark` and no lines or only
    /// a part of them: that is not kept.
    #[test]
    fn an_answer_that_is_not_complete_is_an_error() {
        use std::io::{Read, Write};
        let way = r#"{"type":"way","id":1,"tags":{},"geometry":[{"lat":45.0,"lon":-100.0}]}"#;
        let dir = std::env::temp_dir().join(format!("fredhub-tracks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ask = |body: String| {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", server.local_addr().unwrap());
            let t = std::thread::spawn(move || {
                let (mut s, _) = server.accept().unwrap();
                // all of the request: closing with a part unread resets the connection
                let (mut req, mut buf) = (Vec::new(), [0u8; 4096]);
                loop {
                    let n = s.read(&mut buf).unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&req).to_ascii_lowercase();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        assert!(n > 0, "the request ended early");
                        continue;
                    };
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                    if n == 0 || body.len() >= len {
                        break;
                    }
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
                write!(s, "{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            });
            let cache = dir.join("railways.json");
            let _ = std::fs::remove_file(&cache);
            let src = Source {
                cache: cache.clone(),
                url,
                lat: 45.0,
                lon: -100.0,
                radius_m: 25_000.0,
                corridor: Box::new(Vec::new),
            };
            let r = src.fetch(Vec::new());
            t.join().unwrap();
            (r.map(|t| t.lines.len()).ok(), cache.exists())
        };
        let late = "runtime error: Query timed out in \\\"query\\\" at line 1 after 91 seconds.";
        assert_eq!(
            ask(format!(r#"{{"elements":[],"remark":"{late}"}}"#)),
            (None, false)
        );
        assert_eq!(
            ask(format!(r#"{{"elements":[{way}],"remark":"{late}"}}"#)),
            (None, false)
        );
        assert_eq!(ask(r#"{"error":"no"}"#.into()), (None, false));
        // no railway near, and a complete answer
        assert_eq!(ask(r#"{"elements":[]}"#.into()), (Some(0), true));
        assert_eq!(ask(format!(r#"{{"elements":[{way}]}}"#)), (Some(1), true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
