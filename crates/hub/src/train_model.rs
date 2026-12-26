//! Train model: one record per train passage at the station, joining what the decoders hear.
//!
//! Parts, each from its own decoder:
//! - **EOT presence** (EOT, with the HOT commands to the same unit): `trains::group`, with the
//!   closest approach from the Doppler fit or, failing that, the strongest burst.
//! - **Wayside track** (ITC): the waysides whose signals drop from a proceed aspect to an
//!   occupied code (stop, restricting; `class` in the railroad's code table) as a head passes,
//!   chained in group order. The signal that drops faces the direction of travel; which
//!   signal faces which way, and what rising group numbers mean (north, ...), is per line data
//!   (`itc_lines`, imported like the waysides), never in code.
//! - **Locomotive visits** (ITC): a base handover close to the time the head passes the
//!   station, in the direction of the track (from the base positions in their beacons).
//! - **DPU trains** (DPU): heard over about the same time as the EOT presence or the passage.
//!
//! A part joins a record only when it fits one candidate clearly; otherwise it stays a record
//! of its own, and ambiguous candidates are listed in `notes`. Every value says where it comes
//! from (`source`) and how sure it is (`confidence`): confirmed, probable, possible, or
//! estimated (a computed value with an error).
//!
//! The records are stored (`train_records`). At start-up the model is built from the stored
//! data, a day at a time; then the last day is built again every minute. A record keeps its id
//! while any of its parts is the same (part keys), so links stay valid.

use crate::db::Db;
use crate::learn_line::Route;
use crate::{dpu, trains};
use anyhow::{bail, Context, Result};
use fredhub_core::itc::codes::{self, Class};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// Bump to rebuild the records from the stored data at start-up (those whose data is still stored).
pub const MODEL_VERSION: i64 = 4;

