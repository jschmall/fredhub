//! Rail data packs: the signal sites and directions of one line, from a file that another person
//! made (docs/technical/data-packs.md). A pack has its own tables and never writes to the values
//! that the user imported. The views `sites_used` and `lines_used` choose the value to use: local,
//! then pack; what the hub learns from the trains comes after both.
//!
//! A pack comes from outside, so all of it is checked before any of it is stored.

use crate::db::Db;
use crate::train_model::{signal_directions_text, SignalDirections};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The highest `format` that this version reads.
const FORMAT: i64 = 1;
/// Largest file.
pub const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_SITES: usize = 2_000;
const MAX_SOURCES: usize = 50;
const MAX_ATTRIBUTION: usize = 20;
const MAX_EQUATIONS: usize = 100;
/// Characters of a name, a license and a source.
const MAX_TEXT: usize = 200;

pub const SCHEMA: &str = "
-- Rail data packs, one for each line. The directions are null when the pack has none that can be used.
CREATE TABLE IF NOT EXISTS packs (
    railroad INTEGER NOT NULL,
    line INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    name TEXT NOT NULL,
    rising TEXT,
    falling TEXT,
    first_signal TEXT,
    equations TEXT,
    status TEXT,
    -- the file as it was imported, with the source of each value
    file TEXT NOT NULL,
    imported_ms INTEGER NOT NULL,
    PRIMARY KEY (railroad, line)
);
-- The values of a pack that can be used, each with its confidence (*_c). A value that the pack
-- calls unknown is only in packs.file.
CREATE TABLE IF NOT EXISTS pack_sites (
    wiu TEXT PRIMARY KEY,
    railroad INTEGER NOT NULL,
    line INTEGER NOT NULL,
    name TEXT,
    name_c TEXT,
    milepost REAL,
    milepost_c TEXT,
    lat REAL,
    lon REAL,
    position_source TEXT,
    position_c TEXT,
    position_error_m REAL,
    layout TEXT,
    layout_c TEXT,
    -- as in itc_waysides: 2=falling;4=rising. An empty text: the pack says that there are no exceptions
    signal_directions TEXT,
    signal_directions_c TEXT
);
CREATE INDEX IF NOT EXISTS pack_sites_line ON pack_sites(railroad, line);
";

/// The values to use. Temporary views, made for each connection: they are not in the file, so an
/// older version of the hub never sees them.
///
/// A position with its source and error is one value: a local one is used whole. So are the signal
/// directions of a site.
const VIEWS: &str = "
CREATE TEMP VIEW sites_used AS
SELECT w.wiu, w.railroad, w.line, w.grp, w.ss, w.first_ms, w.last_ms, w.messages, w.link_type, w.status,
    w.devices, w.layout_c, w.since_ms, w.changes, w.imported_ms, w.layout,
    COALESCE(w.subdivision, k.name) AS subdivision,
    COALESCE(w.name, p.name) AS name,
    COALESCE(w.milepost, p.milepost) AS milepost,
    CASE WHEN w.milepost IS NULL THEN p.milepost_c ELSE w.milepost_c END AS milepost_c,
    CASE WHEN p.lat IS NULL OR (w.lat IS NOT NULL AND w.lon IS NOT NULL) THEN w.lat ELSE p.lat END AS lat,
    CASE WHEN p.lat IS NULL OR (w.lat IS NOT NULL AND w.lon IS NOT NULL) THEN w.lon ELSE p.lon END AS lon,
    CASE WHEN p.lat IS NULL OR (w.lat IS NOT NULL AND w.lon IS NOT NULL) THEN w.position_source
        ELSE p.position_source END AS position_source,
    CASE WHEN p.lat IS NULL OR (w.lat IS NOT NULL AND w.lon IS NOT NULL) THEN w.position_confidence
        ELSE p.position_c END AS position_confidence,
    CASE WHEN p.lat IS NULL OR (w.lat IS NOT NULL AND w.lon IS NOT NULL) THEN w.position_error_m
        ELSE p.position_error_m END AS position_error_m,
    COALESCE(w.layout_override, p.layout) AS layout_override,
    CASE WHEN w.layout_override IS NULL THEN p.layout_c ELSE w.layout_override_c END AS layout_override_c,
    COALESCE(w.signal_directions, NULLIF(p.signal_directions, '')) AS signal_directions,
    json_object(
        'subdivision', CASE WHEN w.subdivision IS NULL AND k.name IS NOT NULL THEN 'inferred' END,
        'name', CASE WHEN w.name IS NULL THEN p.name_c END,
        'milepost', CASE WHEN w.milepost IS NULL THEN p.milepost_c END,
        'position', CASE WHEN w.lat IS NULL OR w.lon IS NULL THEN p.position_c END,
        'layout', CASE WHEN w.layout_override IS NULL THEN p.layout_c END,
        'signal_directions', CASE WHEN w.signal_directions IS NULL AND p.signal_directions != ''
            THEN p.signal_directions_c END) AS from_pack
