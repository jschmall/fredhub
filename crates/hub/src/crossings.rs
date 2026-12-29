//! Rail crossings near the station: the Highway-Rail Crossing Inventory of the Federal Railroad
//! Administration (public domain, no key), cached on disk (`crossings.json`).
//!
//! The same two areas as the railway lines ([`crate::tracks`]): a circle around the station and a
//! corridor along the station's line. The server gets boxes with rounded corners, not the
//! position. Only open, public crossings at grade with a position are kept (about 1 of 6 in the
//! inventory has none).
//!
//! The server is slow (12 to 18 s) and often busy (HTTP 503), and it sent an answer that was cut off with
//! status 200. So: one request at a time, a count to compare each answer with, some tries for
//! each request, and the cached copy stays until a whole new one is there.

use crate::tracks::{corridor_from, distance_to, CorridorFn, CORRIDOR_M};
use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH_DAYS: i64 = 30;
/// Minutes before the next attempt after a failed one; the last value repeats.
const RETRY_MIN: [u64; 5] = [2, 5, 15, 60, 240];
/// Tries of one request, and the pause before the second one (the third waits 4 times as long).
const TRIES: u32 = 3;
pub(crate) const PAUSE: Duration = Duration::from_secs(5);
/// Between two looks at the station's line, seconds (as for the railway lines).
const CHECK_S: u64 = 300;
/// Rows of one request at most; a box with more is an error.
pub(crate) const MAX_ROWS: usize = 50_000;
/// A box along the line is at most about this large, degrees.
const BOX_DEG: f64 = 0.25;
const M_PER_DEG: f64 = 111_195.0;
const COLUMNS: &str = "crossingid,street,highwayname,cityname,railroadcode,crossingtypecode,\
crossingpositioncode,crossingclosed,crossingpurposecode,latitude,longitude,latlongsource";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Crossing {
    /// The number on the sign at the crossing ("123456A").
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    /// The street as the inventory has it, in normal letters.
    pub street: Option<String>,
    /// The number or class of the road ("SH 12", "local").
    pub highway: Option<String>,
    pub city: Option<String>,
    pub railroad: Option<String>,
    /// For cars; false for a path or a station crossing for people on foot.
    pub road: bool,
    /// The inventory says that the position is an estimate.
    pub estimated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Crossings {
    pub fetched_ms: i64,
    pub radius_m: f64,
    pub lat: f64,
    pub lon: f64,
    pub corridor: Vec<[f64; 2]>,
    pub crossings: Vec<Crossing>,
}

/// The newest list; None until there is one.
pub type Slot<T = Crossings> = Arc<Mutex<Option<Arc<T>>>>;

/// North, west, south, east.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub n: f64,
    pub w: f64,
    pub s: f64,
    pub e: f64,
}

impl Area {
    /// Around the points with `pad_m` on each side, the corners rounded outward to `step` degrees.
    fn around(points: &[[f64; 2]], pad_m: f64, step: f64) -> Area {
        let fold =
            |k: usize, f: fn(f64, f64) -> f64, i: f64| points.iter().fold(i, |a, p| f(a, p[k]));
        let (n, s) = (fold(0, f64::max, -90.0), fold(0, f64::min, 90.0));
        let (e, w) = (fold(1, f64::max, -180.0), fold(1, f64::min, 180.0));
        let dlat = pad_m / M_PER_DEG;
        let dlon = dlat / n.abs().max(s.abs()).min(80.0).to_radians().cos();
        // (the small number: 40.7 / 0.1 is a little more than 407)
        let up = |x: f64| ((x / step - 1e-6).ceil() * step * 1e4).round() / 1e4;
        let down = |x: f64| ((x / step + 1e-6).floor() * step * 1e4).round() / 1e4;
        Area {
            n: up(n + dlat),
            w: down(w - dlon),
            s: down(s - dlat),
            e: up(e + dlon),
        }
    }

    fn holds(&self, o: &Area) -> bool {
        self.n >= o.n && self.s <= o.s && self.w <= o.w && self.e >= o.e
    }
}

/// The boxes to ask for: around the station, then along the line where it leaves that box.
pub fn areas(lat: f64, lon: f64, radius_m: f64, corridor: &[[f64; 2]]) -> Vec<Area> {
    // 0.1 degrees is about 10 km: the box does not tell where the station is
    let mut out = vec![Area::around(&[[lat, lon]], radius_m, 0.1)];
    let mut from = 0;
    while from + 1 < corridor.len() {
        let mut to = from + 1;
        while to + 1 < corridor.len() {
            let a = Area::around(&corridor[from..=to + 1], 0.0, 1e-4);
            if a.n - a.s > BOX_DEG || a.e - a.w > BOX_DEG {
                break;
            }
            to += 1;
        }
        let a = Area::around(&corridor[from..=to], CORRIDOR_M, 0.01);
        if !out[0].holds(&a) {
            out.push(a);
        }
        from = to;
    }
    out
}