pub const SCHEMA: &str = "
-- Per railroad line: what rising group numbers mean, which way signal 1 faces, milepost
-- equations. Site data from an import (`--import-lines`).
CREATE TABLE IF NOT EXISTS itc_lines (
    railroad INTEGER NOT NULL,
    line INTEGER NOT NULL,
    rising TEXT NOT NULL,
    falling TEXT NOT NULL,
    first_signal TEXT NOT NULL,
    equations TEXT,
    status TEXT NOT NULL,
    evidence TEXT,
    imported_ms INTEGER,
    PRIMARY KEY (railroad, line)
);
-- One joined train per row (the record as JSON); keys = its parts, space-separated.
CREATE TABLE IF NOT EXISTS train_records (
    id INTEGER PRIMARY KEY,
    anchor_ms INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    keys TEXT NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS train_records_end ON train_records(end_ms);
CREATE INDEX IF NOT EXISTS train_records_anchor ON train_records(anchor_ms);
CREATE TABLE IF NOT EXISTS train_model (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
-- Record ids that went away (the record's parts changed, e.g. a track's first passage), with
-- their last parts and times, so an old link finds the record that holds the train now.
-- Ids are never handed out again while they are listed here.
CREATE TABLE IF NOT EXISTS train_records_retired (
    id INTEGER PRIMARY KEY,
    anchor_ms INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    keys TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS train_records_retired_anchor ON train_records_retired(anchor_ms);
";

const MIN: i64 = 60_000;
const MS_PER_MPH_MILE: f64 = 3_600_000.0;
const M_PER_MILE: f64 = 1_609.344;

/// Drops of one wayside, one direction, closer together than this are one passage.
const SAME_PASSAGE_MS: i64 = 90_000;
/// Consecutive passages of one track: time between them.
const LEG_MIN_MS: i64 = 10_000;
const LEG_MAX_MS: i64 = 30 * MIN;
/// ... group steps between them (waysides without a drop in between are allowed).
const LEG_MAX_GROUPS: i64 = 6;
/// ... and the speed when both have mileposts. A faster leg is mostly signals that drop for a route,
/// or two trains: it counts only when the leg before or after it is fast too (see [`tracks`]).
const LEG_MAX_MPH: f64 = 90.0;
/// No leg is faster than this: a passenger train at 125 mph, and room for milepost errors (0.2 miles
/// at each end of a 2 mile leg make it look 15% faster or slower, often more).
const LEG_FAST_MPH: f64 = 180.0;
/// The leg beside a fast one has at least this part of its speed.
const LEG_FAST_RATIO: f64 = 2.0 / 3.0;
/// Shortest span for the wayside speed at the station (intermediate mileposts are rough).
const SPEED_SPAN_MI: f64 = 3.0;
/// A station beyond the end of a track by up to this is reached by extrapolation.
const EXTRAPOLATE_MI: f64 = 3.0;
/// The station is also on the lines after the nearest one when it lies beside them, at most this
/// far away (3 miles). The nearest line counts at any distance, also past its end.
pub const NEAR_LINE_M: f64 = 3.0 * M_PER_MILE;
/// Milepost error when a wayside has no position error (miles).
const MP_ERR_DEFAULT_MI: f64 = 0.2;
/// Time error of a wayside passage (status messages every ~4 s while a train is near).
const PASSAGE_ERR_S: f64 = 4.0;
/// Time error of the head at a learned place of the receiver, from the place alone.
const PLACE_ERR_S: f64 = 20.0;
/// EOT closest approach relative to the head at the station.
const EOT_BEFORE_MS: i64 = MIN;
const EOT_AFTER_MS: i64 = 15 * MIN;
/// Base handover relative to the head at the station.
/// Early EOT join: an EOT presence that starts while a wayside track approaches the station
/// joins it when the track's head is at most this far out when the EOT is first heard (the rear
/// is further out still; the 12-10 train's EOT was first heard with its head 15 mi out).
const EARLY_EOT_MI: f64 = 20.0;
/// ... on a learned route, which has no miles: this many usual minutes of travel.
const EARLY_EOT_MIN: f64 = 30.0;
/// ... and starts at most this long before the track's first wayside or after its head passed.
const EARLY_EOT_SLACK_MS: i64 = 5 * MIN;
const HANDOVER_BEFORE_MS: i64 = 5 * MIN;
const HANDOVER_AFTER_MS: i64 = 15 * MIN;
/// Two candidates whose scores are closer than this are ambiguous (ms).
const AMBIGUOUS_MS: f64 = 60_000.0;
/// Visits with fewer sightings are not locomotives (false radio IDs).
const MIN_SIGHTINGS: i64 = 3;
/// A visit with this many handovers between the same two bases ... (local or yard unit)
const SHUTTLE_HANDOVERS: usize = 4;
/// Fewest passages of a track (two drops can be a route being set, not a train).
const MIN_PASSAGES: usize = 3;
/// ... spread over this long (a train dwelling at a boundary flaps for minutes, not hours).
const SHUTTLE_SPAN_MS: i64 = 90 * MIN;
/// Doppler and wayside speed further apart than this (and than 3 sigma) disagree.
const SPEED_FLAG_MPH: f64 = 10.0;
/// A visit that shuttles (see [`shuttles`]) for at least this long is a unit working near the
/// station (a local or yard unit): when its handovers fit more than one train, it is a candidate
/// for none (it would fit every train that passes while it is near).
const LOCAL_UNIT_MS: i64 = 3 * 60 * MIN;
/// A visit of a radio joined to a train, without a handover of its own, no further than this
/// from that train (its waysides and the radio's joined visit), is a fragment of the same
/// presence (the sightings split by a quiet spell): it joins the train, not a record of its
/// own. The same window as the Equipment page's `fragment` link.
const FRAGMENT_GAP_MS: i64 = crate::equipment::FRAGMENT_GAP_MS;

// ---------------------------------------------------------------- inputs

/// A railroad line's data (from `itc_lines`, or a data pack: the view `lines_used`).
#[derive(Debug, Clone, Default)]
pub struct Line {
    pub railroad: i64,
    pub line: i64,
    /// Name of the direction of rising group numbers (e.g. north) and of falling ones.
    pub rising: String,
    pub falling: String,
    /// Signal 1 of a wayside faces trains moving to rising group numbers (else falling);
    /// the others face the other way.
    pub first_signal_rising: bool,
    /// Signals that do not follow that rule (`signal_directions` of the signal sites), by
    /// wayside, from an import or a data pack: true = for trains to rising group numbers. See [`Line::signal_rising`].
    pub exceptions: HashMap<String, SignalDirections>,
    /// Milepost equations (back, ahead): the mileposts jump from `back` to `ahead`.
    pub equations: Vec<(f64, f64)>,
    pub status: String,
    /// No import: a part of a line as its trains show it (`learn_line`). It has no names, no
    /// `first_signal` and no mileposts; rising = towards the last site of the part.
    pub learned: Option<Arc<Route>>,
}

/// Signals of one wayside (from 0) with a direction of their own: true = rising.
pub type SignalDirections = BTreeMap<usize, bool>;

/// `rising` or `falling`, as in the line data.
pub fn way(rising: bool) -> &'static str {
    if rising {
        "rising"
    } else {
        "falling"
    }
}

impl Line {
    /// Which way signal `i` (from 0) of a wayside faces: true = for trains to rising group
    /// numbers. Its own direction when the import or a data pack gives one; else signal 1 the line's
    /// `first_signal` direction and the others the other way.
    pub fn signal_rising(&self, wiu: &str, i: usize) -> bool {
        self.exceptions
            .get(wiu)
            .and_then(|x| x.get(&i))
            .copied()
            .unwrap_or((i == 0) == self.first_signal_rising)
    }

    /// A continuous milepost: distances along the line are differences of these.
    pub fn cont(&self, mp: f64) -> f64 {
        self.equations
            .iter()
            .filter(|(_, ahead)| mp >= *ahead)
            .map(|(back, ahead)| ahead - back)
            .fold(mp, |x, d| x - d)
    }

    /// The milepost as signed on the line, from a continuous one (inverse of [`Line::cont`]).
    pub fn uncont(&self, c: f64) -> f64 {
        // the last equation whose ahead side lies at or before c: the mileposts run on from it
        self.equations
            .iter()
            .map(|&(_, ahead)| (self.cont(ahead), ahead))
            .filter(|&(ca, _)| ca <= c)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(c, |(ca, ahead)| ahead + (c - ca))
    }

    pub fn dir_name(&self, rising: bool) -> &str {
        if rising {
            &self.rising
        } else {
            &self.falling
        }
    }
}

#[derive(Debug, Clone)]
pub struct Wayside {
    pub wiu: String,
    pub railroad: i64,
    pub line: i64,
    pub group: i64,
    pub name: Option<String>,
    pub milepost: Option<f64>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub error_m: Option<f64>,
    /// Switches in the layout the hub reads it with (None: not known). A wayside with a switch
    /// is a control point: its signals rest at stop and clear for the next route.
    pub switches: Option<usize>,
}

/// A wayside state change: the signal codes in device order.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub wiu: String,
    /// The first packet heard with the new state.
    pub ts_ms: i64,
    pub signals: Vec<u8>,
    /// The wayside's last packet before it (any state), and the transmissions heard with the new
    /// state within [`BURST_MS`] of `ts_ms` (count, last time). None: not recorded (before 0.21.0).
    pub prev_ms: Option<i64>,
    pub burst_n: Option<i64>,
    pub burst_ms: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct Base {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone)]
pub struct VisitBase {
    pub base_id: String,
    pub start_ms: i64,
    pub via: String,
}

#[derive(Debug, Clone)]
pub struct Visit {
    pub id: i64,
    pub radio_id: String,
    /// (railroad, number) from the locomotive table.
    pub loco: Option<(String, String)>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub sightings: i64,
    pub bases: Vec<VisitBase>,
}

/// An EOT presence with what the hub derives from its frames.
#[derive(Debug, Clone)]
pub struct Eot {
    pub train: trains::Train,
    pub transmitters: Value,
    pub doppler: trains::Doppler,
    /// The Doppler fits per distance, when more than one line is near (see `trains::on_line`).
    pub fits: Vec<trains::Fit>,
    /// Closest approach: (time, source, 1-sigma error in s).
    pub closest: Option<(i64, &'static str, f64)>,
}

#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub eot: Vec<Eot>,
    pub dpu: Vec<dpu::Train>,
    pub visits: Vec<Visit>,
    pub waysides: Vec<Wayside>,
    pub changes: Vec<Change>,
    pub bases: Vec<Base>,
    pub lines: Vec<Line>,
    /// Station position (lat, lon).
    pub station: Option<(f64, f64)>,
}

impl Inputs {
    /// Add the learned routes of the lines that have no imported data: an import always wins.
    pub fn add_routes(&mut self, routes: &[Arc<Route>]) {
        let known = self.lines.len();
        for r in routes {
            let has = |l: &Line| l.railroad == r.railroad && l.line == r.line;
            if !self.lines[..known].iter().any(has) {
                self.lines.push(Line {
                    railroad: r.railroad,
                    line: r.line,
                    status: "inferred".into(),
                    learned: Some(r.clone()),
                    ..Default::default()
                });
            }
        }
    }

    /// What the hub had heard at `now`: for replays and tests that step through time.
    #[cfg(test)]
    pub fn until(&self, now: i64) -> Inputs {
        let mut i = self.clone();
        i.changes.retain(|c| c.ts_ms <= now);
        i.eot.retain(|e| e.train.start_ms <= now);
        for e in &mut i.eot {
            e.train.end_ms = e.train.end_ms.min(now);
            if e.closest.is_some_and(|c| c.0 > now) {
                e.closest = None;
            }
        }
        i.dpu.retain(|d| d.start_ms <= now);
        for d in &mut i.dpu {
            d.end_ms = d.end_ms.min(now);
        }
        i.visits.retain(|v| v.start_ms <= now);
        for v in &mut i.visits {
            v.end_ms = v.end_ms.min(now);
            v.bases.retain(|b| b.start_ms <= now);
        }
        i
    }
}

// ---------------------------------------------------------------- geometry

/// Local flat coordinates in metres around a reference point.
fn xy(lat0: f64, lat: f64, lon: f64, lon0: f64) -> (f64, f64) {
    let k = 111_320.0;
    ((lon - lon0) * k * lat0.to_radians().cos(), (lat - lat0) * k)
}

/// Where the station is on a line: (line index, continuous milepost, distance to the line in m).
#[derive(Debug, Clone, Copy)]
pub struct StationOnLine {
    pub line: usize,
    pub mp: f64,
    pub off_m: f64,
}

/// Every line the station is on, the nearest first: the station projected onto the segments
/// between consecutive waysides (by milepost) with a position, the nearest segment of each line.
/// A line after the first counts only within [`NEAR_LINE_M`], and only when the station lies
/// beside it: past its last wayside with a position there is no place where its trains pass (a
/// train that goes on under another line number would count two times).
pub fn station_on_lines(inp: &Inputs) -> Vec<StationOnLine> {
    let Some((lat0, lon0)) = inp.station else {
        return Vec::new();
    };
    // with whether the station lies beside the line, not past its end
    let mut all: Vec<(StationOnLine, bool)> = Vec::new();
    for (li, line) in inp.lines.iter().enumerate() {
        if line.learned.is_some() {
            continue; // its order is not the milepost order of an import
        }
        let mut pts: Vec<(f64, (f64, f64))> = inp
            .waysides
            .iter()
            .filter(|w| w.railroad == line.railroad && w.line == line.line)
            .filter_map(|w| Some((line.cont(w.milepost?), xy(lat0, w.lat?, w.lon?, lon0))))
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (Some(first), Some(last)) = (pts.first().map(|p| p.0), pts.last().map(|p| p.0)) else {
            continue;
        };
        let mut best: Option<(StationOnLine, bool)> = None;
        for p in pts.windows(2) {
            let ((m1, (x1, y1)), (m2, (x2, y2))) = (p[0], p[1]);
            let (dx, dy) = (x2 - x1, y2 - y1);
            let l2 = dx * dx + dy * dy;
            if l2 <= 0.0 {
                continue;
            }
            let t = (-(x1 * dx + y1 * dy) / l2).clamp(0.0, 1.0);
            let (px, py) = (x1 + t * dx, y1 + t * dy);
            let off = (px * px + py * py).sqrt();
            if best.map_or(true, |b| off < b.0.off_m) {
                let past_end = (t <= 0.0 && m1 <= first) || (t >= 1.0 && m2 >= last);
                let s = StationOnLine {
                    line: li,
                    mp: m1 + t * (m2 - m1),
                    off_m: off,
                };
                best = Some((s, !past_end));
            }
        }
        all.extend(best);
    }
    all.sort_by(|a, b| a.0.off_m.total_cmp(&b.0.off_m));
    all.into_iter()
        .enumerate()
        .filter(|(i, (s, beside))| *i == 0 || (*beside && s.off_m <= NEAR_LINE_M))
        .map(|(_, (s, _))| s)
        .collect()
}

/// The nearest of [`station_on_lines`]: the line that the pages show first.
pub fn station_on_line(inp: &Inputs) -> Option<StationOnLine> {
    station_on_lines(inp).into_iter().next()
}

/// Unit vector along a line towards rising group numbers, from its waysides' positions.
fn rising_axis(inp: &Inputs, line: &Line) -> Option<(f64, f64, f64, f64)> {
    if line.learned.is_some() {
        return None; // rising is not the direction of the group numbers
    }
    let ws: Vec<&Wayside> = inp
        .waysides
        .iter()
        .filter(|w| w.railroad == line.railroad && w.line == line.line && w.lat.is_some())
        .collect();
    let lo = ws.iter().min_by_key(|w| w.group)?;
    let hi = ws.iter().max_by_key(|w| w.group)?;
    if lo.group == hi.group {
        return None;
    }
    let (lat0, lon0) = (lo.lat?, lo.lon?);
    let (x, y) = xy(lat0, hi.lat?, hi.lon?, lon0);
    let n = (x * x + y * y).sqrt();
    (n > 0.0).then(|| (lat0, lon0, x / n, y / n))
}

// ---------------------------------------------------------------- wayside tracks

/// A head passing one wayside: a signal facing the direction of travel dropped to an
/// occupied code.
#[derive(Debug, Clone)]
pub struct Passage {
    pub wiu: String,
    pub group: i64,
    /// Milepost as imported, and continuous (equations removed).
    pub milepost: Option<f64>,
    pub mp: Option<f64>,
    pub mp_err_mi: f64,
    pub name: Option<String>,
    pub drop_ms: i64,
    /// The same signal back to proceed: the block behind is clear.
    pub clear_ms: Option<i64>,
    /// Whether that clear is the rear passing (see [`rear_clears`]): only those give the length,
    /// the rear and the end of the track's span.
    pub clear_rear: bool,
    /// A control point (a wayside with a switch).
    pub cp: bool,
    /// When the drop was first heard (`drop_ms` is the head time: the same, or re-timed from the
    /// neighbours when the drop may have come earlier, see [`retime_heads`]), and how much
    /// earlier it may have come (ms; 0 = heard as it happened or not known).
    pub heard_ms: i64,
    pub window_ms: i64,
    /// The clear was heard in its burst (not first in a later keepalive).
    pub clear_sure: bool,
    pub signal: usize,
    pub from: u8,
    pub to: u8,
    /// Status of the codes' classes (inferred, confirmed).
    pub class_status: &'static str,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub line: usize,
    pub rising: bool,
    pub passages: Vec<Passage>,
}

impl Track {
    pub fn key(&self, lines: &[Line]) -> String {
        let l = &lines[self.line];
        let p = &self.passages[0];
        format!(
            "track:{}-{}:{}:{}:{}",
            l.railroad,
            l.line,
            if self.rising { "r" } else { "f" },
            p.wiu,
            p.drop_ms
        )
    }
}

/// A wayside's last packet before a change further back than this: its keepalives (about every
/// 15 min) were not heard, or its unchanged packets are no longer stored; the change's time is
/// then taken as it was heard.
const KEEPALIVE_MS: i64 = 1_000_000;
/// The transmissions of a full burst span 120 s; a shorter span heard means its start (or its
/// end) was missed.
const BURST_SPAN_MS: i64 = 116_000;
/// A head time whose window is wider than this is re-timed from its neighbours.
const RETIME_MS: i64 = 8_000;

/// How much earlier than first heard a change may have happened, and whether it was heard in
/// its burst. A wayside repeats a new state every 4 s for 120 s: a change heard in fewer than 3
/// transmissions, with no other change soon after, was first heard in a later keepalive (or the
/// burst's tail) and may have happened any time since the wayside's previous packet. A burst
/// heard over a shorter span than 120 s may have started up to the difference earlier. Changes
/// without burst data (before 0.21.0), after a long silence, or newer than a burst (`end`: the
/// newest data) are taken as heard.
fn change_window(c: &Change, next: Option<i64>, end: i64) -> (i64, bool) {
    let (Some(prev), Some(n), Some(last)) = (c.prev_ms, c.burst_n, c.burst_ms) else {
        return (0, true);
    };
    if c.ts_ms - prev > KEEPALIVE_MS
        || next.is_some_and(|x| x - c.ts_ms < crate::itc::BURST_MS)
        || end - c.ts_ms < crate::itc::BURST_MS
    {
        return (0, true);
    }
    if n < 3 {
        return (c.ts_ms - prev, false);
    }
    (
        (BURST_SPAN_MS - (last - c.ts_ms)).clamp(0, c.ts_ms - prev),
        true,
    )
}

/// Which way a signal (from 0) of a wayside faces: true = towards rising group numbers.
type Facing<'a> = &'a dyn Fn(&Line, &Wayside, usize) -> Option<bool>;

/// The imported line data, see [`Line::signal_rising`].
fn line_rule(line: &Line, w: &Wayside, i: usize) -> Option<bool> {
    Some(line.signal_rising(&w.wiu, i))
}

/// Signal-level passages from the wayside changes (oldest first), per line.
#[cfg(test)]
pub fn passages(inp: &Inputs) -> Vec<(usize, bool, Passage)> {
    passages_by(inp, &line_rule)
}

/// As [`passages`], with the facing of each signal from `facing` (None: not known, not used).
fn passages_by(inp: &Inputs, facing: Facing) -> Vec<(usize, bool, Passage)> {
    let end = inp
        .changes
        .iter()
        .map(|c| c.ts_ms.max(c.burst_ms.unwrap_or(0)))
        .max()
        .unwrap_or(0);
    let ws: HashMap<&str, &Wayside> = inp.waysides.iter().map(|w| (w.wiu.as_str(), w)).collect();
    let mut by_wiu: BTreeMap<&str, Vec<&Change>> = BTreeMap::new();
    for c in &inp.changes {
        by_wiu.entry(c.wiu.as_str()).or_default().push(c);
    }
    let mut out = Vec::new();
    for (wiu, mut ch) in by_wiu {
        let Some(w) = ws.get(wiu) else { continue };
        let Some(li) = inp
            .lines
            .iter()
            .position(|l| l.railroad == w.railroad && l.line == w.line && l.learned.is_none())
        else {
            continue;
        };
        let line = &inp.lines[li];
        let Some(table) = codes::table(w.railroad as u16) else {
            continue;
        };
        ch.sort_by_key(|c| c.ts_ms);
        // open passage per signal: index into `out`
        let mut open: HashMap<usize, usize> = HashMap::new();
        for k in 1..ch.len() {
            let (a, b) = (ch[k - 1], ch[k]);
            let (window_ms, sure) = change_window(b, ch.get(k + 1).map(|c| c.ts_ms), end);
            if a.signals.len() != b.signals.len() {
                open.clear();
                continue;
            }
            // signals facing both ways dropping at once (all at stop): not a train passing
            let drops: Vec<bool> = a
                .signals
                .iter()
                .zip(&b.signals)
                .enumerate()
                .filter(|(_, (&f, &t))| {
                    table.class(f).0 == Class::Proceed && table.class(t).0 == Class::Occupied
                })
                .filter_map(|(i, _)| facing(line, w, i))
                .collect();
            let both = drops.contains(&true) && drops.contains(&false);
            for (i, (&f, &t)) in a.signals.iter().zip(&b.signals).enumerate() {
                let ((cf, sf), (ct, st)) = (table.class(f), table.class(t));
                if cf == Class::Proceed && ct == Class::Occupied && !both {
                    let Some(rising) = facing(line, w, i) else {
                        continue;
                    };
                    let worst = sf.min(st);
                    out.push((
                        li,
                        rising,
                        Passage {
                            wiu: w.wiu.clone(),
                            group: w.group,
                            milepost: w.milepost,
                            mp: w.milepost.map(|m| line.cont(m)),
                            mp_err_mi: w
                                .error_m
                                .map_or(MP_ERR_DEFAULT_MI, |e| (e / M_PER_MILE).clamp(0.05, 1.0)),
                            name: w.name.clone(),
                            drop_ms: b.ts_ms,
                            heard_ms: b.ts_ms,
                            // a lone drop: its time is the neighbours' (or as heard)
                            window_ms,
                            clear_ms: None,
                            clear_sure: false,
                            clear_rear: false,
                            cp: w.switches.is_some_and(|n| n > 0),
                            signal: i,
                            from: f,
                            to: t,
                            class_status: worst.as_str(),
                        },
                    ));
                    open.insert(i, out.len() - 1);
                } else if cf == Class::Occupied && ct == Class::Proceed {
                    if let Some(k) = open.remove(&i) {
                        out[k].2.clear_ms = Some(b.ts_ms);
                        out[k].2.clear_sure = sure;
                    }
                }
            }
        }
    }
    out.sort_by_key(|p| p.2.drop_ms);
    // one passage per wayside and direction: drops of several signals close together
    let mut merged: Vec<(usize, bool, Passage)> = Vec::new();
    for p in out {
        if let Some(m) = merged.iter_mut().rev().take(50).find(|m| {
            m.0 == p.0
                && m.1 == p.1
                && m.2.wiu == p.2.wiu
                && p.2.drop_ms - m.2.drop_ms <= SAME_PASSAGE_MS
        }) {
            if m.2.clear_ms.is_none() {
                m.2.clear_ms = p.2.clear_ms;
                m.2.clear_sure = p.2.clear_sure;
            }
            continue;
        }
        merged.push(p);
    }
    merged
}

/// Chain passages into tracks: each passage extends the open track whose last passage is the
/// nearest wayside behind it (in group order for its direction), at a plausible time and speed.
/// A real train keeps its speed for more than one leg: a leg over `LEG_MAX_MPH` needs the leg before
/// it, or one to a later passage, at a similar speed. In 4 days of data of one line, a higher limit
/// alone joined wrong passages: the legs between 90 and 150 mph had slow legs beside them.
/// Tracks of fewer than `MIN_PASSAGES` are dropped (signals also drop when a route is set).
/// The lines without an import have the tracks of their learned routes.
pub fn tracks(inp: &Inputs) -> Vec<Track> {
    let mut out = tracks_by(inp, &line_rule);
    let ws: HashMap<&str, &Wayside> = inp.waysides.iter().map(|w| (w.wiu.as_str(), w)).collect();
    for (li, l) in inp.lines.iter().enumerate() {
        let Some(route) = &l.learned else { continue };
        for mut t in route.tracks(&inp.changes) {
            t.line = li;
            for p in &mut t.passages {
                // the place in the route was the group number; give the site's own back
                if let Some(w) = ws.get(p.wiu.as_str()) {
                    p.group = w.group;
                    p.milepost = w.milepost;
                    p.cp = w.switches.is_some_and(|n| n > 0);
                }
            }
            out.push(t);
        }
    }
    out
}

/// When the head of a track of a learned route passed the receiver, at the place that the rear
/// devices show ([`crate::learn_line::place`]).
fn at_learned_place(t: &Track, route: &Route) -> Option<AtStation> {
    let (head_ms, around) = route.head_at(t, route.station?)?;
    let dt = (t.passages[around.1].drop_ms - t.passages[around.0].drop_ms) as f64 / 1000.0;
    Some(AtStation {
        head_ms,
        err_s: (PLACE_ERR_S.powi(2) + (0.15 * dt).powi(2)).sqrt(),
        how: "learned_place",
        around,
    })
}

/// As [`tracks`], with the facing of each signal from `facing`.
pub fn tracks_by(inp: &Inputs, facing: Facing) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::new();
    let all = passages_by(inp, facing);
    for (n, (li, rising, p)) in all.iter().enumerate() {
        let (li, rising) = (*li, *rising);
        // a fast leg to `p` at `mph`: is a later passage reached at a similar speed?
        let goes_on = |mph: f64| {
            all[n + 1..]
                .iter()
                .take_while(|r| r.2.drop_ms - p.drop_ms <= LEG_MAX_MS)
                .filter(|r| r.0 == li && r.1 == rising)
                .filter(|r| (1..=LEG_MAX_GROUPS).contains(&ahead(rising, p, &r.2)))
                .any(|r| similar(mph, p, &r.2))
        };
        let behind = |t: &Track| {
            let q = t.passages.last().unwrap();
            let step = ahead(rising, q, p);
            // as heard; a drop first heard late (see `change_window`) may have come earlier,
            // so the leg may be shorter (p) or longer (q) by its window
            let dt = p.drop_ms - q.drop_ms;
            let (dt_lo, dt_hi) = (dt - p.window_ms, dt + q.window_ms);
            if step <= 0 || step > LEG_MAX_GROUPS || dt_hi < LEG_MIN_MS || dt_lo > LEG_MAX_MS {
                return None;
            }
            if let Some(mph) = slowest(q, p) {
                if mph > LEG_FAST_MPH {
                    return None;
                }
                let before = t.passages.iter().nth_back(1);
                if mph > LEG_MAX_MPH && !before.is_some_and(|o| similar(mph, o, q)) && !goes_on(mph)
                {
                    return None;
                }
            }
            Some((step, dt))
        };
        let best = out
            .iter()
            .enumerate()
            .filter(|(_, t)| t.line == li && t.rising == rising)
            .filter_map(|(i, t)| behind(t).map(|s| (s, i)))
            .min();
        match best {
            Some((_, i)) => out[i].passages.push(p.clone()),
            None => out.push(Track {
                line: li,
                rising,
                passages: vec![p.clone()],
            }),
        }
    }
    let mut out: Vec<Track> = out.into_iter().flat_map(split_lone_fast_legs).collect();
    out.retain(|t| t.passages.len() >= MIN_PASSAGES);
    for t in &mut out {
        retime_heads(t);
        rear_clears(t);
    }
    out
}