FROM itc_waysides w
LEFT JOIN pack_sites p ON p.wiu = w.wiu
LEFT JOIN packs k ON k.railroad = w.railroad AND k.line = w.line
UNION ALL
SELECT p.wiu, p.railroad, p.line, CAST(substr(p.wiu, 8, 3) AS INTEGER), CAST(substr(p.wiu, 11, 2) AS INTEGER),
    NULL, NULL, 0, NULL, NULL, NULL, NULL, NULL, 0, NULL, p.layout,
    k.name, p.name, p.milepost, p.milepost_c, p.lat, p.lon, p.position_source, p.position_c,
    p.position_error_m, p.layout, p.layout_c, NULLIF(p.signal_directions, ''),
    json_object('subdivision', 'inferred', 'name', p.name_c, 'milepost', p.milepost_c, 'position', p.position_c,
        'layout', p.layout_c,
        'signal_directions', CASE WHEN p.signal_directions != '' THEN p.signal_directions_c END)
FROM pack_sites p JOIN packs k ON k.railroad = p.railroad AND k.line = p.line
WHERE NOT EXISTS (SELECT 1 FROM itc_waysides w WHERE w.wiu = p.wiu);

CREATE TEMP VIEW lines_used AS
SELECT railroad, line, rising, falling, first_signal, equations, status, 0 AS pack FROM itc_lines
UNION ALL
SELECT railroad, line, rising, falling, first_signal, equations, status, 1 FROM packs p
WHERE rising IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM itc_lines l WHERE l.railroad = p.railroad AND l.line = p.line);
";

/// Make the views for this connection. The tables must be there.
pub fn views(conn: &Connection) -> Result<()> {
    Ok(conn.execute_batch(VIEWS)?)
}

/// The non-empty part of `from_pack` in `sites_used`: value name -> confidence. Null: none.
pub fn from_pack(text: Option<String>) -> Value {
    let mut m: Map<String, Value> = text
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    m.retain(|_, v| !v.is_null());
    if m.is_empty() {
        Value::Null
    } else {
        Value::Object(m)
    }
}

// ---------------------------------------------------------------- the file

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Confidence {
    Confirmed,
    Inferred,
    /// Listed so that others can look: the hub does not use it.
    Unknown,
}

impl Confidence {
    fn text(self) -> &'static str {
        match self {
            Confidence::Confirmed => "confirmed",
            Confidence::Inferred => "inferred",
            Confidence::Unknown => "unknown",
        }
    }
}

/// One value with its evidence.
#[derive(Debug, Deserialize)]
struct Item<T> {
    value: T,
    confidence: Confidence,
    /// A key of `sources`.
    source: String,
    error: Option<f64>,
    error_m: Option<f64>,
}

