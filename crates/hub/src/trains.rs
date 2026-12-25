//! Trains: an EOT unit's (or a HOT-only unit's) presence near the station, built from its passes,
//! with the transmitters heard under its address and a Doppler speed estimate.
//!
//! Observations this is built on (one main-line site, 2026-12):
//! - A unit is often in range for hours: passes separated by a few minutes belong together.
//! - A locomotive may poll an EOT that is out of range for hours: HOT frames only ("polling").
//! - Many EOT frames are copies from a repeater on the ground (75% there). The bit after the
//!   frame tells which. The train sends a message, then the repeater sends it again on its own
//!   carrier, 200-300 Hz away. A repeater does not move, so its copies have no Doppler shift and
//!   an even level: only frames from the train itself show its speed and closest approach.
//!   (0.11.0 to 0.26.0 took the step between the two for a carrier that settles after key-up,
//!   and measured the speed almost only on the copies.)
//! - Reflections disturb the carrier of a moving train: such frames are up to 40 Hz off. fredd
//!   marks them with a low `freq_quality`, and the speed does not use them.
//! - Carrier offsets drift slowly (tens of Hz per hour), even for stopped units, so the speed
//!   fit includes a linear drift term and looks only at the minutes around closest approach.

use crate::db::{Pass, Point};
use serde::Serialize;

/// Hz per (m/s) of radial speed at the EOT frequency.
const HZ_PER_MS: f64 = 457_937_500.0 / 299_792_458.0;
/// Frames closer together than this form one burst.
const BURST_GAP_MS: i64 = 5_000;
/// Frames with a less even carrier than this (`freq_quality`) were disturbed by reflections, and
/// their offset can be tens of Hz wrong. In 3,847 recordings this holds for about 1 in 7 direct
/// frames of moving trains and almost none of stopped trains.
const MIN_FREQ_QUALITY: f64 = 0.85;
/// Whether the Doppler speed is shown. It stays hidden (reported as [`NoSpeed::NotProven`], and
/// kept as `doppler_trial`) until at least 10 trains agree with the wayside speed within 10 mph.
const SPEED_PROVEN: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// EOT heard, moving for at least part of the time.
    Train,
    /// EOT heard, (almost) never moving: parked train or a unit not on a train.
    Idle,
    /// Only HOT commands to this address: a locomotive asking an EOT that is not heard.
    Polling,
}

#[derive(Debug, Clone, Serialize)]
pub struct Train {
    pub unit_addr: i64,
    pub kind: Kind,
    pub start_ms: i64,
    pub end_ms: i64,
    pub pass_ids: Vec<i64>,
    pub eot_frames: i64,
    pub hot_frames: i64,
    pub moving_frames: i64,
    pub min_pressure: Option<i64>,
    pub max_pressure: Option<i64>,
    pub last_pressure: Option<i64>,
}

/// Messages with motion this far apart, with no message without motion between them, are a movement.
const MOVE_MIN_MS: i64 = 30_000;
/// Over a longer silence, two messages are not one movement.
const MOVE_GAP_MS: i64 = 600_000;

impl Train {
    /// An idle unit that moved is a train, however long it stood after or before: a long stop must
    /// not take away its place and direction. Single messages with motion (a jolt, a wrong bit) are
    /// no movement. `pts`: the unit's frames, oldest first.
    pub fn settle(&mut self, pts: &[Point]) {
        if self.kind != Kind::Idle || self.moving_frames == 0 {
            return;
        }
        let (mut first, mut last) = (None, 0);
        for p in pts.iter().filter(|p| !p.hot) {
            if !p.motion {
                first = None;
                continue;
            }
            let start = first.filter(|_| p.ts_ms - last <= MOVE_GAP_MS);
            let start = start.unwrap_or(p.ts_ms);
            if p.ts_ms - start >= MOVE_MIN_MS {
                self.kind = Kind::Train;
                return;
            }
            (first, last) = (Some(start), p.ts_ms);
        }
    }
}