/// "SW 8TH ST" -> "SW 8th St". The inventory has all kinds of capital letters.
fn tidy(s: &str) -> Option<String> {
    const KEEP: [&str; 20] = [
        "N", "S", "E", "W", "NE", "NW", "SE", "SW", "US", "FM", "SH", "SR", "CR", "IH", "NB", "SB",
        "EB", "WB", "II", "III",
    ];
    let word = |w: &str| {
        let up = w.to_uppercase();
        let digit = w.starts_with(|c: char| c.is_ascii_digit());
        if KEEP.contains(&up.as_str()) {
            return up;
        }
        if digit {
            return up.to_lowercase(); // 8th
        }
        if w.contains(|c: char| c.is_ascii_digit()) {
            return up; // FM1187
        }
        let mut start = true;
        up.chars()
            .map(|c| {
                let c = if start { c } else { c.to_ascii_lowercase() };
                start = matches!(c, '-' | '(' | '.' | '/');
                c
            })
            .collect()
    };
    let t: Vec<String> = s.split_whitespace().map(word).collect();
    let t = t.join(" ");
    let none = ["", "-", "None", "N/A", "Unknown", "Unnamed", "No Name"];
    (!none.contains(&t.as_str())).then_some(t)
}

/// A row of the inventory, or None when the crossing is closed, private, a bridge or without a position.
fn crossing(r: &Value) -> Option<Crossing> {
    let t = |k: &str| r[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let open = t("crossingclosed") == Some("No");
    let public = t("crossingtypecode") == Some("3");
    let at_grade = t("crossingpositioncode") == Some("1");
    if !(open && public && at_grade) {
        return None;
    }
    let num = |k: &str| t(k)?.parse::<f64>().ok().filter(|x| x.is_finite());
    let (lat, lon) = (num("latitude")?, num("longitude")?);
    if lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    Some(Crossing {
        id: t("crossingid")?.to_owned(),
        lat,
        lon,
        street: t("street").and_then(tidy),
        highway: t("highwayname").and_then(tidy),
        city: t("cityname").and_then(tidy),
        railroad: t("railroadcode").map(str::to_owned),
        road: t("crossingpurposecode") == Some("1"),
        estimated: t("latlongsource") != Some("Actual"),
    })
}

impl Crossing {
    /// The street for the text "near <street>": None for a crossing for people on foot, and when
    /// the inventory has a note there in place of a street.
    fn named(&self) -> Option<&str> {
        const NOTES: [&str; 9] = [
            "PED",
            "PEDESTRIAN",
            "SIDEWALK",
            "DRIVEWAY",
            "ENTRANCE",
            "PRIVATE",
            "UNKNOWN",
            "UNNAMED",
            "UNDER",
        ];
        let s = self.street.as_deref().filter(|_| self.road)?;
        let mut words = s.split(|c: char| !c.is_alphanumeric());
        let note = words.any(|w| NOTES.contains(&w.to_uppercase().as_str()));
        (!note && s.contains(|c: char| c.is_alphabetic())).then_some(s)
    }
}

impl Crossings {
    /// The nearest crossing with a street name, at most `max_m` from a place.
    pub fn near(&self, lat: f64, lon: f64, max_m: f64) -> Option<(&Crossing, &str)> {
        let far = |c: &Crossing| distance_to(lat, lon, &[[c.lat, c.lon]]).map(|d| d.0);
        self.crossings
            .iter()
            .filter_map(|c| Some((far(c)?, c, c.named()?)))
            .filter(|x| x.0 <= max_m)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| (x.1, x.2))
    }
}

/// Everything the background task needs.
pub struct Source {
    pub cache: PathBuf,
    pub url: String,
    pub lat: f64,
    pub lon: f64,
    pub radius_m: f64,
    pub corridor: CorridorFn,
}

/// An error of a request without its address: the box around the receiver is in it, and the log
/// is a text that people send to others.
pub(crate) fn no_address(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, _) => anyhow::anyhow!("status code {code}"),
        ureq::Error::Transport(t) => anyhow::anyhow!("{}", t.kind()),
    }
}