impl<T> Item<T> {
    fn used(&self) -> bool {
        self.confidence != Confidence::Unknown
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Way {
    Rising,
    Falling,
}

impl Way {
    fn text(self) -> &'static str {
        match self {
            Way::Rising => "rising",
            Way::Falling => "falling",
        }
    }
}

#[derive(Debug, Deserialize)]
struct Equation {
    back: f64,
    ahead: f64,
}

#[derive(Debug, Deserialize)]
struct Devices {
    switches: usize,
    signals: usize,
}

#[derive(Debug, Deserialize)]
struct SignalWay {
    n: usize,
    facing: Way,
}

#[derive(Debug, Deserialize)]
struct PackSite {
    wiu: String,
    name: Option<Item<String>>,
    milepost: Option<Item<f64>>,
    position: Option<Item<[f64; 2]>>,
    layout: Option<Item<Devices>>,
    signal_directions: Option<Item<Vec<SignalWay>>>,
}

/// A pack of one line. Fields that this version does not know are ignored.
#[derive(Debug, Deserialize)]
struct Pack {
    revision: u32,
    license: String,
    #[serde(default)]
    attribution: Vec<String>,
    railroad: i64,
    line: i64,
    name: String,
    /// South, west, north, east.
    area: [f64; 4],
    #[serde(deserialize_with = "no_duplicates")]
    sources: BTreeMap<String, String>,
    rising: Option<Item<String>>,
    falling: Option<Item<String>>,
    first_signal: Option<Item<Way>>,
    equations: Option<Item<Vec<Equation>>>,
    /// The groups of this line are not in the order of the track: the mileposts can have any order.
    #[serde(default)]
    any_order: bool,
    sites: Vec<PackSite>,
}

/// The possible continuous mileposts, as [`crate::train_model::Line::cont`]. Two when the number is
/// there twice (back above ahead).
fn continuous(mp: f64, equations: &[Equation]) -> Vec<f64> {
    let mut out = vec![mp];
    for q in equations.iter().filter(|q| mp >= q.ahead) {
        let moved: Vec<f64> = out.iter().map(|x| x - (q.ahead - q.back)).collect();
        if mp > q.back {
            out.clear();
        }
        out.extend(moved);
    }
    out
}

/// The first two sites whose mileposts are not in order, for the direction of most pairs. The
/// same rule as `out_of_order` in scripts/data-pack.py. `rows` is in the order of the groups.
fn out_of_order<'a>(
    rows: &[(&'a str, f64)],
    equations: &[Equation],
) -> Option<[(&'a str, f64); 2]> {
    let first = |sign: f64| {
        let mut last = f64::NEG_INFINITY;
        for (i, (_, mp)) in rows.iter().enumerate() {
            let next = continuous(*mp, equations)
                .into_iter()
                .map(|c| sign * c)
                .filter(|x| *x >= last - 1e-9)
                .min_by(f64::total_cmp);
            match next {
                Some(x) => last = x,
                None => return Some([rows[i - 1], rows[i]]),
            }
        }
        None
    };
    let (up, down) = (first(1.0)?, first(-1.0)?);
    let rises = rows.windows(2).filter(|w| w[1].1 > w[0].1).count();
    let falls = rows.windows(2).filter(|w| w[1].1 < w[0].1).count();
    Some(if rises >= falls { up } else { down })
}

/// A map in which a key that is there twice is an error (serde keeps the last one).
fn no_duplicates<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object with texts")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut a: A,
        ) -> Result<Self::Value, A::Error> {
            let mut m = BTreeMap::new();
            while let Some((k, v)) = a.next_entry::<String, String>()? {
                if m.insert(k, v).is_some() {
                    return Err(serde::de::Error::custom("the same source is there twice"));
                }
            }
            Ok(m)
        }
    }
    d.deserialize_map(V)
}