/// Merge passes (oldest first) of each unit whose gaps are shorter than `gap_ms`.
pub fn group(passes: &[Pass], gap_ms: i64) -> Vec<Train> {
    let mut open: std::collections::HashMap<i64, usize> = Default::default();
    let mut out: Vec<Train> = Vec::new();
    for p in passes {
        let idx = match open.get(&p.unit_addr) {
            Some(&i) if p.start_ms - out[i].end_ms <= gap_ms => i,
            _ => {
                out.push(Train {
                    unit_addr: p.unit_addr,
                    kind: Kind::Polling,
                    start_ms: p.start_ms,
                    end_ms: p.end_ms,
                    pass_ids: Vec::new(),
                    eot_frames: 0,
                    hot_frames: 0,
                    moving_frames: 0,
                    min_pressure: None,
                    max_pressure: None,
                    last_pressure: None,
                });
                open.insert(p.unit_addr, out.len() - 1);
                out.len() - 1
            }
        };
        let t = &mut out[idx];
        t.end_ms = t.end_ms.max(p.end_ms);
        t.pass_ids.push(p.id);
        t.eot_frames += p.frames;
        t.hot_frames += p.hot_frames;
        t.moving_frames += p.moving_frames;
        t.min_pressure = opt_min(t.min_pressure, p.min_pressure);
        t.max_pressure = opt_max(t.max_pressure, p.max_pressure);
        if p.last_pressure.is_some() {
            t.last_pressure = p.last_pressure;
        }
    }
    for t in &mut out {
        t.kind = if t.eot_frames == 0 {
            Kind::Polling
        } else if t.moving_frames * 10 < t.eot_frames {
            Kind::Idle
        } else {
            Kind::Train
        };
    }
    out
}

fn opt_min(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    }
}
fn opt_max(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    }
}

/// Who sent a frame, from the bit after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// The train itself.
    Direct,
    /// A repeater on the ground.
    Repeater,
    /// Not known: a frame from fredd 0.26.0 or older.
    Unknown,
}

impl Via {
    fn of(p: &Point) -> Self {
        match p.repeater {
            Some(false) => Via::Direct,
            Some(true) => Via::Repeater,
            None => Via::Unknown,
        }
    }
}

/// Frames of one sender, close together.
#[derive(Debug, Clone, Serialize)]
pub struct Burst {
    /// Time of the first frame.
    pub ts_ms: i64,
    pub via: Via,
    pub frames: usize,
    /// Median carrier offset, Hz, of the frames that reflections did not disturb.
    pub offset_hz: f64,
    /// Reflections disturbed every frame: the offset is not reliable, and the speed does not use it.
    pub disturbed: bool,
    /// Strongest RF level, dBFS (frames from fredd 0.5.0 on).
    pub rf_dbfs: Option<f64>,
    pub pressure: Option<i64>,
    pub motion: bool,
}