/// Group steps from `a` to `b` in the direction of travel.
fn ahead(rising: bool, a: &Passage, b: &Passage) -> i64 {
    if rising {
        b.group - a.group
    } else {
        a.group - b.group
    }
}

/// The lowest speed that takes a train from `a` to `b`, mph: the time between them is longer when
/// `a` was first heard late.
fn slowest(a: &Passage, b: &Passage) -> Option<f64> {
    let ms = b.drop_ms - a.drop_ms + a.window_ms;
    Some((a.mp? - b.mp?).abs() / (ms as f64 / MS_PER_MPH_MILE))
}

/// The passage that made a fast leg likely can go to another track. Such a leg is no train: the
/// track is cut there.
fn split_lone_fast_legs(mut t: Track) -> Vec<Track> {
    let ps = &t.passages;
    let lone = |i: &usize| {
        let i = *i;
        slowest(&ps[i - 1], &ps[i]).is_some_and(|v| {
            v > LEG_MAX_MPH
                && !(i >= 2 && similar(v, &ps[i - 2], &ps[i - 1]))
                && !(i + 1 < ps.len() && similar(v, &ps[i], &ps[i + 1]))
        })
    };
    let cuts: Vec<usize> = (1..ps.len()).filter(lone).collect();
    let mut out = Vec::new();
    for i in cuts.into_iter().rev() {
        out.push(Track {
            passages: t.passages.split_off(i),
            ..t
        });
    }
    out.push(t);
    out.reverse();
    out
}

/// The leg from `a` to `b` (both with a milepost and a sure time) supports a fast leg at `mph`.
fn similar(mph: f64, a: &Passage, b: &Passage) -> bool {
    a.window_ms <= RETIME_MS
        && b.window_ms <= RETIME_MS
        && leg(a, b).is_some_and(|(v, ..)| v >= LEG_FAST_RATIO * mph && v <= LEG_FAST_MPH)
}

/// Head times that may have come earlier than heard (a drop first heard in a keepalive, or a
/// burst heard late): placed at constant speed between the nearest passages on either side whose
/// time is known within [`RETIME_MS`], kept inside the window. Without such a pair, as heard.
pub fn retime_heads(t: &mut Track) {
    let ok: Vec<(usize, f64, i64)> = t
        .passages
        .iter()
        .enumerate()
        .filter(|(_, p)| p.window_ms <= RETIME_MS)
        .filter_map(|(i, p)| Some((i, p.mp?, p.drop_ms)))
        .collect();
    for i in 0..t.passages.len() {
        let p = &t.passages[i];
        let Some(mp) = p.mp.filter(|_| p.window_ms > RETIME_MS) else {
            continue;
        };
        let (Some(a), Some(b)) = (
            ok.iter().rev().find(|x| x.0 < i),
            ok.iter().find(|x| x.0 > i),
        ) else {
            continue;
        };
        if a.1 == b.1 {
            continue;
        }
        let f = ((mp - a.1) / (b.1 - a.1)).clamp(0.0, 1.0);
        let at = a.2 + (f * (b.2 - a.2) as f64) as i64;
        let p = &mut t.passages[i];
        p.drop_ms = at.clamp(p.heard_ms - p.window_ms, p.heard_ms);
    }
}

/// Which block clears of a track are the rear passing. An intermediate signal clears when the
/// tail leaves the block ahead; a clear later than 3 times the median delay of the track's
/// intermediate clears (at least 10 min) is not the rear (a following train, a held route).
/// A control point's signals rest at stop and clear for the next route, so its clear counts
/// only within the delay the intermediates show (1.5 times their median, at least 2 min more);
/// without an intermediate clear to compare with, it does not count.
/// The rear passes the waysides in order and never before the head: a clear before the head was at
/// the next wayside, or after the clear of a wayside further on, is not the rear either.
pub fn rear_clears(t: &mut Track) {
    let delay = |p: &Passage| p.clear_ms.map(|c| (c - p.drop_ms) as f64 / 1000.0);
    let ints: Vec<f64> = t
        .passages
        .iter()
        .filter(|p| !p.cp && p.clear_sure)
        .filter_map(delay)
        .collect();
    let late = crate::waysides_page::late_clear_s(&ints);
    let usable: Vec<f64> = ints
        .iter()
        .copied()
        .filter(|d| *d >= 0.0 && *d <= late)
        .collect();
    let mut sorted = usable.clone();
    sorted.sort_by(f64::total_cmp);
    let expected = sorted
        .get(sorted.len() / 2)
        .map(|m| (1.5 * m).max(m + 120.0));
    for p in &mut t.passages {
        p.clear_rear = match delay(p) {
            // first heard in a later keepalive: it came some time before, not then
            _ if !p.clear_sure => false,
            Some(d) if d < 0.0 => false,
            Some(d) if !p.cp => d <= late,
            Some(d) => expected.is_some_and(|e| d <= e),
            None => false,
        };
    }
    let mut first_after = i64::MAX;
    for i in (0..t.passages.len()).rev() {
        let head_next = t
            .passages
            .get(i + 1)
            .filter(|n| neighbours(&t.passages[i], n))
            .map_or(i64::MIN, |n| n.drop_ms);
        let p = &mut t.passages[i];
        if let Some(c) = p.clear_ms.filter(|_| p.clear_rear) {
            p.clear_rear = c >= head_next && c <= first_after;
            if p.clear_rear {
                first_after = c;
            }
        }
    }
}

/// No wayside is missing between two passages: their group numbers follow each other.
fn neighbours(a: &Passage, b: &Passage) -> bool {
    (a.group - b.group).abs() == 1
}

/// Speed from two passages, mph, with its 1-sigma error.
fn leg(a: &Passage, b: &Passage) -> Option<(f64, f64, f64, f64)> {
    let (ma, mb) = (a.mp?, b.mp?);
    let miles = (mb - ma).abs();
    let s = (b.drop_ms - a.drop_ms) as f64 / 1000.0;
    if miles <= 0.0 || s <= 0.0 {
        return None;
    }
    let v = miles / (s / 3600.0);
    let rel = ((a.mp_err_mi.powi(2) + b.mp_err_mi.powi(2)) / (miles * miles)
        + 2.0 * PASSAGE_ERR_S.powi(2) / (s * s))
        .sqrt();
    Some((v, v * rel, miles, s))
}

/// What a track says at the station.
#[derive(Debug, Clone)]
pub struct AtStation {
    pub head_ms: i64,
    pub err_s: f64,
    pub how: &'static str,
    /// The passages before and after the station.
    pub around: (usize, usize),
}

/// Time the head passes the station's milepost: interpolated between the passages on either
/// side, or extrapolated a few miles past the end of the track, but only when no wayside of the
/// line (`line_mps`: their continuous mileposts) lies between that end and the station: the train
/// would have dropped it, so it never reached the station (it started or stopped in between).
pub fn at_station(t: &Track, mp: f64, line_mps: &[f64]) -> Option<AtStation> {
    let ps = &t.passages;
    for i in 0..ps.len() - 1 {
        let (Some(a), Some(b)) = (ps[i].mp, ps[i + 1].mp) else {
            continue;
        };
        if (a <= mp && mp <= b) || (b <= mp && mp <= a) {
            let f = if a == b { 0.0 } else { (mp - a) / (b - a) };
            let dt = (ps[i + 1].drop_ms - ps[i].drop_ms) as f64;
            // the head moves at changing speed between the two: half the leg time at most
            let err = (PASSAGE_ERR_S.powi(2) + (0.15 * dt / 1000.0).powi(2)).sqrt();
            return Some(AtStation {
                head_ms: ps[i].drop_ms + (f * dt) as i64,
                err_s: err,
                how: "interpolated",
                around: (i, i + 1),
            });
        }
    }
    // beyond either end, by a few miles: extrapolate with the end leg's speed
    let ends = [(0usize, 1usize), (ps.len() - 1, ps.len() - 2)];
    for (e, n) in ends {
        let (Some(me), Some(_)) = (ps[e].mp, ps[n].mp) else {
            continue;
        };
        let Some((v, _, _, _)) = leg(&ps[e.min(n)], &ps[e.max(n)]) else {
            continue;
        };
        let d = (mp - me).abs();
        // the station lies on the far side of the end passage from its neighbour
        let ahead = (mp - me).signum() != (ps[n].mp.unwrap() - me).signum();
        let (lo, hi) = (me.min(mp), me.max(mp));
        let skipped = line_mps.iter().any(|&w| w > lo + 0.05 && w < hi - 0.05);
        if d <= EXTRAPOLATE_MI && ahead && !skipped {
            let dt = d / v * MS_PER_MPH_MILE;
            let head = if e == 0 {
                ps[e].drop_ms - dt as i64
            } else {
                ps[e].drop_ms + dt as i64
            };
            return Some(AtStation {
                head_ms: head,
                err_s: (PASSAGE_ERR_S.powi(2) + (0.3 * dt / 1000.0).powi(2)).sqrt(),
                how: "extrapolated",
                around: (e, e),
            });
        }
    }
    None
}

/// Continuous mileposts of the waysides of a line that have one.
fn line_mps(inp: &Inputs, li: usize) -> Vec<f64> {
    let l = &inp.lines[li];
    inp.waysides
        .iter()
        .filter(|w| w.railroad == l.railroad && w.line == l.line)
        .filter_map(|w| w.milepost.map(|m| l.cont(m)))
        .collect()
}

/// Wayside speed near the station: the passages around it, widened until they span
/// `SPEED_SPAN_MI` (intermediate mileposts are rough).
pub fn wayside_speed(t: &Track, around: (usize, usize)) -> Option<Value> {
    let ps = &t.passages;
    let (mut i, mut j) = if around.0 == around.1 {
        let k = around.0;
        if k == 0 {
            (0, 1)
        } else {
            (k - 1, k)
        }
    } else {
        around
    };
    let span = |i: usize, j: usize| match (ps[i].mp, ps[j].mp) {
        (Some(a), Some(b)) => (b - a).abs(),
        _ => 0.0,
    };
    while span(i, j) < SPEED_SPAN_MI {
        let (left, right) = (i > 0, j + 1 < ps.len());
        if !left && !right {
            break;
        }
        // widen on the side with the shorter step first
        let dl = if left { span(i - 1, i) } else { f64::INFINITY };
        let dr = if right { span(j, j + 1) } else { f64::INFINITY };
        if dl <= dr {
            i -= 1
        } else {
            j += 1
        }
    }
    let (v, e, miles, s) = leg(&ps[i], &ps[j])?;
    let r = |x: f64| (x * 10.0).round() / 10.0;
    Some(json!({
        "mph": r(v), "kmh": r(v * 1.609_344), "error_mph": r(e),
        "from_wiu": ps[i].wiu, "to_wiu": ps[j].wiu, "miles": (miles * 100.0).round() / 100.0,
        "seconds": s.round(), "source": "itc", "method": "waysides", "confidence": "estimated",
    }))
}

/// Every leg's speed, for the detail view.
fn legs(t: &Track) -> Vec<Value> {
    t.passages
        .windows(2)
        .filter_map(|p| {
            let (v, e, miles, s) = leg(&p[0], &p[1])?;
            Some(json!({"from_wiu": p[0].wiu, "to_wiu": p[1].wiu, "mph": (v * 10.0).round() / 10.0,
                        "error_mph": (e * 10.0).round() / 10.0, "miles": (miles * 100.0).round() / 100.0,
                        "seconds": s.round()}))
        })
        .collect()
}

/// No train is longer than this (as `MAX_LENGTH_MI` in js/fmt.js). A longer result comes from signals
/// that something held after the train.
const MAX_LENGTH_MI: f64 = 4.0;

/// Train length from block clearing: the signal at wayside k returns to proceed when the tail
/// clears the block to k+1, so (clear at k - head at k+1) x speed is the length. Median over
/// the pairs at the station (the pair around it and one on either side), where the speed is
/// known; further away the train may have stopped. A pair with a wayside missing between them
/// does not count: the tail cleared a block that ends at the missing one. When every signal was held,
/// their delays agree and [`rear_clears`] cannot see it: a pair that gives more than
/// [`MAX_LENGTH_MI`] does not count either.
pub fn block_length(
    t: &Track,
    around: (usize, usize),
    speed_mph: f64,
    speed_err: f64,
) -> Option<Value> {
    let mut v: Vec<(f64, f64)> = Vec::new();
    let lo = around.0.saturating_sub(1);
    let hi = (around.0 + 2).min(t.passages.len());
    for p in t.passages[lo..hi].windows(2) {
        if !neighbours(&p[0], &p[1]) {
            continue;
        }
        let Some(c) = p[0].clear_ms.filter(|_| p[0].clear_rear) else {
            continue;
        };
        let d = (c - p[1].drop_ms) as f64 / 1000.0;
        let miles = speed_mph * d / 3600.0;
        if d > 0.0 && d < 20.0 * 60.0 && miles <= MAX_LENGTH_MI {
            v.push((d, miles));
        }
    }
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (d, miles) = v[v.len() / 2];
    let err = ((speed_err * d / 3600.0).powi(2)
        + (speed_mph * 2.0 * PASSAGE_ERR_S / 3600.0).powi(2)
        // the speed changes while the tail runs through the block
        + (0.15 * miles).powi(2))
    .sqrt();
    let r = |x: f64| (x * 100.0).round() / 100.0;
    Some(
        json!({"miles": r(miles), "error_miles": r(err), "km": r(miles * 1.609_344),
                "pairs": v.len(), "delay_s": d.round(), "source": "itc", "method": "block_clearing",
                "confidence": "estimated"}),
    )
}