/// One request, with some tries: the server is often busy. Its error does not tell the area.
pub(crate) fn ask<T: DeserializeOwned>(
    url: &str,
    params: &[(&str, &str)],
    pause: Duration,
) -> Result<T> {
    let mut wait = pause;
    for n in 1.. {
        let mut q = ureq::get(url)
            .set("User-Agent", concat!("fredhub/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(90));
        for (k, v) in params {
            q = q.query(k, v);
        }
        // an answer that is cut off is an error here: it is no JSON
        let r = q
            .call()
            .map_err(no_address)
            .and_then(|r| r.into_json::<T>().map_err(anyhow::Error::from));
        match r {
            Err(_) if n < TRIES => std::thread::sleep(wait),
            r => return r,
        }
        wait *= 4;
    }
    unreachable!()
}

/// Keep `slot` current: fetch when there is no copy, when it is old and when the line moved.
/// `made` gives the time and the line of a copy, `what` names the data in the log.
/// Runs on its own thread for as long as the hub.
pub(crate) fn keep_current<T>(
    slot: Slot<T>,
    corridor: &CorridorFn,
    what: &str,
    made: fn(&T) -> (i64, &[[f64; 2]]),
    count: fn(&T) -> usize,
    fetch: impl Fn(Vec<[f64; 2]>) -> Result<T>,
) {
    let mut failures = 0usize;
    loop {
        let want = corridor_from(&corridor());
        let old = chrono::Utc::now().timestamp_millis() - REFRESH_DAYS * 86_400_000;
        let need = slot.lock().unwrap().as_ref().is_none_or(|c| {
            let (ms, line) = made(c);
            ms < old || line != want
        });
        let mut wait = Duration::from_secs(CHECK_S);
        if need {
            match fetch(want) {
                Ok(c) => {
                    eprintln!(
                        "fredhub: {} {what} from the Federal Railroad Administration",
                        count(&c)
                    );
                    *slot.lock().unwrap() = Some(Arc::new(c));
                    failures = 0;
                }
                Err(e) => {
                    eprintln!("fredhub: {what} not fetched: {e:#}");
                    let m = RETRY_MIN[failures.min(RETRY_MIN.len() - 1)];
                    failures += 1;
                    wait = Duration::from_secs(60 * m);
                }
            }
        }
        std::thread::sleep(wait);
    }
}

/// Is the place in one of the two areas: near the station, or along its line?
pub(crate) fn in_reach(p: [f64; 2], station: [f64; 2], radius_m: f64, line: &[[f64; 2]]) -> bool {
    let far = |l: &[[f64; 2]]| distance_to(p[0], p[1], l).map(|d| d.0);
    far(&[station]).is_some_and(|d| d <= radius_m)
        || (line.len() >= 2 && far(line).is_some_and(|d| d <= CORRIDOR_M))
}

impl Source {
    /// The cached crossings, if they are for this position and radius.
    pub fn load_cache(&self) -> Option<Crossings> {
        let c: Crossings = serde_json::from_slice(&std::fs::read(&self.cache).ok()?).ok()?;
        let same = (c.lat - self.lat).abs() < 1e-6
            && (c.lon - self.lon).abs() < 1e-6
            && (c.radius_m - self.radius_m).abs() < 1.0;
        same.then_some(c)
    }

    /// Every row of a box: as many as the server counts there.
    fn rows(&self, a: &Area, pause: Duration) -> Result<Vec<Value>> {
        let w = format!(
            "within_box(geocoded_lat_long, {}, {}, {}, {})",
            a.n, a.w, a.s, a.e
        );
        let get = |params: &[(&str, &str)]| {
            ask::<Vec<Value>>(&self.url, params, pause).context("crossing inventory")
        };
        let c = get(&[("$select", "count(*) AS n"), ("$where", &w)])?;
        let n: usize = c
            .first()
            .and_then(|r| r["n"].as_str()?.parse().ok())
            .context("the crossing inventory gave no count")?;
        anyhow::ensure!(n <= MAX_ROWS, "{n} crossings in one box are too many");
        let limit = MAX_ROWS.to_string();
        let rows = get(&[("$select", COLUMNS), ("$where", &w), ("$limit", &limit)])?;
        anyhow::ensure!(
            rows.len() == n,
            "the answer is not complete: {} of {n} crossings",
            rows.len()
        );
        Ok(rows)
    }

    fn fetch(&self, corridor: Vec<[f64; 2]>, pause: Duration) -> Result<Crossings> {
        let mut found = std::collections::BTreeMap::new();
        for a in areas(self.lat, self.lon, self.radius_m, &corridor) {
            for c in self.rows(&a, pause)?.iter().filter_map(crossing) {
                let station = [self.lat, self.lon];
                if in_reach([c.lat, c.lon], station, self.radius_m, &corridor) {
                    found.insert(c.id.clone(), c);
                }
            }
        }
        let c = Crossings {
            fetched_ms: chrono::Utc::now().timestamp_millis(),
            radius_m: self.radius_m,
            lat: self.lat,
            lon: self.lon,
            corridor,
            crossings: found.into_values().collect(),
        };
        let tmp = self.cache.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(&c)?)?;
        std::fs::rename(&tmp, &self.cache)?;
        Ok(c)
    }

    /// Keep `slot` current, for as long as the hub runs.
    pub fn run(self, slot: Slot) {
        keep_current(
            slot,
            &self.corridor,
            "rail crossings",
            |c| (c.fetched_ms, &c.corridor),
            |c| c.crossings.len(),
            |line| self.fetch(line, PAUSE),
        );
    }
}

#[cfg(test)]
pub(crate) mod tests;