/// Text for the pages. They escape it; a pack has no reason for markup, invisible characters or
/// characters that change the direction of the text, so these are refused too.
fn check_text(what: &str, s: &str) -> Result<()> {
    ensure!(!s.trim().is_empty(), "{what}: empty text");
    ensure!(
        s.chars().count() <= MAX_TEXT,
        "{what}: longer than {MAX_TEXT} characters"
    );
    let bad = |c: char| {
        c.is_control()
            || matches!(c, '<' | '>' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    ensure!(!s.contains(bad), "{what}: a character that is not allowed");
    Ok(())
}

fn check_milepost(what: &str, x: f64) -> Result<()> {
    ensure!(
        (0.0..10_000.0).contains(&x),
        "{what}: a milepost is from 0 to 9999"
    );
    Ok(())
}

impl Pack {
    fn parse(text: &str) -> Result<Pack> {
        ensure!(
            text.len() <= MAX_BODY,
            "the file is larger than {} MB",
            MAX_BODY >> 20
        );
        let text = text.trim_start_matches('\u{feff}');
        // the format first: a newer file can look different
        let head: Value = serde_json::from_str(text).context("this is not a JSON file")?;
        let Some(format) = head["format"].as_i64() else {
            bail!("this is not a data pack: it has no format number");
        };
        ensure!(
            format <= FORMAT,
            "this pack has format {format}, and this fredhub reads format {FORMAT}: update fredhub"
        );
        ensure!(
            format == FORMAT,
            "format {format}: this fredhub reads format {FORMAT}"
        );
        match head["kind"].as_str() {
            Some("line") => (),
            Some("codes") => bail!("this pack has signal codes: this fredhub cannot use them yet"),
            _ => bail!("kind: a pack of a line has the kind \"line\""),
        }
        let p: Pack = serde_json::from_str(text).context("the pack is not correct")?;
        p.check()?;
        Ok(p)
    }

    fn check(&self) -> Result<()> {
        ensure!(self.revision > 0, "revision: from 1");
        ensure!(
            (0..=999).contains(&self.railroad) && (0..=999).contains(&self.line),
            "railroad and line: from 0 to 999"
        );
        check_text("name", &self.name)?;
        check_text("license", &self.license)?;
        ensure!(
            self.attribution.len() <= MAX_ATTRIBUTION,
            "attribution: more than {MAX_ATTRIBUTION}"
        );
        for a in &self.attribution {
            check_text("attribution", a)?;
        }
        ensure!(
            self.sources.len() <= MAX_SOURCES,
            "sources: more than {MAX_SOURCES}"
        );
        for (k, s) in &self.sources {
            check_text("sources", k)?;
            check_text("sources", s)?;
        }
        let [south, west, north, east] = self.area;
        ensure!(
            -90.0 <= south
                && south < north
                && north <= 90.0
                && -180.0 <= west
                && west < east
                && east <= 180.0,
            "area: [south, west, north, east] in degrees"
        );

        self.item("rising", &self.rising)?;
        self.item("falling", &self.falling)?;
        self.item("first_signal", &self.first_signal)?;
        self.item("equations", &self.equations)?;
        let (r, f) = (self.rising.as_ref(), self.falling.as_ref());
        for (what, d) in [("rising", r), ("falling", f)] {
            // "north" becomes "Northbound" on the pages
            ensure!(
                d.map_or(true, |d| (1..=20).contains(&d.value.len())
                    && d.value.bytes().all(|b| b.is_ascii_lowercase())),
                "{what}: one word in small letters, such as north"
            );
        }
        let n = [r.is_some(), f.is_some(), self.first_signal.is_some()];
        ensure!(
            n.iter().all(|x| *x) || (!n.contains(&true) && self.equations.is_none()),
            "rising, falling and first_signal: all three are necessary, or none (then also no equations)"
        );
        if let (Some(r), Some(f)) = (r, f) {
            ensure!(r.value != f.value, "rising and falling are the same");
        }
        if let Some(e) = &self.equations {
            ensure!(
                e.value.len() <= MAX_EQUATIONS,
                "equations: more than {MAX_EQUATIONS}"
            );
            for q in &e.value {
                check_milepost("equations", q.back)?;
                check_milepost("equations", q.ahead)?;
            }
        }

        ensure!(!self.sites.is_empty(), "sites: the pack has no signal site");
        ensure!(
            self.sites.len() <= MAX_SITES,
            "sites: more than {MAX_SITES}"
        );
        let start = format!("7{:03}{:03}", self.railroad, self.line);
        let mut seen = HashSet::new();
        for (i, s) in self.sites.iter().enumerate() {
            let w = &s.wiu;
            ensure!(
                w.len() == 12 && w.bytes().all(|b| b.is_ascii_digit()),
                "site {}: wiu is a text with 12 digits",
                i + 1
            );
            ensure!(
                w.starts_with(&start),
                "site {w}: it is not on railroad {}, line {}",
                self.railroad,
                self.line
            );
            ensure!(seen.insert(w), "site {w}: it is there twice");
            self.site(s).with_context(|| format!("site {w}"))?;
        }
        if !self.any_order {
            self.order()?;
        }
        Ok(())
    }

    /// The group and device number in the wiu give the order along the track.
    fn order(&self) -> Result<()> {
        let mut rows: Vec<(&str, f64)> = self
            .sites
            .iter()
            .filter_map(|s| {
                Some((
                    s.wiu.as_str(),
                    s.milepost.as_ref().filter(|m| m.used())?.value,
                ))
            })
            .collect();
        rows.sort_by_key(|r| &r.0[7..]);
        let equations = self.equations.as_ref().map_or(&[][..], |e| &e.value);
        if let Some([(w1, m1), (w2, m2)]) = out_of_order(&rows, equations) {
            bail!("the mileposts are not in the order of the group numbers: site {w1} has {m1}, and the next site {w2} has {m2}");
        }
        Ok(())
    }

    fn site(&self, s: &PackSite) -> Result<()> {
        self.item("name", &s.name)?;
        self.item("milepost", &s.milepost)?;
        self.item("position", &s.position)?;
        self.item("layout", &s.layout)?;
        self.item("signal_directions", &s.signal_directions)?;
        if let Some(n) = &s.name {
            check_text("name", &n.value)?;
        }
        if let Some(m) = &s.milepost {
            check_milepost("milepost", m.value)?;
        }
        if let Some(p) = &s.position {
            let ([lat, lon], [south, west, north, east]) = (p.value, self.area);
            ensure!(
                (south..=north).contains(&lat) && (west..=east).contains(&lon),
                "position: it is not in the area of the pack"
            );
        }
        if let Some(l) = &s.layout {
            ensure!(
                l.value.switches <= 8 && (1..=12).contains(&l.value.signals),
                "layout: at most 8 switches, and 1 to 12 signals"
            );
        }
        if let Some(d) = &s.signal_directions {
            let most = s.layout.as_ref().map_or(12, |l| l.value.signals);
            let mut seen = BTreeSet::new();
            for x in &d.value {
                ensure!(
                    (1..=most).contains(&x.n),
                    "signal_directions: signal numbers are 1 to {most}"
                );
                ensure!(
                    seen.insert(x.n),
                    "signal_directions: signal {} is there twice",
                    x.n
                );
            }
        }
        Ok(())
    }

    /// The parts of a value that are the same for all of them.
    fn item<T>(&self, what: &str, v: &Option<Item<T>>) -> Result<()> {
        let Some(v) = v else { return Ok(()) };
        ensure!(
            self.sources.contains_key(&v.source),
            "{what}: the source {:?} is not in the list of sources",
            v.source.chars().take(40).collect::<String>()
        );
        for e in [v.error, v.error_m].into_iter().flatten() {
            ensure!(
                (0.0..=1e6).contains(&e),
                "{what}: an error is not below 0 and not above 1000000"
            );
        }
        Ok(())
    }

    /// The directions, when all three can be used: confirmed only when all of them are.
    fn status(&self) -> Option<&'static str> {
        let c = [
            self.rising.as_ref()?.confidence,
            self.falling.as_ref()?.confidence,
            self.first_signal.as_ref()?.confidence,
        ];
        if c.contains(&Confidence::Unknown) {
            None
        } else if c.contains(&Confidence::Inferred) {
            Some("inferred")
        } else {
            Some("confirmed")
        }
    }

    /// How many values the hub can use, and how many are `unknown`.
    fn counts(&self) -> (usize, usize) {
        fn c<T>(i: &Option<Item<T>>) -> Option<bool> {
            i.as_ref().map(Item::used)
        }
        let line = [
            c(&self.rising),
            c(&self.falling),
            c(&self.first_signal),
            c(&self.equations),
        ];
        let sites = self.sites.iter().flat_map(|s| {
            [
                c(&s.name),
                c(&s.milepost),
                c(&s.position),
                c(&s.layout),
                c(&s.signal_directions),
            ]
        });
        let all: Vec<bool> = line.into_iter().chain(sites).flatten().collect();
        let used = all.iter().filter(|x| **x).count();
        (used, all.len() - used)
    }

    fn store(&self, tx: &Connection, file: &str, now_ms: i64) -> Result<()> {
        let status = self.status();
        let word = |d: &Option<Item<String>>| {
            d.as_ref()
                .filter(|_| status.is_some())
                .map(|d| d.value.clone())
        };
        let equations: Vec<String> = self
            .equations
            .iter()
            .filter(|e| e.used())
            .flat_map(|e| &e.value)
            .map(|e| format!("{}={}", e.back, e.ahead))
            .collect();
        tx.execute(
            "INSERT INTO packs (railroad, line, revision, name, rising, falling, first_signal, equations, status,
               file, imported_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                self.railroad,
                self.line,
                self.revision,
                self.name.trim(),
                word(&self.rising),
                word(&self.falling),
                self.first_signal
                    .as_ref()
                    .filter(|_| status.is_some())
                    .map(|f| f.value.text()),
                equations.join(";"),
                status,
                file,
                now_ms
            ],
        )?;
        let mut st = tx.prepare(
            "INSERT INTO pack_sites (wiu, railroad, line, name, name_c, milepost, milepost_c, lat, lon,
               position_source, position_c, position_error_m, layout, layout_c, signal_directions,
               signal_directions_c)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        )?;
        for s in &self.sites {
            let name = s.name.as_ref().filter(|v| v.used());
            let mp = s.milepost.as_ref().filter(|v| v.used());
            let pos = s.position.as_ref().filter(|v| v.used());
            let layout = s.layout.as_ref().filter(|v| v.used());
            let ways = s.signal_directions.as_ref().filter(|v| v.used());
            st.execute(params![
                s.wiu,
                self.railroad,
                self.line,
                name.map(|v| v.value.trim()),
                name.map(|v| v.confidence.text()),
                mp.map(|v| v.value),
                mp.map(|v| v.confidence.text()),
                pos.map(|v| v.value[0]),
                pos.map(|v| v.value[1]),
                pos.and_then(|v| self.sources.get(&v.source)),
                pos.map(|v| v.confidence.text()),
                pos.and_then(|v| v.error_m),
                layout.map(|v| format!("{},{}", v.value.switches, v.value.signals)),
                layout.map(|v| v.confidence.text()),
                ways.map(|v| {
                    let d: SignalDirections = v
                        .value
                        .iter()
                        .map(|x| (x.n - 1, x.facing == Way::Rising))
                        .collect();
                    signal_directions_text(&d)
                }),
                ways.map(|v| v.confidence.text()),
            ])?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the hub's values

/// The values that the hub uses for one line, as text: (site or "", value name) -> value.
type Used = BTreeMap<(String, &'static str), String>;

fn used(conn: &Connection, railroad: i64, line: i64) -> Result<Used> {
    let mut out = Used::new();
    let mut read = |sql: &str, names: &[&'static str]| -> Result<()> {
        let mut st = conn.prepare(sql)?;
        let mut rows = st.query([railroad, line])?;
        while let Some(r) = rows.next()? {
            let site: String = r.get(0)?;
            for (i, n) in names.iter().enumerate() {
                if let Some(v) = r.get::<_, Option<String>>(i + 1)? {
                    out.insert((site.clone(), n), v);
                }
            }
        }
        Ok(())
    };
    read(
        "SELECT '', rising || ' ' || falling || ' ' || first_signal, NULLIF(equations, ''), status
         FROM lines_used WHERE railroad = ?1 AND line = ?2",
        &["directions", "equations", "status"],
    )?;
    read(
        "SELECT wiu, name, CAST(milepost AS TEXT), lat || ', ' || lon, CAST(position_error_m AS TEXT),
           layout_override, signal_directions, milepost_c, position_source, position_confidence, layout_override_c
         FROM sites_used WHERE railroad = ?1 AND line = ?2",
        &[
            "name",
            "milepost",
            "position",
            "position_error_m",
            "layout",
            "signal_directions",
            "milepost_c",
            "position_source",
            "position_c",
            "layout_c",
        ],
    )?;
    Ok(out)
}

/// The parts of [`Used`] that the trains depend on.
const FOR_TRAINS: [&str; 8] = [
    "directions",
    "equations",
    "name",
    "milepost",
    "position",
    "position_error_m",
    "layout",
    "signal_directions",
];

/// What a new pack, or none, changes in the values that the hub uses.
struct Change {
    new: usize,
    changed: usize,
    removed: usize,
    layouts: Vec<String>,
}

impl Change {
    fn of(before: &Used, after: &Used) -> Change {
        let seen = |k: &&(String, &'static str)| FOR_TRAINS.contains(&k.1);
        let keys: BTreeSet<_> = before.keys().chain(after.keys()).filter(seen).collect();
        let mut c = Change {
            new: 0,
            changed: 0,
            removed: 0,
            layouts: Vec::new(),
        };
        for k in keys {
            match (before.get(k), after.get(k)) {
                (None, Some(_)) => c.new += 1,
                (Some(_), None) => c.removed += 1,
                (a, b) if a != b => c.changed += 1,
                _ => continue,
            }
            if k.1 == "layout" {
                c.layouts.push(k.0.clone());
            }
        }
        // the confidence of the number of signals is shown with each signal
        for k in before.keys().chain(after.keys()) {
            if k.1 == "layout_c" && before.get(k) != after.get(k) && !c.layouts.contains(&k.0) {
                c.layouts.push(k.0.clone());
            }
        }
        c
    }

    fn any(&self) -> bool {
        self.new + self.changed + self.removed > 0
    }

    fn json(&self) -> Value {
        json!({"new": self.new, "changed": self.changed, "removed": self.removed})
    }

    /// Bring the stored signal history and the trains to the new values.
    fn apply(&self, tx: &Connection) -> Result<()> {
        for w in &self.layouts {
            crate::itc::redecode_wayside(tx, w)?;
        }
        if self.any() {
            crate::train_model::line_data_changed(tx)?;
        }
        Ok(())
    }
}

/// The local values that are not the same as those of the pack; the hub uses the local ones.
fn differences(conn: &Connection, railroad: i64, line: i64) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut st = conn.prepare(
        "SELECT p.wiu, COALESCE(w.name, p.name), w.name, p.name, w.milepost, p.milepost, w.lat, w.lon, p.lat, p.lon,
           w.layout_override, p.layout, w.signal_directions, p.signal_directions
         FROM pack_sites p JOIN itc_waysides w ON w.wiu = p.wiu WHERE p.railroad = ?1 AND p.line = ?2 ORDER BY p.wiu",
    )?;
    let mut rows = st.query([railroad, line])?;
    while let Some(r) = rows.next()? {
        let (wiu, label): (String, Option<String>) = (r.get(0)?, r.get(1)?);
        let mut add = |what: &str, local: Value, pack: Value| {
            out.push(
                json!({"wiu": wiu, "name": label, "value": what, "local": local, "pack": pack}),
            );
        };
        let t = |i| r.get::<_, Option<String>>(i);
        let f = |i| r.get::<_, Option<f64>>(i);
        if let (Some(a), Some(b)) = (t(2)?, t(3)?) {
            if a != b {
                add("name", a.into(), b.into());
            }
        }
        if let (Some(a), Some(b)) = (f(4)?, f(5)?) {
            if (a - b).abs() > 1e-6 {
                add("milepost", a.into(), b.into());
            }
        }
        if let (Some(a), Some(b), Some(c), Some(d)) = (f(6)?, f(7)?, f(8)?, f(9)?) {
            if (a - c).abs() > 1e-6 || (b - d).abs() > 1e-6 {
                add("position", json!([a, b]), json!([c, d]));
            }
        }
        if let (Some(a), Some(b)) = (t(10)?, t(11)?) {
            if a != b {
                add("layout", a.into(), b.into());
            }
        }
        if let (Some(a), Some(b)) = (t(12)?, t(13)?) {
            if a != b {
                add("signal_directions", a.into(), b.into());
            }
        }
    }
    let line: Option<[[String; 4]; 2]> = conn
        .query_row(
            "SELECT l.rising, l.falling, l.first_signal, COALESCE(l.equations, ''), p.rising, p.falling, p.first_signal,
               p.equations FROM packs p JOIN itc_lines l ON l.railroad = p.railroad AND l.line = p.line
             WHERE p.railroad = ?1 AND p.line = ?2 AND p.rising IS NOT NULL",
            [railroad, line],
            |r| {
                Ok([
                    [r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?],
                    [r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?],
                ])
            },
        )
        .optional()?;
    if let Some([l, p]) = line {
        for (i, what) in ["rising", "falling", "first_signal", "equations"]
            .iter()
            .enumerate()
        {
            if l[i] != p[i] {
                out.push(
                    json!({"wiu": null, "name": null, "value": what, "local": l[i], "pack": p[i]}),
                );
            }
        }
    }
    Ok(out)
}

fn delete(tx: &Connection, railroad: i64, line: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM pack_sites WHERE railroad = ?1 AND line = ?2",
        [railroad, line],
    )?;
    tx.execute(
        "DELETE FROM packs WHERE railroad = ?1 AND line = ?2",
        [railroad, line],
    )?;
    Ok(())
}

impl Db {
    /// Import a pack, in place of an installed pack of the same line. A file that is not correct
    /// changes nothing. `check`: only tell what an import would change.
    pub fn import_pack(&mut self, file: &str, now_ms: i64, check: bool) -> Result<Value> {
        let p = Pack::parse(file)?;
        let (rr, l) = (p.railroad, p.line);
        let tx = self.conn.transaction()?;
        let old: Option<u32> = tx
            .query_row(
                "SELECT revision FROM packs WHERE railroad = ?1 AND line = ?2",
                [rr, l],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(old) = old.filter(|o| *o > p.revision) {
            bail!(
                "revision {old} of this pack is installed, and the file has the older revision {}. \
                 Remove the installed pack first",
                p.revision
            );
        }
        let before = used(&tx, rr, l)?;
        delete(&tx, rr, l)?;
        p.store(&tx, file, now_ms)?;
        let change = Change::of(&before, &used(&tx, rr, l)?);
        let (values, unknown) = p.counts();
        let out = json!({
            "railroad": rr, "line": l, "name": p.name.trim(), "revision": p.revision, "replaces": old,
            "license": p.license, "sites": p.sites.len(), "values": values, "not_used": unknown,
            "changes": change.json(), "differences": differences(&tx, rr, l)?, "installed": !check,
        });
        if !check {
            change.apply(&tx)?;
            tx.commit()?;
        }
        Ok(out)
    }

    /// Remove the pack of a line; the local values stay. None: there is no such pack.
    pub fn remove_pack(&mut self, railroad: i64, line: i64) -> Result<Option<Value>> {
        let tx = self.conn.transaction()?;
        let there = tx
            .prepare("SELECT 1 FROM packs WHERE railroad = ?1 AND line = ?2")?
            .exists([railroad, line])?;
        if !there {
            return Ok(None);
        }
        let before = used(&tx, railroad, line)?;
        delete(&tx, railroad, line)?;
        let change = Change::of(&before, &used(&tx, railroad, line)?);
        change.apply(&tx)?;
        tx.commit()?;
        Ok(Some(
            json!({"railroad": railroad, "line": line, "changes": change.json()}),
        ))
    }

    /// The installed packs, each with the local values that differ from it.
    pub fn packs(&self) -> Result<Vec<Value>> {
        let mut st = self.conn.prepare(
            "SELECT railroad, line, revision, name, status, file, imported_ms,
               (SELECT COUNT(*) FROM pack_sites s WHERE s.railroad = p.railroad AND s.line = p.line)
             FROM packs p ORDER BY railroad, line",
        )?;
        let mut out = Vec::new();
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (rr, l): (i64, i64) = (r.get(0)?, r.get(1)?);
            let file: Value =
                serde_json::from_str(r.get::<_, String>(5)?.trim_start_matches('\u{feff}'))
                    .unwrap_or_default();
            out.push(json!({
                "railroad": rr, "line": l, "revision": r.get::<_, i64>(2)?, "name": r.get::<_, String>(3)?,
                "directions": r.get::<_, Option<String>>(4)?, "imported_ms": r.get::<_, i64>(6)?,
                "sites": r.get::<_, i64>(7)?, "license": file["license"], "attribution": file["attribution"],
                "sources": file["sources"], "differences": differences(&self.conn, rr, l)?,
            }));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