// ---------------------------------------------------------------- the join

/// One record being built.
#[derive(Debug, Default)]
struct Rec {
    track: Option<usize>,
    station: Option<AtStation>,
    eot: Option<usize>,
    /// The EOT joined before its closest approach (presence overlap), not at it.
    eot_early: bool,
    locos: Vec<(usize, usize, &'static str, Option<bool>, bool)>, // visit, handover index, confidence, rising, shuttles
    visit: Option<usize>,
    /// Visits of a joined radio without a handover near the train (see [`FRAGMENT_GAP_MS`]).
    fragments: Vec<usize>,
    dpu: Option<(usize, &'static str)>,
    notes: Vec<String>,
}

/// Direction of a handover along the line: Some(true) = towards rising group numbers.
fn handover_rising(inp: &Inputs, line: &Line, from: &str, to: &str) -> Option<bool> {
    let (lat0, lon0, ux, uy) = rising_axis(inp, line)?;
    let pos = |id: &str| inp.bases.iter().find(|b| b.id == id);
    let (a, b) = (pos(from)?, pos(to)?);
    let (ax, ay) = xy(lat0, a.lat, a.lon, lon0);
    let (bx, by) = xy(lat0, b.lat, b.lon, lon0);
    let s = (bx - ax) * ux + (by - ay) * uy;
    (s.abs() > 500.0).then_some(s > 0.0)
}

/// A unit working locally: at least `SHUTTLE_HANDOVERS` handovers between the same two bases,
/// spread over `SHUTTLE_SPAN_MS` or more. A train dwelling near a boundary flaps for minutes.
fn shuttles(v: &Visit) -> bool {
    let mut pairs: HashMap<(&str, &str), Vec<i64>> = HashMap::new();
    for w in v.bases.windows(2) {
        let (a, b) = (w[0].base_id.as_str(), w[1].base_id.as_str());
        pairs
            .entry((a.min(b), a.max(b)))
            .or_default()
            .push(w[1].start_ms);
    }
    pairs
        .values()
        .any(|t| t.len() >= SHUTTLE_HANDOVERS && t.last().unwrap() - t[0] >= SHUTTLE_SPAN_MS)
}

/// Pick the best candidate by score (lower is better); `None` when two are too close.
fn pick<T: Copy>(mut c: Vec<(f64, T)>) -> Result<Option<T>, usize> {
    c.sort_by(|a, b| a.0.total_cmp(&b.0));
    match c.len() {
        0 => Ok(None),
        1 => Ok(Some(c[0].1)),
        n if c[1].0 - c[0].0 < AMBIGUOUS_MS => Err(n),
        _ => Ok(Some(c[0].1)),
    }
}

fn hm(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.format("%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// Whether an EOT presence (not joined at its closest approach) fits a wayside track that is
/// on its way to the station: the EOT is first heard while the track approaches (from its first
/// wayside, less a little, until its head reaches the station), the head is then at most
/// [`EARLY_EOT_MI`] out on the side the track comes from, and the EOT's closest approach, if
/// one is known, is not before the head passed. `left`: how far the head at a passage still has to
/// go to the station (miles; minutes on a learned route), at most `far`. Returns the head's
/// distance out at the EOT's start (smaller fits better).
fn early_eot_fit(
    t: &Track,
    station: Option<&AtStation>,
    left: &dyn Fn(&Passage) -> Option<f64>,
    far: f64,
    e: &Eot,
) -> Option<f64> {
    let ps = &t.passages;
    let start = e.train.start_ms;
    let first = ps.first()?.drop_ms;
    let head = station.map(|a| a.head_ms);
    if start < first - EARLY_EOT_SLACK_MS || head.is_some_and(|h| start > h + EARLY_EOT_SLACK_MS) {
        return None;
    }
    if let (Some((c, _, _)), Some(h)) = (e.closest, head) {
        if station.is_some_and(|a| a.how != "extrapolated") && c < h - EOT_BEFORE_MS {
            return None; // the EOT passed before this head did: another train
        }
    }
    // the head when the EOT was first heard: the last wayside passed by then (or the first)
    let at = ps
        .iter()
        .filter(|p| left(p).is_some())
        .take_while(|p| p.drop_ms <= start)
        .last()
        .or_else(|| ps.iter().find(|p| left(p).is_some()))?;
    let out = left(at)?;
    // on the approach side (a little past the station still counts: rough mileposts)
    (-0.5..=far).contains(&out).then_some(out)
}

/// Build the records from the inputs.
pub fn build(inp: &Inputs) -> Vec<Value> {
    let sts = station_on_lines(inp);
    let on = |line: usize| sts.iter().find(|s| s.line == line).copied();
    let trk = tracks(inp);
    let mut recs: Vec<Rec> = Vec::new();
    // tracks first: those passing the station anchor a passage
    for (i, t) in trk.iter().enumerate() {
        let station = match &inp.lines[t.line].learned {
            Some(route) => at_learned_place(t, route),
            None => on(t.line).and_then(|s| at_station(t, s.mp, &line_mps(inp, t.line))),
        };
        recs.push(Rec {
            track: Some(i),
            station,
            ..Default::default()
        });
    }
    let head = |r: &Rec| r.station.as_ref().map(|s| s.head_ms);
    // track speed at the station (mph, error), for expected EOT delays
    let speed_of = |r: &Rec| -> Option<(f64, f64)> {
        let s = wayside_speed(&trk[r.track?], r.station.as_ref()?.around)?;
        Some((s["mph"].as_f64()?, s["error_mph"].as_f64()?))
    };

    // EOT presences: by closest approach, behind a head at the station
    let mut eot_taken = vec![false; inp.eot.len()];
    let mut eot_for: HashMap<usize, Vec<(f64, usize)>> = HashMap::new();
    for (k, e) in inp.eot.iter().enumerate() {
        let Some((tc, _, _)) = e.closest else {
            continue;
        };
        let mut cand = Vec::new();
        for (ri, r) in recs.iter().enumerate() {
            let Some(h) = head(r) else { continue };
            let d = tc - h;
            if !(-EOT_BEFORE_MS..=EOT_AFTER_MS).contains(&d) {
                continue;
            }
            // expected delay: block length / speed when known, else 90 s
            let exp = match (
                speed_of(r),
                r.track.zip(r.station.as_ref()).and_then(|(t, s)| {
                    speed_of(r).and_then(|(v, ve)| block_length(&trk[t], s.around, v, ve))
                }),
            ) {
                (Some((v, _)), Some(l)) if v > 0.0 => {
                    l["miles"].as_f64().unwrap_or(0.0) / v * MS_PER_MPH_MILE
                }
                _ => 90_000.0,
            };
            cand.push(((d as f64 - exp).abs(), ri));
        }
        match pick(cand.clone()) {
            Ok(Some(ri)) => eot_for
                .entry(ri)
                .or_default()
                .push((cand.iter().find(|c| c.1 == ri).unwrap().0, k)),
            Ok(None) => {}
            Err(n) => {
                for (_, ri) in cand {
                    recs[ri].notes.push(format!(
                        "EOT {} (closest {}) fits {n} trains: not joined",
                        e.train.unit_addr,
                        hm(tc)
                    ));
                }
            }
        }
    }
    for (ri, mut c) in eot_for {
        c.sort_by(|a, b| a.0.total_cmp(&b.0));
        recs[ri].eot = Some(c[0].1);
        eot_taken[c[0].1] = true;
        for (_, k) in &c[1..] {
            recs[ri].notes.push(format!(
                "EOT {} also fits, less well: not joined",
                inp.eot[*k].train.unit_addr
            ));
        }
    }

    // Early join: an EOT heard while a track approaches, before its closest approach is known
    // (else the train shows twice for ~20 min: the EOT "heard" and the track "approaching").
    // The join at the closest approach above stays the confirmation: it runs first and wins.
    // A wrong join with two trains on their way is avoided by joining only when exactly one
    // track fits, on any line of the station; with two the EOT waits for its closest approach
    // (noted as ambiguous).
    let placed = |l: &Line| l.learned.as_ref().is_some_and(|r| r.station.is_some());
    if !sts.is_empty() || inp.lines.iter().any(placed) {
        for (k, e) in inp.eot.iter().enumerate() {
            let t = &e.train;
            // a moving train's EOT; HOT-only polling and parked units never join early
            if eot_taken[k] || t.kind != trains::Kind::Train || t.moving_frames == 0 {
                continue;
            }
            let mut cand: Vec<(f64, usize)> = Vec::new();
            for (ri, r) in recs.iter().enumerate() {
                let Some(tr) = r.track.map(|i| &trk[i]) else {
                    continue;
                };
                if r.eot.is_some() {
                    continue;
                }
                let at = r.station.as_ref();
                let fit = if let Some(route) = &inp.lines[tr.line].learned {
                    let left = |p: &Passage| route.minutes_left(&p.wiu, tr.rising);
                    early_eot_fit(tr, at, &left, EARLY_EOT_MIN, e)
                } else if let Some(s) = on(tr.line) {
                    let d = if tr.rising { 1.0 } else { -1.0 };
                    early_eot_fit(tr, at, &|p| Some((s.mp - p.mp?) * d), EARLY_EOT_MI, e)
                } else {
                    None
                };
                if let Some(c) = fit {
                    cand.push((c, ri));
                }
            }
            match cand.len() {
                0 => {}
                1 => {
                    let ri = cand[0].1;
                    recs[ri].eot = Some(k);
                    recs[ri].eot_early = true;
                    eot_taken[k] = true;
                }
                n => {
                    for (_, ri) in cand {
                        recs[ri].notes.push(format!(
                            "EOT {} heard while {n} trains approach: not joined",
                            t.unit_addr
                        ));
                    }
                }
            }
        }
    }

    // locomotive handovers near the head time, in the track's direction
    let mut visit_taken = vec![false; inp.visits.len()];
    // local units that fit several trains: the note goes on their own record
    let mut local_fits: HashMap<usize, usize> = HashMap::new();
    for (vi, v) in inp.visits.iter().enumerate() {
        if v.sightings < MIN_SIGHTINGS {
            continue;
        }
        let shuttle = shuttles(v);
        // per record: the best handover of this visit
        let mut per_rec: Vec<(f64, usize, usize, Option<bool>)> = Vec::new();
        for (ri, r) in recs.iter().enumerate() {
            let (Some(h), Some(ti)) = (head(r), r.track) else {
                continue;
            };
            let t = &trk[ti];
            let line = &inp.lines[t.line];
            let mut best: Option<(f64, usize, Option<bool>)> = None;
            for k in 1..v.bases.len() {
                let at = v.bases[k].start_ms;
                let d = at - h;
                if !(-HANDOVER_BEFORE_MS..=HANDOVER_AFTER_MS).contains(&d) {
                    continue;
                }
                let dir = handover_rising(inp, line, &v.bases[k - 1].base_id, &v.bases[k].base_id);
                if dir == Some(!t.rising) {
                    continue; // the other way: not this train
                }
                let score = (d - 5 * MIN).abs() as f64;
                if best.map_or(true, |b| score < b.0) {
                    best = Some((score, k, dir));
                }
            }
            if let Some((s, k, dir)) = best {
                per_rec.push((s, ri, k, dir));
            }
        }
        match pick(per_rec.iter().map(|x| (x.0, (x.1, x.2, x.3))).collect()) {
            Ok(Some((ri, k, dir))) => {
                let conf = if dir.is_some() && !shuttle && v.loco.is_some() {
                    "probable"
                } else {
                    "possible"
                };
                recs[ri].locos.push((vi, k, conf, dir, shuttle));
                visit_taken[vi] = true;
            }
            Ok(None) => {}
            Err(n) if shuttle && v.end_ms - v.start_ms >= LOCAL_UNIT_MS => {
                local_fits.insert(vi, n);
            }
            Err(n) => {
                for x in &per_rec {
                    recs[x.1].notes.push(format!(
                        "locomotive radio {} fits {n} trains: not joined",
                        v.radio_id
                    ));
                }
            }
        }
    }

    // fragments: a radio's other visits near the train it is joined to, heard at one base
    // (no handover of their own), join that train instead of a record of their own
    for (vi, v) in inp.visits.iter().enumerate() {
        if visit_taken[vi] || v.sightings < MIN_SIGHTINGS {
            continue;
        }
        let handover = v.bases.windows(2).any(|w| w[0].base_id != w[1].base_id);
        if handover {
            continue; // it moved between bases: a passage of its own
        }
        let mut best: Option<(i64, usize)> = None;
        for (ri, r) in recs.iter().enumerate() {
            let mut span: Option<(i64, i64)> = None;
            let mut add = |a: i64, b: i64| {
                span = Some(span.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
            };
            let mut mine = false;
            for &(j, ..) in &r.locos {
                if inp.visits[j].radio_id == v.radio_id {
                    add(inp.visits[j].start_ms, inp.visits[j].end_ms);
                    mine = true;
                }
            }
            if !mine {
                continue;
            }
            if let Some(t) = r.track.map(|i| &trk[i]) {
                add(t.passages[0].drop_ms, t.passages.last().unwrap().drop_ms);
            }
            let (a, b) = span.unwrap();
            let gap = (a - v.end_ms).max(v.start_ms - b).max(0);
            if gap <= FRAGMENT_GAP_MS && best.map_or(true, |(g, _)| gap < g) {
                best = Some((gap, ri));
            }
        }
        if let Some((_, ri)) = best {
            recs[ri].fragments.push(vi);
            visit_taken[vi] = true;
        }
    }

    // records for the EOT presences and visits not joined
    for (k, taken) in eot_taken.iter().enumerate() {
        if !taken {
            recs.push(Rec {
                eot: Some(k),
                ..Default::default()
            });
        }
    }
    for (vi, taken) in visit_taken.iter().enumerate() {
        // a radio without a road number may be a false ID: it joins trains, but is no record alone
        let v = &inp.visits[vi];
        if !taken && v.sightings >= MIN_SIGHTINGS && v.loco.is_some() {
            let notes = local_fits
                .get(&vi)
                .map(|n| {
                    vec![format!(
                        "locomotive radio {} fits {n} trains: not joined (heard for {:.0} h, back and forth \
                         between bases: a local or yard unit)",
                        v.radio_id,
                        (v.end_ms - v.start_ms) as f64 / 3_600_000.0
                    )]
                })
                .unwrap_or_default();
            recs.push(Rec {
                visit: Some(vi),
                notes,
                ..Default::default()
            });
        }
    }

    // DPU trains: heard over about the same time as one record
    let span_of = |r: &Rec| -> Option<(i64, i64)> {
        let mut s: Option<(i64, i64)> = None;
        let mut add = |a: i64, b: i64| {
            s = Some(s.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
        };
        if let Some(h) = head(r) {
            add(h - 10 * MIN, h + 10 * MIN);
        }
        if let Some(k) = r.eot {
            let t = &inp.eot[k].train;
            if t.kind != trains::Kind::Polling {
                add(t.start_ms, t.end_ms);
            }
        }
        s
    };
    let mut dpu_left = Vec::new();
    for (di, d) in inp.dpu.iter().enumerate() {
        let len = (d.end_ms - d.start_ms).max(MIN) as f64;
        let mut cand: Vec<(f64, usize)> = Vec::new();
        for (ri, r) in recs.iter().enumerate() {
            let Some((a, b)) = span_of(r) else { continue };
            let ov = (b.min(d.end_ms) - a.max(d.start_ms)) as f64;
            if ov <= 0.0 {
                continue;
            }
            // share of the DPU train's time and of the record's time that overlap
            let f = (ov / len).min(ov / (b - a).max(MIN) as f64);
            cand.push((1.0 - f, ri));
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        match cand.as_slice() {
            [(s, ri)] | [(s, ri), ..]
                if *s <= 0.5 && cand.get(1).map_or(true, |c| c.0 - s >= 0.2) =>
            {
                let conf = if recs[*ri].eot.is_some() && recs[*ri].track.is_some() {
                    "probable"
                } else {
                    "possible"
                };
                if recs[*ri].dpu.is_none() {
                    recs[*ri].dpu = Some((di, conf));
                } else {
                    dpu_left.push(di);
                }
            }
            _ => dpu_left.push(di),
        }
    }
    for di in dpu_left {
        recs.push(Rec {
            dpu: Some((di, "confirmed")),
            ..Default::default()
        });
    }

    recs.iter()
        .map(|r| {
            let st = r.track.and_then(|i| on(trk[i].line));
            record(inp, &trk, st, r)
        })
        .collect()
}

/// The JSON of one record. `st`: the station on the line of its track.
fn record(inp: &Inputs, trk: &[Track], st: Option<StationOnLine>, r: &Rec) -> Value {
    let mut keys: Vec<String> = Vec::new();
    let mut sources: Vec<&str> = Vec::new();
    let mut span: Option<(i64, i64)> = None;
    let mut add = |a: i64, b: i64| {
        span = Some(span.map_or((a, b), |(x, y)| (x.min(a), y.max(b))));
    };
    let mut v = json!({});
    let mut notes = r.notes.clone();

    // on a learned route the parts fit by time alone: possible, not probable
    let on_learned = r
        .track
        .is_some_and(|i| inp.lines[trk[i].line].learned.is_some());

    // EOT part: the old fields at the top level
    let eot = r.eot.map(|k| &inp.eot[k]);
    // more than one line near: the distance of the line whose signals it passed
    let doppler = eot.map(|e| {
        st.filter(|_| r.station.is_some() && !r.eot_early)
            .and_then(|s| trains::on_line(&e.fits, s.off_m))
            .unwrap_or_else(|| e.doppler.clone())
    });
    let doppler = doppler.unwrap_or_default();
    if let Some(e) = eot {
        let t = &e.train;
        let mut o = serde_json::to_value(t).unwrap_or_default();
        o["transmitters"] = e.transmitters.clone();
        o["speed"] = doppler.json.clone();
        if let Value::Object(m) = o {
            for (k, x) in m {
                v[k] = x;
            }
        }
        if let Some(s) = &doppler.trial {
            v["doppler_trial"] = json!(s);
        }
        keys.push(format!("eot:{}:{}", t.unit_addr, t.start_ms));
        if t.eot_frames > 0 {
            sources.push("eot");
        }
        if t.hot_frames > 0 {
            sources.push("hot");
        }
        add(t.start_ms, t.end_ms);
        v["eot"] = json!({
            "unit_addr": t.unit_addr, "kind": t.kind, "start_ms": t.start_ms, "end_ms": t.end_ms,
            "source": if t.eot_frames > 0 { "eot" } else { "hot" },
            // joined early, its closest approach (if any) did not fit this train: not shown
            "closest": e.closest.filter(|_| !r.eot_early).map(|(ms, how, err)| json!({
                "ms": ms, "method": how, "error_s": err.round(), "source": "eot",
                "confidence": if how == "doppler" { "probable" } else { "possible" }})),
            "confidence": if r.eot_early || on_learned { "possible" } else if r.track.is_some() { "probable" } else { "confirmed" },
            "join": if r.track.is_none() { Value::Null } else if r.eot_early { json!("presence_overlap") } else { json!("closest_approach") },
        });
    } else {
        v["unit_addr"] = Value::Null;
    }

    // wayside track
    let track = r.track.map(|i| &trk[i]);
    let mut wspeed: Option<Value> = None;
    let mut dir_sources: Vec<Value> = Vec::new();
    let mut dir_value: Option<String> = None;
    let mut towards: Option<&crate::learn_line::Stop> = None;
    if let Some(t) = track {
        let line = &inp.lines[t.line];
        keys.push(t.key(&inp.lines));
        sources.push("itc");
        let first = &t.passages[0];
        let last = t.passages.last().unwrap();
        // a clear that is not the rear (late, or a control point's next route) does not
        // stretch the span
        let end = last.clear_ms.filter(|_| last.clear_rear);
        add(first.drop_ms, end.unwrap_or(last.drop_ms).max(last.drop_ms));
        let status = t
            .passages
            .iter()
            .map(|p| p.class_status)
            .min_by_key(|s| match *s {
                "confirmed" => 2,
                "inferred" => 1,
                _ => 0,
            })
            .unwrap_or("inferred");
        if let Some(route) = &line.learned {
            // no compass: the direction is the site at the end of the route. The groups can run
            // the other way, so `rising_groups` is not said
            towards = route.end(t.rising);
            dir_sources.push(
                json!({"value": null, "source": "itc", "method": "learned_order",
                "waysides": t.passages.len(), "confidence": "inferred"}),
            );
        } else {
            let name = line.dir_name(t.rising).to_string();
            dir_sources.push(json!({"value": name, "rising_groups": t.rising, "source": "itc",
                "method": "wayside_sequence", "waysides": t.passages.len(),
                "confidence": if line.status == "confirmed" && status == "confirmed" { "confirmed" } else { "inferred" }}));
            dir_value = Some(name);
        }
        v["waysides"] = Value::Array(
            t.passages
                .iter()
                .map(|p| {
                    json!({"wiu": p.wiu, "group": p.group, "name": p.name, "milepost": p.milepost,
                    "head_ms": p.drop_ms, "clear_ms": p.clear_ms, "clear_rear": p.clear_ms.map(|_| p.clear_rear),
                    "control_point": p.cp, "head_window_s": p.window_ms / 1000,
                    "head_heard_ms": (p.heard_ms != p.drop_ms).then_some(p.heard_ms),
                    "signal": p.signal + 1,
                    "from": p.from, "to": p.to, "source": "itc", "confidence": p.class_status})
                })
                .collect(),
        );
        v["line"] = json!({"railroad": line.railroad, "line": line.line});
        if let Some(route) = &line.learned {
            v["line"]["learned"] = json!(true);
            let left = route.minutes_left(&last.wiu, t.rising);
            v["line"]["minutes_left"] = json!(left.map(|m| (m * 10.0).round() / 10.0));
            let r2 = |x: f64| (x * 100.0).round() / 100.0;
            v["line"]["minutes_to_next"] =
                json!(route.minutes_to_next(&last.wiu, t.rising).map(r2));
            v["line"]["pace"] = json!(route.pace(&t.passages).map(r2));
        }
        if let Some(s) = &r.station {
            wspeed = wayside_speed(t, s.around);
            v["at_station"] = json!({"head_ms": s.head_ms, "error_s": s.err_s.round(),
                "method": s.how, "station_milepost": st.map(|x| (x.mp * 100.0).round() / 100.0),
                "source": "itc", "confidence": "estimated"});
        }
        v["legs"] = Value::Array(legs(t));
    }

    // locomotives
    let mut locos = Vec::new();
    let mut visits: Vec<&Visit> = Vec::new();
    for &(vi, k, conf, dir, shuttle) in &r.locos {
        let vis = &inp.visits[vi];
        visits.push(vis);
        let (from, to) = (&vis.bases[k - 1], &vis.bases[k]);
        let off = r.station.as_ref().map(|s| (to.start_ms - s.head_ms) / 1000);
        let mut l = json!({"radio_id": vis.radio_id, "visit_id": vis.id,
            "railroad": vis.loco.as_ref().map(|x| x.0.clone()), "number": vis.loco.as_ref().map(|x| x.1.clone()),
            "handover": {"from": from.base_id, "to": to.base_id, "ms": to.start_ms, "via": to.via, "offset_s": off},
            "source": "itc", "confidence": conf});
        if shuttle {
            l["note"] = json!("hands over back and forth: a local or yard unit?");
        }
        locos.push(l);
        if let (Some(d), Some(t)) = (dir, track) {
            let line = &inp.lines[t.line];
            dir_sources.push(
                json!({"value": line.dir_name(d), "rising_groups": d, "source": "itc",
                "method": "handover", "radio_id": vis.radio_id, "confidence": "probable"}),
            );
        }
    }
    if let Some(vi) = r.visit {
        visits.push(&inp.visits[vi]);
        let vis = &inp.visits[vi];
        locos.push(json!({"radio_id": vis.radio_id, "visit_id": vis.id,
            "railroad": vis.loco.as_ref().map(|x| x.0.clone()), "number": vis.loco.as_ref().map(|x| x.1.clone()),
            "handover": Value::Null, "source": "itc", "confidence": "confirmed"}));
    }
    // fragments of a joined radio's presence: parts of this train (never shown apart), but
    // they do not widen its span (a radio is heard long after its train)
    if !r.fragments.is_empty() {
        let mut fr = Vec::new();
        for &vi in &r.fragments {
            let vis = &inp.visits[vi];
            keys.push(format!("visit:{}", vis.id));
            fr.push(
                json!({"radio_id": vis.radio_id, "visit_id": vis.id, "start_ms": vis.start_ms,
                "end_ms": vis.end_ms, "base": vis.bases.first().map(|b| b.base_id.clone()),
                "source": "itc", "confidence": "possible"}),
            );
        }
        v["fragments"] = Value::Array(fr);
    }
    for vis in &visits {
        keys.push(format!("visit:{}", vis.id));
        add(vis.start_ms, vis.end_ms);
        if !sources.contains(&"itc") {
            sources.push("itc");
        }
    }
    // direction from the whole base order of the joined visits (first and last base)
    if let Some(t) = track {
        let line = &inp.lines[t.line];
        for (n, vis) in visits.iter().enumerate() {
            if let (Some(a), Some(b)) = (vis.bases.first(), vis.bases.last()) {
                if a.base_id != b.base_id {
                    if let Some(d) = handover_rising(inp, line, &a.base_id, &b.base_id) {
                        if d != t.rising && n < locos.len() {
                            locos[n]["confidence"] = json!("possible");
                            locos[n]["note"] = json!("its visit as a whole runs the other way");
                        }
                        dir_sources.push(json!({"value": line.dir_name(d), "rising_groups": d,
                            "source": "itc", "method": "base_order", "radio_id": vis.radio_id,
                            "bases": vis.bases.iter().map(|b| b.base_id.clone()).collect::<Vec<_>>(),
                            "confidence": "possible"}));
                    }
                }
            }
        }
    }
    // in handover order (the visit alone, without a handover, last): the first is shown large
    let mut idx: Vec<usize> = (0..locos.len()).collect();
    idx.sort_by_key(|&i| (locos[i]["handover"]["ms"].as_i64().unwrap_or(i64::MAX), i));
    v["locos"] = Value::Array(idx.into_iter().map(|i| locos[i].clone()).collect());
    // the locomotive sources against the waysides (or against each other without waysides):
    // they disagree when at least half of them say the other way
    let base = dir_sources.first().map(|d| d["rising_groups"].clone());
    let others: Vec<&Value> = dir_sources
        .iter()
        .skip(usize::from(track.is_some()))
        .collect();
    let against = others
        .iter()
        .filter(|d| Some(&d["rising_groups"]) != base.as_ref())
        .count();
    let disagree = against > 0 && 2 * against >= others.len();
    if disagree {
        notes.push("direction: the sources disagree".into());
    }
    v["direction"] = match (&dir_value, dir_sources.is_empty()) {
        (_, true) => Value::Null,
        (val, false) => json!({"value": val, "disagree": disagree, "sources": dir_sources}),
    };
    if let Some(s) = towards {
        v["direction"]["towards"] = json!({"wiu": s.wiu, "name": s.name});
    }

    // DPU
    if let Some((di, conf)) = r.dpu {
        let d = &inp.dpu[di];
        keys.push(format!("dpu:{}", d.id));
        sources.push("dpu");
        add(d.start_ms, d.end_ms);
        v["dpu"] = json!({"id": d.id, "freq_hz": d.freq_hz, "train_key": d.train_key,
            "start_ms": d.start_ms, "end_ms": d.end_ms, "units": d.units, "source": "dpu", "confidence": conf});
    }

    // speeds: wayside and Doppler, compared
    let dop = doppler.speed_ms.map(|ms| ms * 2.236_936);
    let mut speeds = json!({});
    if let Some(w) = &wspeed {
        speeds["wayside"] = w.clone();
    }
    if let (Some(d), Some(e)) = (dop, eot) {
        speeds["doppler"] = json!({"mph": (d * 10.0).round() / 10.0, "source": "eot", "method": "doppler",
            "confidence": "possible", "closest_ms": e.closest.map(|c| c.0)});
    }
    if let (Some(w), Some(d)) = (&wspeed, dop) {
        let (wm, we) = (
            w["mph"].as_f64().unwrap_or(0.0),
            w["error_mph"].as_f64().unwrap_or(0.0),
        );
        let diff = d - wm;
        let flag = diff.abs() > SPEED_FLAG_MPH.max(3.0 * we);
        speeds["compare"] =
            json!({"doppler_minus_wayside_mph": (diff * 10.0).round() / 10.0, "disagree": flag});
        if flag {
            notes.push(format!(
                "Doppler speed {d:.1} mph disagrees with the wayside speed {wm:.1} ± {we:.1} mph"
            ));
        }
    }
    v["speeds"] = speeds;

    // length: block clearing, and EOT closest approach after the head
    let mut length = json!({});
    if let (Some(t), Some(w)) = (track, &wspeed) {
        let (wm, we) = (
            w["mph"].as_f64().unwrap_or(0.0),
            w["error_mph"].as_f64().unwrap_or(0.0),
        );
        if let Some(b) = r
            .station
            .as_ref()
            .and_then(|s| block_length(t, s.around, wm, we))
        {
            length["block"] = b;
        }
        if let (Some(e), Some(s), false) = (eot, &r.station, r.eot_early) {
            if let Some((tc, how, err)) = e.closest {
                let d = (tc - s.head_ms) as f64 / 1000.0;
                if d > 0.0 {
                    let miles = wm * d / 3600.0;
                    let em = ((wm * (err.powi(2) + s.err_s.powi(2)).sqrt() / 3600.0).powi(2)
                        + (we * d / 3600.0).powi(2))
                    .sqrt();
                    let r2 = |x: f64| (x * 100.0).round() / 100.0;
                    length["eot"] = json!({"miles": r2(miles), "error_miles": r2(em), "km": r2(miles * 1.609_344),
                        "delay_s": d.round(), "closest": how, "source": "itc+eot",
                        "method": "eot_closest_after_head", "confidence": "estimated"});
                }
            }
        }
    }
    // why a value is missing although its decoder supplies it (codes in js/fmt.js REASONS)
    let mut none = json!({});
    let learned = track.and_then(|t| inp.lines[t.line].learned.as_ref());
    if let Some(route) = learned {
        // no miles: no speed and no length, however many sites it passed
        for k in ["speed_wayside", "length", "legs"] {
            none[k] = json!("no_mileposts");
        }
        if eot.is_some() && r.station.is_some() {
            none["length_eot"] = json!("no_mileposts");
        }
        none["direction"] = json!("no_compass");
        if r.station.is_none() {
            none["at_station"] = json!(if route.station.is_some() {
                "not_at_station"
            } else {
                "place_not_known"
            });
        }
    }
    if track.is_some() {
        if r.station.is_none() && learned.is_none() {
            none["at_station"] = json!(if st.is_some() {
                "not_at_station"
            } else {
                "no_station_on_line"
            });
        }
        if wspeed.is_none() && learned.is_none() {
            none["speed_wayside"] = json!(if r.station.is_none() {
                "not_at_station"
            } else {
                "too_few_waysides"
            });
        }
        if length.get("block").is_none() && learned.is_none() {
            none["length"] = json!(if wspeed.is_none() {
                "no_wayside_speed"
            } else {
                "no_block_clearing_at_station"
            });
        }
        if eot.is_none() {
            let amb = notes
                .iter()
                .any(|n| n.starts_with("EOT ") && n.ends_with("not joined"));
            none["eot"] = json!(if amb {
                "ambiguous"
            } else {
                "no_eot_presence_fits"
            });
        }
    }
    v["length"] = length;
    v["none"] = none;

    let (start, end) = span.unwrap_or((0, 0));
    if eot.is_none() {
        v["start_ms"] = start.into();
        v["end_ms"] = end.into();
        v["kind"] = json!(if track.is_some() || !visits.is_empty() {
            "itc"
        } else {
            "dpu"
        });
    }
    let anchor = r
        .station
        .as_ref()
        .map(|s| s.head_ms)
        // an EOT joined early: its closest approach did not fit this train (not shown either)
        .or(eot.and_then(|e| e.closest.filter(|_| !r.eot_early).map(|c| c.0)))
        .unwrap_or(start);
    v["span"] = json!({"start_ms": start, "end_ms": end});
    v["anchor_ms"] = anchor.into();
    v["sources"] = json!(sources);
    v["parts"] = json!(keys);
    v["notes"] = json!(notes);
    v
}

// ---------------------------------------------------------------- line import

/// Read a TSV of line data: columns `railroad`, `line`, `rising`, `falling`, `first_signal`
/// (rising or falling: the direction signal 1 governs), optional `equations` (`back=ahead`,
/// `;`-separated), `status` (confirmed or inferred), `evidence`. `#` lines are skipped.
pub fn parse_lines(tsv: &str) -> Result<Vec<(Line, Option<String>)>> {
    let mut rows = tsv
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
    let Some(head) = rows.next() else {
        bail!("empty file")
    };
    let cols: Vec<&str> = head.split('\t').map(str::trim).collect();
    let col = |n: &str| cols.iter().position(|c| *c == n);
    let (Some(cr), Some(cl), Some(cu), Some(cd), Some(cs)) = (
        col("railroad"),
        col("line"),
        col("rising"),
        col("falling"),
        col("first_signal"),
    ) else {
        bail!("columns railroad, line, rising, falling and first_signal are needed")
    };
    let mut out = Vec::new();
    for (n, row) in rows.enumerate() {
        let f: Vec<&str> = row.split('\t').map(str::trim).collect();
        let get = |c: Option<usize>| c.and_then(|c| f.get(c)).copied().unwrap_or("");
        let err = |m: &str| anyhow::anyhow!("row {}: {m}", n + 1);
        let equations = get(col("equations"))
            .split(';')
            .filter(|s| !s.trim().is_empty())
            .map(|s| {
                let (a, b) = s
                    .split_once('=')
                    .ok_or_else(|| err("equation back=ahead"))?;
                Ok((a.trim().parse::<f64>()?, b.trim().parse::<f64>()?))
            })
            .collect::<Result<Vec<_>>>()?;
        let status = match get(col("status")) {
            "" | "inferred" => "inferred",
            "confirmed" => "confirmed",
            s => return Err(err(&format!("status {s:?}: confirmed or inferred"))),
        };
        out.push((
            Line {
                railroad: get(Some(cr)).parse().map_err(|_| err("railroad"))?,
                line: get(Some(cl)).parse().map_err(|_| err("line"))?,
                rising: get(Some(cu)).to_string(),
                falling: get(Some(cd)).to_string(),
                first_signal_rising: match get(Some(cs)) {
                    "rising" => true,
                    "falling" => false,
                    _ => return Err(err("first_signal: rising or falling")),
                },
                equations,
                status: status.into(),
                ..Default::default()
            },
            Some(get(col("evidence")).to_string()).filter(|s| !s.is_empty()),
        ));
    }
    Ok(out)
}

/// Read a `signal_directions` cell: `signal=direction` with `;` between them, for example
/// `2=falling;4=rising` (signals from 1, as on the pages).
pub fn parse_signal_directions(s: &str) -> Result<SignalDirections> {
    let mut out = SignalDirections::new();
    for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (n, d) = part
            .split_once('=')
            .with_context(|| format!("{part:?}: signal=direction, for example 2=falling"))?;
        let n: usize = n
            .trim()
            .parse()
            .ok()
            .filter(|n| (1..=crate::itc::MAX_SIGNALS).contains(n))
            .with_context(|| {
                format!(
                    "{part:?}: the signal is a number from 1 to {}",
                    crate::itc::MAX_SIGNALS
                )
            })?;
        let rising = match d.trim() {
            "rising" => true,
            "falling" => false,
            _ => bail!("{part:?}: rising or falling"),
        };
        if out.insert(n - 1, rising).is_some() {
            bail!("signal {n} is there more than once");
        }
    }
    Ok(out)
}

/// The cell of these directions (inverse of [`parse_signal_directions`]).
pub fn signal_directions_text(d: &SignalDirections) -> String {
    let v: Vec<String> = d
        .iter()
        .map(|(i, up)| format!("{}={}", i + 1, way(*up)))
        .collect();
    v.join(";")
}

/// The line data of the train records changed: the model loop, or the next start, builds them all again.
pub fn line_data_changed(tx: &rusqlite::Connection) -> Result<()> {
    tx.execute("DELETE FROM train_model WHERE key = 'version'", [])?;
    // a rebuild that is running now has read the old line data (see `line_imports`)
    tx.execute(
        "INSERT INTO train_model (key, value) VALUES ('line_imports', 1)
         ON CONFLICT (key) DO UPDATE SET value = value + 1",
        [],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- storage

/// One line of [`Db::line_geometry`]. `states`: the waysides' current states by WIU.
fn one_line(inp: &Inputs, s: &StationOnLine, states: &HashMap<String, Value>) -> Value {
    let l = &inp.lines[s.line];
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let mut ws: Vec<(f64, Value)> = inp
        .waysides
        .iter()
        .filter(|w| w.railroad == l.railroad && w.line == l.line)
        .filter_map(|w| {
            let mp = w.milepost?;
            let facing = |i: usize| way(l.signal_rising(&w.wiu, i));
            let st = states.get(&w.wiu).cloned().unwrap_or(Value::Null);
            let devs: Vec<&Value> = st["devices"].as_array().into_iter().flatten().collect();
            let mut signals: Vec<Value> = devs
                .iter()
                .filter(|d| d["device"] == "signal")
                .enumerate()
                .map(|(i, d)| {
                    json!({"n": i + 1, "facing": facing(i), "code": d["code"],
                            "aspect": d["aspect"], "c": d["c"]})
                })
                .collect();
            // not heard yet: as many signals as the imported layout says, without codes
            if signals.is_empty() {
                let n = st["layout_override"]["signals"]
                    .as_u64()
                    .or(st["layout"]["signals"].as_u64())
                    .unwrap_or(0) as usize;
                signals = (0..n)
                    .map(|i| json!({"n": i + 1, "facing": facing(i), "code": null, "aspect": null}))
                    .collect();
            }
            let switches: Vec<Value> = devs
                .iter()
                .filter(|d| d["device"] == "switch")
                .enumerate()
                .map(|(i, d)| json!({"n": i + 1, "state": d["state"], "bits": d["bits"]}))
                .collect();
            let c = l.cont(mp);
            Some((
                c,
                json!({"wiu": w.wiu, "name": w.name, "group": w.group, "milepost": mp,
                        "mp_cont": r2(c), "lat": w.lat, "lon": w.lon, "position_error_m": w.error_m,
                        "signals": signals, "signal_directions": st["signal_directions"],
                        "switches": switches, "status": st["status"],
                        "since_ms": st["since_ms"], "last_ms": st["last_ms"]}),
            ))
        })
        .collect();
    ws.sort_by(|a, b| a.0.total_cmp(&b.0));
    // the most common subdivision of its waysides
    let mut subs: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, w) in &ws {
        let s = states.get(w["wiu"].as_str().unwrap_or(""));
        if let Some(s) = s.and_then(|s| s["subdivision"].as_str()) {
            *subs.entry(s).or_default() += 1;
        }
    }
    subs.remove("");
    let name = subs.into_iter().max_by_key(|x| x.1).map(|x| x.0);
    json!({
        "line": {"railroad": l.railroad, "line": l.line, "name": name, "rising": l.rising, "falling": l.falling,
            "first_signal": way(l.first_signal_rising),
            "equations": l.equations.iter().map(|(b, a)| json!({"back": b, "ahead": a})).collect::<Vec<_>>(),
            "status": l.status},
        "station": {"milepost": r2(l.uncont(s.mp)), "mp_cont": r2(s.mp), "off_m": s.off_m.round()},
        "approach_max_mi": crate::active::APPROACH_MAX_MI,
        "waysides": ws.into_iter().map(|w| w.1).collect::<Vec<_>>(),
    })
}

impl Db {
    /// Import line data (see [`parse_lines`]). Returns the number of lines.
    pub fn import_lines(&mut self, tsv: &str, now_ms: i64) -> Result<usize> {
        let rows = parse_lines(tsv)?;
        let tx = self.conn.transaction()?;
        for (l, ev) in &rows {
            let eq: Vec<String> = l
                .equations
                .iter()
                .map(|(a, b)| format!("{a}={b}"))
                .collect();
            tx.execute(
                "INSERT OR REPLACE INTO itc_lines (railroad, line, rising, falling, first_signal, equations,
                   status, evidence, imported_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    l.railroad,
                    l.line,
                    l.rising,
                    l.falling,
                    way(l.first_signal_rising),
                    eq.join(";"),
                    l.status,
                    ev,
                    now_ms
                ],
            )?;
        }
        line_data_changed(&tx)?;
        tx.commit()?;
        Ok(rows.len())
    }

    /// Waysides with their line and position, as the model uses them.
    pub fn model_waysides(&self) -> Result<Vec<Wayside>> {
        let mut st = self.conn.prepare(
            "SELECT wiu, railroad, line, grp, name, milepost, lat, lon, position_error_m, layout FROM sites_used",
        )?;
        let v = st
            .query_map([], |r| {
                Ok(Wayside {
                    wiu: r.get(0)?,
                    railroad: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    line: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    group: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    name: r.get(4)?,
                    milepost: r.get(5)?,
                    lat: r.get(6)?,
                    lon: r.get(7)?,
                    error_m: r.get(8)?,
                    switches: r
                        .get::<_, Option<String>>(9)?
                        .and_then(|l| l.split(',').next()?.trim().parse().ok()),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// For /api/config: the station's line (the nearest one, with its direction names and the
    /// station's milepost on it) and every imported line; those that the station is on (see
    /// [`station_on_lines`]) with the station's milepost too.
    pub fn line_info(&self, station: Option<(f64, f64)>) -> Result<(Value, Value)> {
        let inp = Inputs {
            lines: self.itc_lines()?,
            waysides: self.model_waysides()?,
            station,
            ..Default::default()
        };
        let sts = station_on_lines(&inp);
        let desc = |li: usize| {
            let l = &inp.lines[li];
            let mut v = json!({"railroad": l.railroad, "line": l.line, "rising": l.rising,
                "falling": l.falling, "status": l.status});
            if let Some(s) = sts.iter().find(|s| s.line == li) {
                v["station_milepost"] = json!((s.mp * 100.0).round() / 100.0);
                v["station_off_m"] = json!(s.off_m.round());
            }
            v
        };
        Ok((
            sts.first().map_or(Value::Null, |s| desc(s.line)),
            Value::Array((0..inp.lines.len()).map(desc).collect()),
        ))
    }

    /// A7 (`GET /api/itc/line`): the station's line for the line diagram, the map and the
    /// Waysides lanes. Its waysides with a milepost in milepost order (continuous), each with
    /// its signals' facing ([`Line::signal_rising`], as the wayside tracks use it) and current codes,
    /// its switches, position and when it was heard; the station milepost; the milepost equations. Only imported line
    /// data (`itc_lines`, waysides import): without it, `line` is null and `reason` says why.
    /// `more`: the same for each other line that the station is on, the nearest first.
    pub fn line_geometry(&self, station: Option<(f64, f64)>) -> Result<Value> {
        let inp = Inputs {
            lines: self.itc_lines()?,
            waysides: self.model_waysides()?,
            station,
            ..Default::default()
        };
        let none = |why: &str| json!({"line": null, "reason": why, "waysides": [], "more": []});
        if inp.lines.is_empty() {
            return Ok(none("no_line_data"));
        }
        if station.is_none() {
            return Ok(none("no_station"));
        }
        let sts = station_on_lines(&inp);
        let Some((first, more)) = sts.split_first() else {
            return Ok(none("no_wayside_positions"));
        };
        let states: HashMap<String, Value> = self
            .itc_waysides()?
            .into_iter()
            .filter_map(|w| Some((w["wiu"].as_str()?.to_owned(), w)))
            .collect();
        let mut v = one_line(&inp, first, &states);
        v["more"] = more.iter().map(|s| one_line(&inp, s, &states)).collect();
        Ok(v)
    }

    pub fn itc_lines(&self) -> Result<Vec<Line>> {
        let mut st = self.conn.prepare(
            "SELECT railroad, line, rising, falling, first_signal, equations, status FROM lines_used",
        )?;
        let rows = st.query_map([], |r| {
            let eq: Option<String> = r.get(5)?;
            Ok(Line {
                railroad: r.get(0)?,
                line: r.get(1)?,
                rising: r.get(2)?,
                falling: r.get(3)?,
                first_signal_rising: r.get::<_, String>(4)? == "rising",
                equations: eq
                    .unwrap_or_default()
                    .split(';')
                    .filter_map(|s| {
                        let (a, b) = s.split_once('=')?;
                        Some((a.parse().ok()?, b.parse().ok()?))
                    })
                    .collect(),
                status: r.get(6)?,
                ..Default::default()
            })
        })?;
        let mut lines: Vec<Line> = rows.collect::<rusqlite::Result<_>>()?;
        let mut st = self.conn.prepare(
            "SELECT railroad, line, wiu, signal_directions FROM sites_used
             WHERE signal_directions IS NOT NULL AND railroad IS NOT NULL AND line IS NOT NULL",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (railroad, line, wiu, d) = row?;
            let l = lines
                .iter_mut()
                .find(|l| l.railroad == railroad && l.line == line);
            if let Some(l) = l {
                l.exceptions.insert(wiu, parse_signal_directions(&d)?);
            }
        }
        Ok(lines)
    }

    /// Everything the model needs for the records anchored in [from, to): the data from
    /// `margin` before `from`. An EOT presence or a DPU train that is only partly in that time
    /// is read whole: its start is in the key of its part, which must stay the same.
    pub fn train_inputs(
        &self,
        from: i64,
        to: i64,
        margin: i64,
        gap_ms: i64,
        tracks_m: &[f64],
        station: Option<(f64, f64)>,
    ) -> Result<Inputs> {
        let lo = from - margin;
        let hi = to + margin;
        // EOT presences, each with its bursts, transmitters, speed and closest approach
        let passes = self.whole_presences(lo, hi, gap_ms)?;
        let mut eot = Vec::new();
        for mut t in trains::group(&passes, gap_ms) {
            let (transmitters, doppler, fits, closest) = if t.eot_frames > 0 {
                let pts = self.unit_points(t.unit_addr, t.start_ms, t.end_ms)?;
                t.settle(&pts);
                let a = trains::analyse(&pts, t.kind, tracks_m);
                (
                    serde_json::to_value(&a.transmitters)?,
                    a.doppler(),
                    a.fits,
                    a.closest,
                )
            } else {
                (json!([]), Default::default(), Vec::new(), None)
            };
            eot.push(Eot {
                train: t,
                transmitters,
                doppler,
                fits,
                closest,
            });
        }
        let rows = self.whole_dpu_between(lo, hi, gap_ms)?;
        let mut dpu = dpu::group(&rows, gap_ms);
        dpu.retain(|d| d.start_ms <= hi);
        // visits with their handovers
        let mut visits = Vec::new();
        for v in self.itc_visits(None, Some(lo), Some(hi), 1, 100_000)? {
            visits.push(Visit {
                id: v["id"].as_i64().unwrap_or(0),
                radio_id: v["radio_id"].as_str().unwrap_or("").into(),
                loco: v["loco"].is_object().then(|| {
                    (
                        v["loco"]["railroad"].as_str().unwrap_or("").into(),
                        v["loco"]["number"].as_str().unwrap_or("").into(),
                    )
                }),
                start_ms: v["start_ms"].as_i64().unwrap_or(0),
                end_ms: v["end_ms"].as_i64().unwrap_or(0),
                sightings: v["sightings"].as_i64().unwrap_or(0),
                bases: v["bases"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|b| VisitBase {
                                base_id: b["base_id"].as_str().unwrap_or("").into(),
                                start_ms: b["start_ms"].as_i64().unwrap_or(0),
                                via: b["via"].as_str().unwrap_or("").into(),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
        visits.sort_by_key(|v| v.start_ms);
        let waysides = self.model_waysides()?;
        let change = |r: &rusqlite::Row| {
            let d: String = r.get(2)?;
            let dv: Value = serde_json::from_str(&d).unwrap_or_default();
            Ok(Change {
                wiu: r.get(0)?,
                ts_ms: r.get(1)?,
                signals: dv
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter(|x| x["device"] == "signal")
                            .map(|x| x["code"].as_u64().unwrap_or(0) as u8)
                            .collect()
                    })
                    .unwrap_or_default(),
                prev_ms: r.get(3)?,
                burst_n: r.get(4)?,
                burst_ms: r.get(5)?,
            })
        };
        // each wayside's state when the window opens: its last change before it. A drop is a
        // change from proceed, so without it the first drop of a wayside that was quiet for
        // longer than the margin goes unseen, and the fast update (6 h back) and the full one
        // (36 h back) built different tracks of the same train (Session 9).
        let mut changes = Vec::new();
        {
            let mut before = self.conn.prepare_cached(
                "SELECT wiu, ts_ms, devices, prev_ms, burst_n, burst_ms FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms < ?2
                 ORDER BY ts_ms DESC, id DESC LIMIT 1",
            )?;
            for w in &waysides {
                if let Some(c) = before.query_row(params![w.wiu, lo], change).optional()? {
                    changes.push(c);
                }
            }
        }
        let mut st = self.conn.prepare(
            "SELECT wiu, ts_ms, devices, prev_ms, burst_n, burst_ms FROM itc_wayside_changes
             WHERE ts_ms BETWEEN ?1 AND ?2 ORDER BY ts_ms, id",
        )?;
        changes.extend(
            st.query_map(params![lo, hi], change)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
        let bases = self
            .itc_bases()?
            .into_iter()
            .map(|b| Base {
                id: b.base_id,
                lat: b.lat,
                lon: b.lon,
            })
            .collect();
        Ok(Inputs {
            eot,
            dpu,
            visits,
            waysides,
            changes,
            bases,
            lines: self.itc_lines()?,
            station,
        })
    }

    /// Whether the stored records were made by this model version from the visits that are there
    /// now (else [`rebuild_all`] has work to do).
    pub fn train_model_current(&self) -> Result<bool> {
        Ok(self.train_model_value("version")? == Some(MODEL_VERSION)
            && self.train_model_value("rebuild_from")?.is_none())
    }

    fn train_model_value(&self, key: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM train_model WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// The earliest time with stored data the model reads.
    pub fn train_data_start(&self) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MIN(t) FROM (SELECT MIN(start_ms) AS t FROM passes UNION ALL
               SELECT MIN(ts_ms) FROM itc_wayside_changes UNION ALL SELECT MIN(start_ms) FROM itc_visits
               UNION ALL SELECT MIN(ts_ms) FROM dpu_messages)",
            [],
            |r| r.get(0),
        )?)
    }

    /// [`Db::store_records`] for tests, without `follow`.
    #[cfg(test)]
    pub fn store_train_records(&mut self, from: i64, to: i64, recs: &[Value]) -> Result<usize> {
        self.store_records(from, to, recs, false)
    }

    /// Replace the records anchored in [from, to) with `recs` (those anchored outside are
    /// dropped). A record keeps the id of an old one that shares a part. With `follow`, a record
    /// anchored before the window that a new one continues (see [`continues`]) gets its new state
    /// too: a train that stays longer than the window.
    fn store_records(&mut self, from: i64, to: i64, recs: &[Value], follow: bool) -> Result<usize> {
        let tx = self.conn.transaction()?;
        // (id, keys, anchor, start, end) of the window's rows
        type OldRow = (i64, String, i64, i64, i64);
        let old: Vec<OldRow> = {
            let mut st = tx.prepare(
                "SELECT id, keys, anchor_ms, start_ms, end_ms FROM train_records
                 WHERE anchor_ms >= ?1 AND anchor_ms < ?2",
            )?;
            let r = st.query_map(params![from, to], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            r.collect::<rusqlite::Result<_>>()?
        };
        // a new record gets an id never used before (SQLite would hand out the id of a
        // deleted last row again, and an old link would then open another train)
        let mut next_id: i64 = tx.query_row(
            "SELECT MAX(COALESCE((SELECT MAX(id) FROM train_records), 0),
                        COALESCE((SELECT MAX(id) FROM train_records_retired), 0)) + 1",
            [],
            |r| r.get(0),
        )?;
        let mut by_key: HashMap<String, i64> = HashMap::new();
        for (id, keys, ..) in &old {
            for k in keys.split(' ') {
                by_key.insert(k.to_string(), *id);
            }
        }
        tx.execute(
            "DELETE FROM train_records WHERE anchor_ms >= ?1 AND anchor_ms < ?2",
            params![from, to],
        )?;
        let mut stored = parts_near(&tx, recs)?;
        let mut used: HashSet<i64> = HashSet::new();
        let mut n = 0;
        for r in recs {
            let anchor = r["anchor_ms"].as_i64().unwrap_or(0);
            if anchor >= to {
                continue;
            }
            let keys: Vec<&str> = r["parts"]
                .as_array()
                .map(|a| a.iter().filter_map(|k| k.as_str()).collect())
                .unwrap_or_default();
            let id = keys
                .iter()
                .filter_map(|k| by_key.get(*k))
                .find(|id| !used.contains(*id))
                .copied();
            // the key of a part already stored outside this window: same record, keep it there
            let elsewhere = keys.iter().any(|k| stored.contains(*k));
            #[cfg(test)]
            assert_eq!(
                elsewhere,
                tests::stored_by_scan(&tx, &keys),
                "the records near the window against all of them: {keys:?}"
            );
            let id = match id {
                // (its anchor can move to before the window, such as back to the start of a long
                // presence: the record stays)
                Some(id) if anchor >= from || !elsewhere => Some(id),
                None if elsewhere && follow => match continues(&tx, from, &keys, r)? {
                    Some(id) => Some(id),
                    None => continue,
                },
                None if elsewhere || anchor < from => continue,
                None => None,
                Some(_) => continue,
            };
            let id = id.unwrap_or_else(|| {
                next_id += 1;
                next_id - 1
            });
            put_record(&tx, id, &keys, r)?;
            used.insert(id);
            stored.extend(keys.iter().map(|k| k.to_string()));
            n += 1;
        }
        // ids of the window that no record kept: remembered for old links (`lookup`)
        for (id, keys, anchor, start, end) in &old {
            if !used.contains(id) {
                tx.execute(
                    "INSERT OR REPLACE INTO train_records_retired (id, anchor_ms, start_ms, end_ms, keys)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, anchor, start, end, keys],
                )?;
            }
        }
        for id in &used {
            tx.execute("DELETE FROM train_records_retired WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// How often line data was imported, ever.
    pub fn line_imports(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE((SELECT value FROM train_model WHERE key = 'line_imports'), 0)",
            [],
            |r| r.get(0),
        )?)
    }

    /// The records are of this model version, and of the line data as it was after `imports`
    /// imports ([`Db::line_imports`]). After a newer import they are not: nothing changes.
    pub fn set_train_model_current(&mut self, imports: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO train_model (key, value) SELECT 'version', ?1
             WHERE COALESCE((SELECT value FROM train_model WHERE key = 'line_imports'), 0) = ?2",
            [MODEL_VERSION, imports],
        )?;
        tx.execute("DELETE FROM train_model WHERE key = 'rebuild_from'", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Delete the records anchored at `from` or later, before they are built again.
    pub fn clear_train_records(&mut self, from: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        // kept as retired, so links to them still find their train after the rebuild
        tx.execute(
            "INSERT OR REPLACE INTO train_records_retired (id, anchor_ms, start_ms, end_ms, keys)
             SELECT id, anchor_ms, start_ms, end_ms, keys FROM train_records WHERE anchor_ms >= ?1",
            [from],
        )?;
        tx.execute("DELETE FROM train_records WHERE anchor_ms >= ?1", [from])?;
        tx.commit()?;
        Ok(())
    }

    /// The time from which the records can be built again, when older ones cannot: the ITC history
    /// (signal changes, locomotive visits) is kept for a shorter time than the records, so a
    /// record with ITC parts from before that would lose them. `itc_from` = the retention's
    /// cutoff now; what was deleted before (a shorter retention, a new ITC model) counts too.
    /// None: every record can be built again.
    pub fn train_rebuild_from(&self, itc_from: i64) -> Result<Option<i64>> {
        let gone = itc_from.max(self.itc_history_from()?);
        if gone == i64::MIN {
            return Ok(None);
        }
        // the first day has only a part of its data: a train may have started before it
        let from = gone.saturating_add(DAY_MS);
        let lost: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM train_records WHERE anchor_ms < ?1
               AND (' ' || keys LIKE '% track:%' OR ' ' || keys LIKE '% visit:%'))",
            [from],
            |r| r.get(0),
        )?;
        Ok(lost.then_some(from))
    }

    /// How many records end after `since`.
    pub fn train_records_count(&self, since: i64) -> Result<i64> {
        let sql = "SELECT COUNT(*) FROM train_records WHERE end_ms >= ?1";
        Ok(self.conn.query_row(sql, [since], |r| r.get(0))?)
    }

    /// Records that end after `since`, newest first.
    pub fn train_records(&self, since: i64, limit: i64) -> Result<Vec<Value>> {
        let mut st = self.conn.prepare(
            "SELECT record FROM train_records WHERE end_ms >= ?1 ORDER BY end_ms DESC LIMIT ?2",
        )?;
        let r = st.query_map(params![since, limit], |r| r.get::<_, String>(0))?;
        Ok(
            r.filter_map(|s| s.ok().and_then(|s| serde_json::from_str(&s).ok()))
                .collect(),
        )
    }

    /// The record holding a part (`eot:{unit}:{start_ms}`, `dpu:{id}`, `visit:{id}`, ...), else
    /// (with `t`) the record whose anchor is nearest that time: (id, anchor_ms).
    /// The record holding a part, else the one that holds the train of an id that went away
    /// (`id`), else the one nearest a time.
    pub fn train_record_lookup(
        &self,
        part: Option<&str>,
        id: Option<i64>,
        t: Option<i64>,
    ) -> Result<Option<(i64, i64)>> {
        if let Some(hit) = part
            .map(|p| self.record_with_part(p))
            .transpose()?
            .flatten()
        {
            return Ok(Some(hit));
        }
        if let Some(id) = id {
            let now: Option<i64> = self
                .conn
                .query_row(
                    "SELECT anchor_ms FROM train_records WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(a) = now {
                return Ok(Some((id, a)));
            }
            if let Some(hit) = self.retired_record_now(id)? {
                return Ok(Some(hit));
            }
        }
        let Some(t) = t else { return Ok(None) };
        Ok(self
            .conn
            .query_row(
                "SELECT id, anchor_ms FROM train_records ORDER BY abs(anchor_ms - ?1) LIMIT 1",
                [t],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    fn record_with_part(&self, p: &str) -> Result<Option<(i64, i64)>> {
        if p.is_empty()
            || !p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ":-_".contains(c))
        {
            return Ok(None);
        }
        let pat = format!("% {} %", p.replace('_', "\\_"));
        let hit = self
            .conn
            .query_row(
                "SELECT id, anchor_ms FROM train_records WHERE ' ' || keys || ' ' LIKE ?1 ESCAPE '\\' LIMIT 1",
                [pat],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match hit {
            Some(h) => Ok(Some(h)),
            None => self.record_around_part(p),
        }
    }

    /// The record of the EOT presence or DPU train that a part with another start belongs to:
    /// in 0.30.0 and older, the start of a long one moved with the time that the model read, and
    /// `eot:UNIT:START` and `dpu:ID` hold it.
    fn record_around_part(&self, p: &str) -> Result<Option<(i64, i64)>> {
        let f: Vec<&str> = p.split(':').collect();
        let row = |r: &rusqlite::Row| Ok((r.get(0)?, r.get(1)?));
        Ok(match f[..] {
            ["eot", unit, start] => {
                let (Ok(unit), Ok(at)) = (unit.parse::<i64>(), start.parse::<i64>()) else {
                    return Ok(None);
                };
                self.conn
                    .query_row(
                        "SELECT id, anchor_ms FROM train_records
                         WHERE end_ms >= ?2 AND start_ms <= ?2 AND ' ' || keys LIKE '% eot:' || ?1 || ':%'
                           AND json_extract(record, '$.eot.start_ms') <= ?2
                           AND json_extract(record, '$.eot.end_ms') >= ?2 LIMIT 1",
                        params![unit, at],
                        row,
                    )
                    .optional()?
            }
            ["dpu", id] => {
                let Ok(id) = id.parse::<i64>() else {
                    return Ok(None);
                };
                self.conn
                    .query_row(
                        "SELECT t.id, t.anchor_ms FROM dpu_messages m JOIN train_records t
                           ON t.end_ms >= m.ts_ms AND t.start_ms <= m.ts_ms
                         WHERE m.id = ?1 AND ' ' || t.keys LIKE '% dpu:%'
                           AND json_extract(t.record, '$.dpu.train_key') = m.train_key
                           AND json_extract(t.record, '$.dpu.freq_hz') = m.freq_hz
                           AND json_extract(t.record, '$.dpu.start_ms') <= m.ts_ms
                           AND json_extract(t.record, '$.dpu.end_ms') >= m.ts_ms LIMIT 1",
                        [id],
                        row,
                    )
                    .optional()?
            }
            _ => None,
        })
    }

    /// The record that holds the train of a retired id now: one that shares a part with it,
    /// else (a wayside track whose first passage changed, so its key did) a track on the
    /// same line in the same direction whose span overlaps the old one, nearest its anchor.
    fn retired_record_now(&self, id: i64) -> Result<Option<(i64, i64)>> {
        let old: Option<(String, i64, i64, i64)> = self
            .conn
            .query_row(
                "SELECT keys, anchor_ms, start_ms, end_ms FROM train_records_retired WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((keys, anchor, start, end)) = old else {
            return Ok(None);
        };
        for k in keys.split(' ') {
            if let Some(hit) = self.record_with_part(k)? {
                return Ok(Some(hit));
            }
        }
        for k in keys.split(' ').filter(|k| k.starts_with("track:")) {
            // track:RR-LINE:DIR:WIU:MS -> the prefix of the same line and direction
            let prefix: Vec<&str> = k.splitn(4, ':').take(3).collect();
            if prefix.len() < 3 {
                continue;
            }
            let pat = format!("% {}:%", prefix.join(":"));
            let hit = self
                .conn
                .query_row(
                    "SELECT id, anchor_ms FROM train_records
                     WHERE ' ' || keys LIKE ?1 AND start_ms <= ?3 AND end_ms >= ?2
                     ORDER BY abs(anchor_ms - ?4) LIMIT 1",
                    params![pat, start, end, anchor],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if hit.is_some() {
                return Ok(hit);
            }
        }
        Ok(None)
    }

    pub fn train_record(&self, id: i64) -> Result<Option<Value>> {
        let s: Option<String> = self
            .conn
            .query_row(
                "SELECT record FROM train_records WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn prune_train_records(&mut self, cutoff_ms: i64) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM train_records_retired WHERE end_ms < ?1",
            [cutoff_ms],
        )?;
        Ok(self
            .conn
            .execute("DELETE FROM train_records WHERE end_ms < ?1", [cutoff_ms])?)
    }
}

/// The ITC visits from `itc_from` on get new ids: note from which anchor on the records must be
/// built again. Everything from before it is still stored, so this is a day earlier, or more: a
/// record that comes near that time, however long it is, is built again too.
/// In whole days, as [`rebuild_all`] builds them: the same data then makes the same records.
pub fn rebuild_later(tx: &rusqlite::Connection, itc_from: i64) -> Result<()> {
    let near = itc_from.saturating_sub(PART_SLACK_MS);
    tx.execute(
        "INSERT INTO train_model (key, value)
         SELECT 'rebuild_from', MIN(anchor_ms, ?1) / ?2 * ?2 FROM
           (SELECT MIN(anchor_ms) AS anchor_ms FROM train_records WHERE end_ms >= ?1) WHERE anchor_ms IS NOT NULL
         ON CONFLICT (key) DO UPDATE SET value = MIN(value, excluded.value)",
        [near, DAY_MS],
    )?;
    Ok(())
}

/// Write one record under `id`.
fn put_record(c: &rusqlite::Connection, id: i64, keys: &[&str], r: &Value) -> Result<()> {
    let anchor = r["anchor_ms"].as_i64().unwrap_or(0);
    let mut rec = r.clone();
    rec["id"] = id.into();
    c.prepare_cached(
        "INSERT OR REPLACE INTO train_records (id, anchor_ms, start_ms, end_ms, keys, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        id,
        anchor,
        r["span"]["start_ms"].as_i64().unwrap_or(anchor),
        r["span"]["end_ms"].as_i64().unwrap_or(anchor),
        keys.join(" "),
        rec.to_string()
    ])?;
    Ok(())
}

/// The stored record anchored before `from` that `r` continues: `r` has all of its parts and
/// ends later. Its id; none when the parts are in more than one record.
fn continues(c: &rusqlite::Connection, from: i64, keys: &[&str], r: &Value) -> Result<Option<i64>> {
    let (Some(start), Some(end)) = (r["span"]["start_ms"].as_i64(), r["span"]["end_ms"].as_i64())
    else {
        return Ok(None);
    };
    // it still goes on in the window (an older record has all it will get)
    if end < from {
        return Ok(None);
    }
    let mut st = c.prepare_cached(
        "SELECT id, keys, end_ms FROM train_records WHERE anchor_ms < ?1 AND end_ms >= ?2 AND start_ms <= ?3",
    )?;
    let mut rows = st.query(params![from, start, end])?;
    let mut found = None;
    while let Some(row) = rows.next()? {
        let old = row.get_ref(1)?.as_str()?;
        if !old.split(' ').any(|k| keys.contains(&k)) {
            continue;
        }
        if found.is_some()
            || row.get::<_, i64>(2)? >= end
            || !old.split(' ').all(|k| keys.contains(&k))
        {
            return Ok(None);
        }
        found = Some(row.get(0)?);
    }
    Ok(found)
}

/// How far a part can lie outside the span of the record that has it: a fragment (a visit up to
/// [`FRAGMENT_GAP_MS`] from its train) does not widen the span. A day is more than enough.
const PART_SLACK_MS: i64 = DAY_MS;

/// The parts of the stored records that can share one with `recs`. A part has one place in time,
/// inside the span of each record that has it (give or take [`PART_SLACK_MS`]), so a stored record
/// with the same part overlaps the time of the new ones, however long the part is.
fn parts_near(c: &rusqlite::Connection, recs: &[Value]) -> Result<HashSet<String>> {
    let mut near: Option<(i64, i64)> = None;
    for r in recs {
        let anchor = r["anchor_ms"].as_i64().unwrap_or(0);
        let fragments = r["fragments"].as_array().into_iter().flatten();
        for x in std::iter::once(&r["span"]).chain(fragments) {
            let a = x["start_ms"].as_i64().unwrap_or(anchor);
            let b = x["end_ms"].as_i64().unwrap_or(anchor);
            near = Some(near.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))));
        }
    }
    let Some((lo, hi)) = near else {
        return Ok(HashSet::new());
    };
    let mut st =
        c.prepare_cached("SELECT keys FROM train_records WHERE end_ms >= ?1 AND start_ms <= ?2")?;
    let mut rows = st.query(params![
        lo.saturating_sub(PART_SLACK_MS),
        hi.saturating_add(PART_SLACK_MS)
    ])?;
    let mut out = HashSet::new();
    while let Some(r) = rows.next()? {
        out.extend(r.get_ref(0)?.as_str()?.split(' ').map(str::to_owned));
    }
    Ok(out)
}

/// The database as the updates use it: a job on the records reads for some time, and stores
/// for a much shorter time.
pub trait Store {
    /// The learned routes of the lines without imported data.
    fn routes(&self) -> Arc<Vec<Arc<Route>>> {
        Arc::default()
    }
    fn read<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T>;
    fn write<T>(&self, f: impl FnOnce(&mut Db) -> Result<T>) -> Result<T>;
}

#[cfg(test)]
impl Store for std::sync::Mutex<Db> {
    fn read<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        f(&self.lock().unwrap())
    }
    fn write<T>(&self, f: impl FnOnce(&mut Db) -> Result<T>) -> Result<T> {
        f(&mut self.lock().unwrap())
    }
}

/// Build the records anchored in [from, to) and store them.
pub fn rebuild(
    db: &impl Store,
    from: i64,
    to: i64,
    gap_ms: i64,
    tracks_m: &[f64],
    station: Option<(f64, f64)>,
) -> Result<usize> {
    rebuild_window(db, from, to, FULL_MARGIN_MS, gap_ms, tracks_m, station)
}

/// Build every record again from the stored data, a day at a time (a new model version, new line
/// data). Records whose ITC data is no longer stored stay as they are, see
/// [`Db::train_rebuild_from`], and after a new ITC model alone those before [`rebuild_later`].
/// Returns how many were built and how many were kept. Line data imported meanwhile is not in all
/// of them: then they are not marked as current.
pub fn rebuild_all(
    db: &impl Store,
    now: i64,
    itc_from: i64,
    gap_ms: i64,
    tracks_m: &[f64],
    station: Option<(f64, f64)>,
) -> Result<(usize, usize)> {
    let (mut from, kept, imports) = db.write(|db| {
        let start = db.train_data_start()?.unwrap_or(now) / DAY_MS * DAY_MS;
        let mut keep = db.train_rebuild_from(itc_from)?;
        if db.train_model_value("version")? == Some(MODEL_VERSION) {
            keep = keep.max(db.train_model_value("rebuild_from")?);
        }
        db.clear_train_records(keep.unwrap_or(i64::MIN))?;
        let kept: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM train_records", [], |r| r.get(0))?;
        let from = keep.map_or(start, |k| k.max(start));
        Ok((from, kept as usize, db.line_imports()?))
    })?;
    let mut n = 0;
    while from < now + AHEAD_MS {
        let to = (from + DAY_MS).min(now + AHEAD_MS);
        n += rebuild(db, from, to, gap_ms, tracks_m, station)?;
        from = to;
    }
    db.write(|db| db.set_train_model_current(imports))?;
    Ok((n, kept))
}

/// The two ways the hub keeps the records current (`train_model_loop` in main.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// The last day, every few minutes.
    Full,
    /// The open records, within seconds of new evidence (A4).
    Fast,
}

/// The fast update rebuilds the records anchored from this long ago...
pub const FAST_WINDOW_MS: i64 = 3 * 3_600_000;
/// ...reading this much data before and after that window.
pub const FAST_MARGIN_MS: i64 = 3 * 3_600_000;
pub const FULL_WINDOW_MS: i64 = 24 * 3_600_000;
pub const FULL_MARGIN_MS: i64 = 12 * 3_600_000;
/// Both windows end this far after `now`.
pub const AHEAD_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

impl Update {
    /// (from, to, margin) of the update at `now`.
    pub fn window(self, now: i64) -> (i64, i64, i64) {
        match self {
            Update::Full => (now - FULL_WINDOW_MS, now + AHEAD_MS, FULL_MARGIN_MS),
            Update::Fast => (now - FAST_WINDOW_MS, now + AHEAD_MS, FAST_MARGIN_MS),
        }
    }
}

/// Run one update at `now`; returns the records stored.
pub fn update(
    db: &impl Store,
    how: Update,
    now: i64,
    gap_ms: i64,
    tracks_m: &[f64],
    station: Option<(f64, f64)>,
) -> Result<usize> {
    let (from, to, margin) = how.window(now);
    rebuild_window(db, from, to, margin, gap_ms, tracks_m, station)
}

/// As [`rebuild`], reading the data `margin` before and after the window (12 h for the full
/// builds; the fast update of the open records reads less).
pub fn rebuild_window(
    db: &impl Store,
    from: i64,
    to: i64,
    margin: i64,
    gap_ms: i64,
    tracks_m: &[f64],
    station: Option<(f64, f64)>,
) -> Result<usize> {
    let mut inp = db.read(|db| db.train_inputs(from, to, margin, gap_ms, tracks_m, station))?;
    inp.add_routes(&db.routes());
    let recs = build(&inp);
    db.write(|db| db.store_records(from, to, &recs, margin == FULL_MARGIN_MS))
}

#[cfg(test)]
pub(crate) mod tests;