/// EOT frames (oldest first) -> bursts with a carrier offset, oldest first.
pub fn bursts(points: &[Point]) -> Vec<Burst> {
    let mut out: Vec<Burst> = Vec::new();
    for via in [Via::Direct, Via::Repeater, Via::Unknown] {
        let mut groups: Vec<Vec<&Point>> = Vec::new();
        for p in points
            .iter()
            .filter(|p| !p.hot && p.freq_offset_hz.is_some() && Via::of(p) == via)
        {
            match groups.last_mut() {
                Some(b) if p.ts_ms - b[b.len() - 1].ts_ms < BURST_GAP_MS => b.push(p),
                _ => groups.push(vec![p]),
            }
        }
        out.extend(groups.iter().map(|b| {
            let even = |p: &&&Point| p.freq_quality.unwrap_or(1.0) >= MIN_FREQ_QUALITY;
            let disturbed = !b.iter().any(|p| even(&p));
            let good = b.iter().filter(|p| disturbed || even(p));
            Burst {
                ts_ms: b[0].ts_ms,
                via,
                frames: b.len(),
                offset_hz: median(good.filter_map(|p| p.freq_offset_hz).collect()),
                disturbed,
                rf_dbfs: b.iter().filter_map(|p| p.rf_dbfs).reduce(f64::max),
                pressure: b.last().and_then(|p| p.pressure),
                motion: b.iter().any(|p| p.motion),
            }
        }));
    }
    out.sort_by_key(|b| b.ts_ms);
    out
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n == 0 {
        return f64::NAN;
    }
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// The bursts of one sender under a unit's address: the train itself or the repeater.
#[derive(Debug, Clone, Serialize)]
pub struct Transmitter {
    /// The first of the list: the train itself when any frame came directly from it.
    pub main: bool,
    pub via: Via,
    pub bursts: usize,
    pub frames: usize,
    /// Median offset of its bursts.
    pub offset_hz: f64,
    pub frames_per_burst: f64,
    pub min_pressure: Option<i64>,
    pub max_pressure: Option<i64>,
    pub rf_dbfs: Option<f64>,
}

/// The senders heard, the train itself first.
pub fn transmitters(bursts: &[Burst]) -> Vec<Transmitter> {
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let mut out: Vec<Transmitter> = Vec::new();
    for via in [Via::Direct, Via::Repeater, Via::Unknown] {
        let g: Vec<&Burst> = bursts.iter().filter(|b| b.via == via).collect();
        if g.is_empty() {
            continue;
        }
        let frames: usize = g.iter().map(|b| b.frames).sum();
        let rf: Vec<f64> = g.iter().filter_map(|b| b.rf_dbfs).collect();
        out.push(Transmitter {
            main: out.is_empty(),
            via,
            bursts: g.len(),
            frames,
            offset_hz: r1(median(g.iter().map(|b| b.offset_hz).collect())),
            frames_per_burst: r1(frames as f64 / g.len() as f64),
            min_pressure: g.iter().filter_map(|b| b.pressure).min(),
            max_pressure: g.iter().filter_map(|b| b.pressure).max(),
            rf_dbfs: (!rf.is_empty()).then(|| r1(median(rf))),
        });
    }
    out
}

/// The Doppler fit for a train on a track at `track_m` metres.
#[derive(Debug, Clone)]
pub struct Fit {
    pub track_m: f64,
    pub result: Result<Speed, NoSpeed>,
}

/// What the EOT frames of one train say.
pub struct Analysis {
    pub bursts: Vec<Burst>,
    pub transmitters: Vec<Transmitter>,
    /// One fit to the direct frames per track distance; empty unless the unit is a moving train.
    pub fits: Vec<Fit>,
    /// Closest approach: time, method, error in seconds.
    pub closest: Option<(i64, &'static str, f64)>,
    /// The speed for the unknown line ([`any_line`]); `None` unless the unit is a moving train.
    speed: Option<Result<Speed, NoSpeed>>,
}

/// Speed and closest approach from the frames of one train (oldest first). `tracks_m`: the
/// distances of the lines that the train can be on.
pub fn analyse(points: &[Point], kind: Kind, tracks_m: &[f64]) -> Analysis {
    let bursts = bursts(points);
    let mut direct: Vec<Burst> = of(&bursts, &[Via::Direct]);
    let any_direct = !direct.is_empty();
    direct.retain(|b| !b.disturbed);
    let fits: Vec<Fit> = tracks_m
        .iter()
        .filter(|_| kind == Kind::Train)
        .map(|&track_m| Fit {
            track_m,
            result: match speed(&direct, track_m) {
                Err(NoSpeed::NoDirectFrames) if any_direct => Err(NoSpeed::TooFewBursts),
                r => r,
            },
        })
        .collect();
    let speed = (kind == Kind::Train).then(|| any_line(&fits));
    let closest = match &speed {
        Some(Ok(s)) if SPEED_PROVEN => Some((s.closest_ms, "doppler", 30.0)),
        // frames of an older fredd do not say who sent them: the strongest are from the train
        _ => rf_peak(&of(&bursts, &[Via::Direct, Via::Unknown])),
    };
    Analysis {
        transmitters: transmitters(&bursts),
        bursts,
        fits,
        closest,
        speed,
    }
}

/// The speed of a train whose line is not known. The speed depends on the distance: with the
/// distance of the wrong line it is often 10 mph or more off, and the fit can still look good.
/// So every distance must give a speed, and the speeds must be about the same.
fn any_line(fits: &[Fit]) -> Result<Speed, NoSpeed> {
    let Some(first) = fits.first() else {
        return Err(NoSpeed::NoTrackDistance);
    };
    let ok: Vec<&Speed> = fits.iter().filter_map(|f| f.result.as_ref().ok()).collect();
    if ok.is_empty() || fits.len() == 1 {
        return first.result.clone();
    }
    let v = ok.iter().map(|s| s.speed_mph);
    let spread = v.clone().fold(f64::MIN, f64::max) - v.fold(f64::MAX, f64::min);
    if ok.len() < fits.len() || spread > SAME_SPEED_MPH {
        return Err(NoSpeed::LineNotKnown);
    }
    first.result.clone()
}

/// The speed of a train that passed the signals of a line `off_m` metres away: the fit for the
/// distance that is clearly the nearest to it (the line between two signal sites is drawn
/// straight, so `off_m` is not exact). `None`: not clear, or only one distance to choose from.
pub fn on_line(fits: &[Fit], off_m: f64) -> Option<Doppler> {
    let mut d: Vec<(f64, &Fit)> = fits
        .iter()
        .map(|f| ((f.track_m - off_m).abs(), f))
        .collect();
    d.sort_by(|a, b| a.0.total_cmp(&b.0));
    let clear = d.len() > 1 && 2.0 * d[0].0 < d[1].0;
    clear.then(|| Doppler::new(Some(&d[0].1.result)))
}

/// The Doppler speed of a train as the API gives it.
#[derive(Debug, Clone, Default)]
pub struct Doppler {
    /// `speed` of the API: a speed, `{"none": why}` or null.
    pub json: serde_json::Value,
    /// The speed, when it may be shown.
    pub speed_ms: Option<f64>,
    /// A speed that is measured but not shown, to compare with the wayside speed.
    pub trial: Option<Speed>,
}

impl Doppler {
    fn new(r: Option<&Result<Speed, NoSpeed>>) -> Doppler {
        let none = |e: NoSpeed| serde_json::json!({ "none": e });
        match r {
            None => Doppler::default(),
            Some(Err(e)) => Doppler {
                json: none(*e),
                ..Default::default()
            },
            Some(Ok(s)) if SPEED_PROVEN => Doppler {
                json: serde_json::json!(s),
                speed_ms: Some(s.speed_ms),
                trial: None,
            },
            Some(Ok(s)) => Doppler {
                json: none(NoSpeed::NotProven),
                speed_ms: None,
                trial: Some(s.clone()),
            },
        }
    }
}

impl Analysis {
    /// The speed while the line of the train is not known.
    pub fn doppler(&self) -> Doppler {
        Doppler::new(self.speed.as_ref())
    }
}

fn of(bursts: &[Burst], via: &[Via]) -> Vec<Burst> {
    let it = bursts.iter().filter(|b| via.contains(&b.via));
    it.cloned().collect()
}

/// Closest approach from the strongest burst, when it stands out (10 dB over the median) and
/// the unit was moving.
fn rf_peak(b: &[Burst]) -> Option<(i64, &'static str, f64)> {
    let mut rf: Vec<(f64, &Burst)> = b.iter().filter_map(|b| b.rf_dbfs.map(|r| (r, b))).collect();
    if rf.len() < 5 {
        return None;
    }
    let &(pk, pb) = rf.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    rf.sort_by(|a, b| a.0.total_cmp(&b.0));
    let med = rf[rf.len() / 2].0;
    (pk - med >= 10.0 && pb.motion).then_some((pb.ts_ms, "rf_peak", 35.0))
}

/// A train that stopped near the receiver is heard at most this much under its strongest burst.
/// Of 100 trains in stored data that only the rear device placed, 23 stood still so near.
pub const NEAR_DB: f64 = 20.0;

/// A train that stopped near the receiver after its closest approach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Nearby {
    /// First burst without motion.
    pub stopped_ms: i64,
    /// Newest strong burst, standing or moving.
    pub last_ms: i64,
}

/// Whether the train stopped near the receiver after `closest_ms`, and when it was last heard
/// there. Copies from a repeater do not count: they are as strong when the train is far away.
pub fn nearby(bursts: &[Burst], closest_ms: i64) -> Option<Nearby> {
    let own = of(bursts, &[Via::Direct, Via::Unknown]);
    let peak = own.iter().filter_map(|b| b.rf_dbfs).reduce(f64::max)?;
    let near: Vec<&Burst> = own
        .iter()
        .filter(|b| b.ts_ms > closest_ms && b.rf_dbfs.is_some_and(|r| r >= peak - NEAR_DB))
        .collect();
    let first = near.iter().find(|b| !b.motion)?;
    Some(Nearby {
        stopped_ms: first.ts_ms,
        last_ms: near.last()?.ts_ms,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Speed {
    pub speed_ms: f64,
    pub speed_mph: f64,
    pub speed_kmh: f64,
    /// Time of closest approach.
    pub closest_ms: i64,
    /// Bursts used (within the fit window).
    pub bursts: usize,
    /// RMS fit residual, Hz.
    pub rms_hz: f64,
    /// Residual energy of the fit relative to a drift-only line (lower = clearer pass).
    pub ratio: f64,
}

/// Why no speed was estimated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoSpeed {
    /// No distance to the track configured.
    NoTrackDistance,
    /// No frame is known to come directly from the train.
    NoDirectFrames,
    /// Too few direct bursts, without those that reflections disturbed.
    TooFewBursts,
    /// No clear step from approaching to receding (slow, stopped, or closest approach not heard).
    NoClearPass,
    /// More than one line is near, and the speed depends on which line the train is on.
    LineNotKnown,
    /// Measured, but this method is not yet confirmed against wayside speeds.
    NotProven,
}

/// Minutes of bursts on each side of closest approach used by the fit.
const FIT_WINDOW_MS: i64 = 15 * 60_000;
const MIN_SIDE: usize = 3;
/// Fastest speed searched, m/s (about 100 mph). A best fit at this limit is no estimate.
/// Trains with an EOT are freight trains, at most 80 mph (49 CFR 213.9, class 5 track); most passenger
/// trains need no EOT (49 CFR 232.407(e)). A higher limit takes bigger steps of the carrier for a
/// speed: 150 Hz, which is no train, gives about 110 mph.
const V_MAX: f64 = 45.0;
/// Longest gap between bursts across closest approach, s. The unit is nearest and loudest
/// there; a longer silence means its bursts were lost or taken for another transmitter, and
/// the step across the gap is not a Doppler curve.
const MAX_GAP_S: f64 = 240.0;
/// Speeds for the distances of different lines are the same up to this difference: half of the
/// 10 mph that the check against the wayside speeds allows.
const SAME_SPEED_MPH: f64 = 5.0;

/// Fit the Doppler curve of a train passing on a straight track `d` metres away:
/// offset(t) = c0 + c1 (t - t0) - (f v / c) x / sqrt(d^2 + x^2), x = v (t - t0)
/// (c0: SDR and transmitter frequency error; c1: slow drift). Grid search over v and t0,
/// least squares for c0 and c1. Returns a speed only for a clear pass.
pub fn speed(bursts: &[Burst], d: f64) -> Result<Speed, NoSpeed> {
    if bursts.is_empty() {
        return Err(NoSpeed::NoDirectFrames);
    }
    if bursts.len() < 2 * MIN_SIDE {
        return Err(NoSpeed::TooFewBursts);
    }
    let t: Vec<f64> = bursts.iter().map(|b| b.ts_ms as f64 / 1000.0).collect();
    let y: Vec<f64> = bursts.iter().map(|b| b.offset_hz).collect();
    let (first, last) = (t[0], t[t.len() - 1]);
    // closest approach is usually where the RF level peaks; search near it when known
    let peak = bursts
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.rf_dbfs.map(|r| (i, r)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| t[i]);
    let (lo, hi) = match peak {
        Some(p) => ((p - 600.0).max(first), (p + 600.0).min(last)),
        None => (first, last),
    };
    let w = FIT_WINDOW_MS as f64 / 1000.0;
    let mut best: Option<(f64, Speed)> = None;
    let mut t0 = lo;
    while t0 <= hi {
        let sel: Vec<usize> = (0..t.len()).filter(|&i| (t[i] - t0).abs() <= w).collect();
        let before = sel.iter().filter(|&&i| t[i] < t0).count();
        let after = sel.len() - before;
        let gap = t.iter().find(|&&x| x >= t0).unwrap_or(&f64::INFINITY)
            - t.iter()
                .rev()
                .find(|&&x| x < t0)
                .unwrap_or(&f64::NEG_INFINITY);
        if before >= MIN_SIDE && after >= MIN_SIDE && gap <= MAX_GAP_S {
            let ts: Vec<f64> = sel.iter().map(|&i| t[i] - t0).collect();
            let ys: Vec<f64> = sel.iter().map(|&i| y[i]).collect();
            let sse0 = line_sse(&ts, &ys);
            let mut v = 2.0;
            while v <= V_MAX {
                let a = HZ_PER_MS * v;
                // need the plateaus on both sides: bursts well past the transition
                let tw = 1.5 * d / v;
                let far_b = ts.iter().filter(|&&s| s < -tw).count();
                let far_a = ts.iter().filter(|&&s| s > tw).count();
                if far_b >= 2 && far_a >= 2 {
                    let r: Vec<f64> = ts
                        .iter()
                        .zip(&ys)
                        .map(|(&s, &yy)| {
                            let x = v * s;
                            yy + a * x / (d * d + x * x).sqrt()
                        })
                        .collect();
                    let sse = line_sse(&ts, &r);
                    let ratio = sse / sse0.max(1e-9);
                    if best
                        .as_ref()
                        .map_or(true, |(b, _)| (sse / ts.len() as f64) < *b)
                    {
                        best = Some((
                            sse / ts.len() as f64,
                            Speed {
                                speed_ms: v,
                                speed_mph: v * 2.236_936,
                                speed_kmh: v * 3.6,
                                closest_ms: (t0 * 1000.0) as i64,
                                bursts: ts.len(),
                                rms_hz: (sse / ts.len() as f64).sqrt(),
                                ratio,
                            },
                        ));
                    }
                }
                v += 0.5;
            }
        }
        t0 += 5.0;
    }
    let (_, s) = best.ok_or(NoSpeed::NoClearPass)?;
    // a pass is clear when the step explains most of the variation and the rest is noise-sized
    // (a best fit at the fastest speed searched means the step is too big for a passing train)
    if s.ratio > 0.35
        || s.rms_hz > 8.0
        || HZ_PER_MS * s.speed_ms < 5.0
        || s.speed_ms >= V_MAX - 0.25
    {
        return Err(NoSpeed::NoClearPass);
    }
    let r = |x: f64| (x * 10.0).round() / 10.0;
    Ok(Speed {
        speed_ms: r(s.speed_ms),
        speed_mph: r(s.speed_mph),
        speed_kmh: r(s.speed_kmh),
        rms_hz: r(s.rms_hz),
        ratio: (s.ratio * 100.0).round() / 100.0,
        ..s
    })
}

/// Residual sum of squares of a least-squares line through (x, y).
fn line_sse(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxx += (a - mx) * (a - mx);
        sxy += (a - mx) * (b - my);
    }
    let k = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    x.iter()
        .zip(y)
        .map(|(a, b)| {
            let e = b - my - k * (a - mx);
            e * e
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(id: i64, unit: i64, start: i64, end: i64, eot: i64, hot: i64, moving: i64) -> Pass {
        Pass {
            id,
            unit_addr: unit,
            station: None,
            start_ms: start,
            end_ms: end,
            frames: eot,
            min_pressure: (eot > 0).then_some(80),
            max_pressure: (eot > 0).then_some(90),
            last_pressure: (eot > 0).then_some(85),
            moving_frames: moving,
            hot_frames: hot,
            clean_frames: eot + hot,
        }
    }

    #[test]
    fn groups_passes_into_trains() {
        let min = 60_000;
        let ps = vec![
            pass(1, 7, 0, 10 * min, 80, 2, 80),
            pass(2, 9, 0, 0, 0, 1, 0),
            pass(3, 7, 14 * min, 30 * min, 100, 0, 100), // 4 min gap: same train
            pass(4, 9, 3 * min, 3 * min, 0, 1, 0),
            pass(5, 7, 60 * min, 90 * min, 200, 0, 5), // 30 min gap: new presence, parked
        ];
        let t = group(&ps, 15 * min);
        assert_eq!(t.len(), 3);
        assert_eq!(
            (t[0].unit_addr, t[0].kind, t[0].pass_ids.clone()),
            (7, Kind::Train, vec![1, 3])
        );
        assert_eq!((t[0].eot_frames, t[0].hot_frames), (180, 2));
        assert_eq!(
            (t[1].unit_addr, t[1].kind, t[1].hot_frames),
            (9, Kind::Polling, 2)
        );
        assert_eq!((t[2].kind, t[2].start_ms), (Kind::Idle, 60 * min));
    }

    /// Small deterministic PRNG (uniform -> roughly normal by summing).
    struct Lcg(u64);
    impl Lcg {
        fn gauss(&mut self) -> f64 {
            (0..12)
                .map(|_| {
                    self.0 = self
                        .0
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (self.0 >> 11) as f64 / (1u64 << 53) as f64
                })
                .sum::<f64>()
                - 6.0
        }
    }

    fn point(t: f64, off: f64, rf: f64, repeater: Option<bool>) -> Point {
        Point {
            ts_ms: (t * 1000.0) as i64,
            hot: false,
            freq_offset_hz: Some(off),
            freq_quality: Some(0.97),
            rf_dbfs: Some(rf),
            bch_corrected: 0,
            pressure: Some(86),
            motion: true,
            repeater,
            raw: None,
        }
    }

    /// Every 60 s a unit passing at `v` m/s, `d` m from the track, sends 2 frames, and a repeater
    /// sends 8 copies 270 Hz lower, without Doppler shift and at an even level. Drift and noise.
    fn passing(v: f64, d: f64, noise: f64, seed: u64) -> Vec<Point> {
        let mut rng = Lcg(seed);
        let mut pts = Vec::new();
        let t0 = 3_600.0;
        for k in 0..120 {
            let t = k as f64 * 60.0 + 7.0;
            let x = v * (t - t0);
            let doppler = -HZ_PER_MS * v * x / (d * d + x * x).sqrt();
            let drift = 280.0 + 15.0 * (t / 3600.0);
            let rf = -40.0 - 20.0 * ((d * d + x * x).sqrt() / d).log10();
            for j in 0..2 {
                let off = drift + doppler + noise * rng.gauss();
                pts.push(point(t + j as f64 * 0.13, off, rf, Some(false)));
            }
            for j in 0..8 {
                let off = 10.0 + noise * rng.gauss();
                pts.push(point(t + 0.5 + j as f64 * 0.25, off, -47.0, Some(true)));
            }
        }
        pts
    }

    fn direct(pts: &[Point]) -> Vec<Burst> {
        of(&bursts(pts), &[Via::Direct])
    }

    /// The speed depends on the distance to the track. A train 3 km away gives a good fit for a
    /// track at 700 m too, with a wrong speed: without its line there is no answer.
    #[test]
    fn two_lines_need_the_line_of_the_train() {
        let none = |d: &Doppler| d.json["none"].as_str().map(str::to_owned);
        for (v, d) in [(20.0, 700.0), (20.0, 3000.0)] {
            let pts = passing(v, d, 0.0, 1);
            let mph = |a: &Doppler| a.trial.as_ref().map(|s| s.speed_ms);
            let right = analyse(&pts, Kind::Train, &[d]).doppler();
            assert!((mph(&right).unwrap() - v).abs() <= 1.5, "{right:?}");
            let a = analyse(&pts, Kind::Train, &[700.0, 3000.0]);
            assert_eq!(a.fits.len(), 2);
            assert_eq!(none(&a.doppler()).as_deref(), Some("line_not_known"));
            assert!(a.doppler().trial.is_none());
            // its line is known from the signals, with a rough distance
            let on = on_line(&a.fits, d + 250.0).unwrap();
            assert_eq!(mph(&on), mph(&right));
            // about in the middle between the two: not clear
            assert!(on_line(&a.fits, 1800.0).is_none());
        }
        // lines at about the same distance give about the same speed
        let pts = passing(20.0, 700.0, 0.0, 1);
        let a = analyse(&pts, Kind::Train, &[700.0, 800.0]);
        assert!(a.doppler().trial.is_some(), "{:?}", a.fits);
        // one line: there is nothing to choose
        let a = analyse(&pts, Kind::Train, &[700.0]);
        assert!(on_line(&a.fits, 700.0).is_none());
        let a = analyse(&pts, Kind::Train, &[]);
        assert_eq!(none(&a.doppler()).as_deref(), Some("no_track_distance"));
    }

    #[test]
    fn separates_the_repeater() {
        let a = analyse(&passing(15.0, 600.0, 3.0, 1), Kind::Train, &[600.0]);
        let tx = &a.transmitters;
        assert_eq!(tx.len(), 2, "{tx:?}");
        assert_eq!(
            (tx[0].main, tx[0].via, tx[0].frames),
            (true, Via::Direct, 240)
        );
        assert_eq!(
            (tx[1].main, tx[1].via, tx[1].frames),
            (false, Via::Repeater, 960)
        );
        assert!((tx[1].offset_hz - 10.0).abs() < 3.0, "{tx:?}");
        // the speed is measured on the direct frames, but not shown yet
        let trial = a.doppler().trial.unwrap();
        assert!((trial.speed_ms - 15.0).abs() <= 1.5, "{trial:?}");
        assert_eq!(a.doppler().json, serde_json::json!({"none": "not_proven"}));
        let (ms, how, _) = a.closest.unwrap();
        assert_eq!(how, "rf_peak");
        assert!((ms / 1000 - 3600).abs() <= 60, "{ms}");
    }

    /// Direct bursts a minute apart: (level, motion).
    fn row(v: &[(f64, bool)]) -> Vec<Burst> {
        let at = |(i, &(rf, motion)): (usize, &(f64, bool))| Burst {
            ts_ms: i as i64 * 60_000,
            via: Via::Direct,
            frames: 2,
            offset_hz: 0.0,
            disturbed: false,
            rf_dbfs: Some(rf),
            pressure: Some(88),
            motion,
        };
        v.iter().enumerate().map(at).collect()
    }

    #[test]
    fn a_train_that_stops_near_the_receiver() {
        let min = 60_000;
        let peak = (-10.0, true);
        // stops, stands, moves again and fades
        let mut b = row(&[
            (-30.0, true),
            peak,
            (-20.0, true),
            (-25.0, false),
            (-25.0, false),
            (-26.0, true),
            (-43.0, true),
        ]);
        let n = nearby(&b, min).unwrap();
        assert_eq!((n.stopped_ms, n.last_ms), (3 * min, 5 * min));
        // the same levels from the repeater say nothing about the train
        b.iter_mut().skip(3).for_each(|b| b.via = Via::Repeater);
        assert_eq!(nearby(&b, min), None);
        // runs past; stops far away
        assert_eq!(nearby(&row(&[peak, (-20.0, true), (-29.0, true)]), 0), None);
        assert_eq!(
            nearby(&row(&[peak, (-31.0, false), (-31.0, false)]), 0),
            None
        );
        // stood still before it passed
        assert_eq!(
            nearby(&row(&[(-20.0, false), (-20.0, false), peak]), 2 * min),
            None
        );
    }

    /// A train heard only through the repeater has no speed and no closest approach, also when
    /// one copy is strong.
    #[test]
    fn nothing_from_the_repeater_alone() {
        let mut pts = passing(15.0, 600.0, 3.0, 1);
        pts.retain(|p| p.repeater == Some(true));
        pts[400].rf_dbfs = Some(-20.0);
        let a = analyse(&pts, Kind::Train, &[600.0]);
        assert_eq!(
            a.fits[0].result.as_ref().unwrap_err(),
            &NoSpeed::NoDirectFrames
        );
        assert!(a.closest.is_none() && a.doppler().trial.is_none());
    }

    /// Reflections make every fourth transmission jump by 35 Hz, and one frame of another fourth:
    /// the speed holds, and without the mark there is none.
    #[test]
    fn leaves_out_disturbed_frames() {
        let mut pts = passing(15.0, 600.0, 3.0, 1);
        let direct = pts.iter_mut().filter(|p| p.repeater == Some(false));
        for (n, p) in direct.enumerate() {
            let (k, second) = (n / 2, n % 2 == 1);
            if k % 4 == 0 || (k % 4 == 2 && second) {
                p.freq_offset_hz = p
                    .freq_offset_hz
                    .map(|f| f + if k % 8 < 4 { 35.0 } else { -35.0 });
                p.freq_quality = Some(0.7);
            }
        }
        let a = analyse(&pts, Kind::Train, &[600.0]);
        let direct = of(&a.bursts, &[Via::Direct]);
        assert_eq!(direct.iter().filter(|b| b.disturbed).count(), 30);
        let s = a.doppler().trial.unwrap();
        assert!((s.speed_ms - 15.0).abs() <= 1.5, "{s:?}");
        // the level of a disturbed transmission still counts for the closest approach
        assert!((a.closest.unwrap().0 / 1000 - 3600).abs() <= 60);

        pts.iter_mut().for_each(|p| p.freq_quality = None);
        assert!(analyse(&pts, Kind::Train, &[600.0])
            .doppler()
            .trial
            .is_none());

        pts.iter_mut().for_each(|p| p.freq_quality = Some(0.5));
        let a = analyse(&pts, Kind::Train, &[600.0]);
        assert_eq!(
            a.fits[0].result.as_ref().unwrap_err(),
            &NoSpeed::TooFewBursts
        );
    }

    /// Frames of an older fredd: no speed, the closest approach from all of them.
    #[test]
    fn frames_without_the_bit() {
        let mut pts = passing(15.0, 600.0, 3.0, 1);
        pts.iter_mut().for_each(|p| p.repeater = None);
        // the strongest frame of each burst counts; the level far away is under the repeater's
        for p in &mut pts {
            p.rf_dbfs = p.rf_dbfs.map(|r| if r == -47.0 { -60.0 } else { r });
        }
        let a = analyse(&pts, Kind::Train, &[600.0]);
        assert_eq!(a.transmitters.len(), 1);
        assert_eq!(
            a.doppler().json,
            serde_json::json!({"none": "no_direct_frames"})
        );
        assert!((a.closest.unwrap().0 / 1000 - 3600).abs() <= 60);
    }

    #[test]
    fn finds_the_speed_of_a_passing_train() {
        for (v, seed) in [(8.0, 2), (15.0, 3), (25.0, 4), (35.0, 5)] {
            let b = direct(&passing(v, 600.0, 3.0, seed));
            let s = speed(&b, 600.0).unwrap_or_else(|e| panic!("v={v}: {e:?}"));
            assert!((s.speed_ms - v).abs() <= 1.5, "v={v}: {s:?}");
            assert!((s.closest_ms / 1000 - 3600).abs() <= 60, "v={v}: {s:?}");
        }
    }

    /// A real pass (2026-12, about 15 m/s by wayside times) gave 100 mph: its bursts
    /// were missing for 6 minutes around closest approach and its offset was about 120 Hz
    /// lower afterwards. A step that big, across a gap, is not a speed.
    #[test]
    fn no_speed_across_a_gap_at_closest_approach() {
        let mut rng = Lcg(7);
        let b: Vec<Burst> = (0..40)
            .map(|k| 7.0 + 58.0 * k as f64)
            .filter(|&t| !(1_190.0..1_530.0).contains(&t))
            .map(|t| Burst {
                ts_ms: (t * 1000.0) as i64,
                frames: 8,
                offset_hz: if t < 1_200.0 { -624.0 } else { -745.0 } + 3.0 * rng.gauss(),
                via: Via::Direct,
                disturbed: false,
                rf_dbfs: Some(-40.0 + 12.0 * (-((t - 1_180.0) / 300.0).powi(2)).exp()),
                pressure: Some(88),
                motion: true,
            })
            .collect();
        assert_eq!(speed(&b, 720.0).unwrap_err(), NoSpeed::NoClearPass);
    }

    /// A train at the limit for freight (80 mph, 35.8 m/s) gets its speed. A step of the carrier
    /// that is too big for such a train is no speed.
    #[test]
    fn the_fastest_speed() {
        let s = speed(&direct(&passing(36.0, 600.0, 3.0, 8)), 600.0).unwrap();
        assert!((s.speed_ms - 36.0).abs() <= 1.5, "{s:?}");
        let mut b = direct(&passing(0.0, 600.0, 3.0, 9));
        for x in &mut b {
            let t = x.ts_ms as f64 / 1000.0 - 3600.0;
            x.offset_hz -= 75.0 * t.signum();
            x.rf_dbfs = Some(-40.0 - t.abs() / 300.0);
        }
        assert_eq!(speed(&b, 600.0).unwrap_err(), NoSpeed::NoClearPass);
    }

    #[test]
    fn no_speed_for_a_stopped_or_drifting_unit() {
        let b = direct(&passing(0.0, 600.0, 3.0, 6));
        assert_eq!(speed(&b, 600.0).unwrap_err(), NoSpeed::NoClearPass);
        assert_eq!(speed(&b[..4], 600.0).unwrap_err(), NoSpeed::TooFewBursts);
    }
}
