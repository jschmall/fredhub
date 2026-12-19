//! Trains: an EOT unit's (or a HOT-only unit's) presence near the station, built from its passes,
//! with the transmitters heard under its address and a Doppler speed estimate.
//!
//! Observations this is built on (one main-line site, 2026-12):
//! - A unit is often in range for hours: passes separated by a few minutes belong together.
//! - A locomotive may poll an EOT that is out of range for hours: HOT frames only ("polling").
//! - An EOT transmitter's carrier settles during each transmission: the first frames (about the
//!   first 0.3 s) read some 200-300 Hz off the settled offset, frames at 0.5 s are still on the
//!   way, and only frames from about 0.9 s on are settled. Short transmissions (2 or 4 frames)
//!   never settle. Taken for a "second transmitter ~300 Hz off with 2-frame bursts" before
//!   0.11.0; the frames of both carry the same address and alternate with the long ones.
//!   Only settled bursts give an offset for the speed fit; the others are matched to the
//!   transmitter whose settling range (settled .. settled + key-up step) they fall in.
//! - Carrier offsets drift slowly (tens of Hz per hour), even for stopped units, so the speed
//!   fit includes a linear drift term and looks only at the minutes around closest approach.

use crate::db::{Pass, Point};
use serde::Serialize;

/// Hz per (m/s) of radial speed at the EOT frequency.
const HZ_PER_MS: f64 = 457_937_500.0 / 299_792_458.0;
/// Frames closer together than this form one burst.
const BURST_GAP_MS: i64 = 5_000;
/// Burst offsets further apart than this belong to different transmitters.
const CLUSTER_GAP_HZ: f64 = 60.0;
/// Frames of one transmission repeat one message no more than this far apart.
const TX_GAP_MS: i64 = 1_500;
/// A frame this long after the first frame of its transmission has a settled carrier.
const SETTLE_MS: i64 = 900;
/// Frames this soon after the first frame of a transmission are key-up frames.
const KEYUP_MS: i64 = 300;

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

#[derive(Debug, Clone, Serialize)]
pub struct Burst {
    /// Time of the first frame.
    pub ts_ms: i64,
    pub frames: usize,
    /// Median carrier offset, Hz: of the settled frames when there are any, else of all frames.
    pub offset_hz: f64,
    /// The offset comes from settled frames (0.9 s or more into a transmission).
    pub settled: bool,
    /// Median offset of the key-up frames (the first 0.3 s of a transmission), Hz.
    pub keyup_hz: Option<f64>,
    /// Strongest RF level, dBFS (frames from fredd 0.5.0 on).
    pub rf_dbfs: Option<f64>,
    pub pressure: Option<i64>,
    pub motion: bool,
}

/// EOT frames (oldest first) -> bursts with a carrier offset.
pub fn bursts(points: &[Point]) -> Vec<Burst> {
    let mut out: Vec<Vec<&Point>> = Vec::new();
    for p in points
        .iter()
        .filter(|p| !p.hot && p.freq_offset_hz.is_some())
    {
        match out.last_mut() {
            Some(b) if p.ts_ms - b.last().unwrap().ts_ms < BURST_GAP_MS => b.push(p),
            _ => out.push(vec![p]),
        }
    }
    out.into_iter()
        .map(|b| {
            // time of each frame since the first frame of its transmission (a new message, or a gap)
            let mut since = Vec::with_capacity(b.len());
            let mut start = b[0].ts_ms;
            for (i, p) in b.iter().enumerate() {
                if i > 0 && (p.raw != b[i - 1].raw || p.ts_ms - b[i - 1].ts_ms > TX_GAP_MS) {
                    start = p.ts_ms;
                }
                since.push(p.ts_ms - start);
            }
            let offs = |f: &dyn Fn(i64) -> bool| -> Vec<f64> {
                b.iter()
                    .zip(&since)
                    .filter(|(_, &s)| f(s))
                    .filter_map(|(p, _)| p.freq_offset_hz)
                    .collect()
            };
            let settled = offs(&|s| s >= SETTLE_MS);
            let keyup = offs(&|s| s < KEYUP_MS);
            (b, settled, keyup)
        })
        .map(|(b, settled, keyup)| Burst {
            ts_ms: b[0].ts_ms,
            frames: b.len(),
            settled: !settled.is_empty(),
            offset_hz: if settled.is_empty() {
                median(b.iter().filter_map(|p| p.freq_offset_hz).collect())
            } else {
                median(settled)
            },
            keyup_hz: (!keyup.is_empty()).then(|| median(keyup)),
            rf_dbfs: b.iter().filter_map(|p| p.rf_dbfs).reduce(f64::max),
            pressure: b.last().and_then(|p| p.pressure),
            motion: b.iter().any(|p| p.motion),
        })
        .collect()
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

#[derive(Debug, Clone, Serialize)]
pub struct Transmitter {
    /// The one with the most frames among those with settled bursts: the EOT unit itself.
    pub main: bool,
    pub bursts: usize,
    pub frames: usize,
    /// Median offset of the settled bursts (of all bursts for a key-up-only transmitter).
    pub offset_hz: f64,
    pub frames_per_burst: f64,
    pub min_pressure: Option<i64>,
    pub max_pressure: Option<i64>,
    pub rf_dbfs: Option<f64>,
    /// Bursts with settled frames (the only ones the speed fit uses).
    pub settled_bursts: usize,
    /// Key-up step: median of (key-up offset - settled offset) over its bursts that have both.
    pub keyup_step_hz: Option<f64>,
    /// No burst of this transmitter has settled frames, and none fits a settled transmitter.
    pub keyup_only: bool,
    /// Indexes into the burst list.
    #[serde(skip)]
    pub members: Vec<usize>,
}

impl Transmitter {
    /// Its settled bursts, oldest first (for the speed fit).
    pub fn settled(&self, bursts: &[Burst]) -> Vec<Burst> {
        self.members
            .iter()
            .map(|&i| &bursts[i])
            .filter(|b| b.settled)
            .cloned()
            .collect()
    }
}

/// Single-link clusters of the given bursts by offset.
fn clusters(bursts: &[Burst], idx: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
    let mut idx: Vec<usize> = idx.collect();
    idx.sort_by(|&a, &b| bursts[a].offset_hz.total_cmp(&bursts[b].offset_hz));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in idx {
        match groups.last_mut() {
            Some(g)
                if bursts[i].offset_hz - bursts[*g.last().unwrap()].offset_hz <= CLUSTER_GAP_HZ =>
            {
                g.push(i)
            }
            _ => groups.push(vec![i]),
        }
    }
    groups
}

/// Split bursts into transmitters: settled bursts by carrier offset (single-link clustering);
/// every other burst joins the settled transmitter whose settling range (from its settled offset
/// to settled + key-up step, widened by the cluster gap) holds its key-up or burst offset.
/// Bursts that fit none are clustered among themselves as key-up-only transmitters.
pub fn transmitters(bursts: &[Burst]) -> Vec<Transmitter> {
    let settled: Vec<Vec<usize>> =
        clusters(bursts, (0..bursts.len()).filter(|&i| bursts[i].settled));
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    // per settled cluster: offset and key-up step
    let mut groups: Vec<(Vec<usize>, f64, Option<f64>)> = settled
        .into_iter()
        .map(|g| {
            let off = median(g.iter().map(|&i| bursts[i].offset_hz).collect());
            let steps: Vec<f64> = g
                .iter()
                .filter_map(|&i| bursts[i].keyup_hz.map(|k| k - bursts[i].offset_hz))
                .collect();
            let step = (!steps.is_empty()).then(|| median(steps));
            (g, off, step)
        })
        .collect();
    let mut rest = Vec::new();
    for i in (0..bursts.len()).filter(|&i| !bursts[i].settled) {
        let b = &bursts[i];
        let dist = |off: f64, step: Option<f64>| -> f64 {
            let (lo, hi) = {
                let s = step.unwrap_or(0.0);
                (
                    off.min(off + s) - CLUSTER_GAP_HZ,
                    off.max(off + s) + CLUSTER_GAP_HZ,
                )
            };
            // a key-up offset is compared with the key-up value, else the burst offset with the range
            let x = b.keyup_hz.unwrap_or(b.offset_hz);
            if x < lo {
                lo - x
            } else if x > hi {
                x - hi
            } else {
                0.0
            }
        };
        match groups
            .iter_mut()
            .map(|g| (dist(g.1, g.2), g))
            .filter(|(d, _)| *d == 0.0)
            .max_by_key(|(_, g)| g.0.iter().map(|&j| bursts[j].frames).sum::<usize>())
        {
            Some((_, g)) => g.0.push(i),
            None => rest.push(i),
        }
    }
    let keyup_only = clusters(bursts, rest.into_iter());
    let mut out: Vec<Transmitter> = groups
        .into_iter()
        .map(|(g, off, step)| (g, Some(off), step, false))
        .chain(keyup_only.into_iter().map(|g| (g, None, None, true)))
        .map(|(mut g, off, step, only)| {
            g.sort();
            let frames: usize = g.iter().map(|&i| bursts[i].frames).sum();
            let ps: Vec<i64> = g.iter().filter_map(|&i| bursts[i].pressure).collect();
            let rf: Vec<f64> = g.iter().filter_map(|&i| bursts[i].rf_dbfs).collect();
            Transmitter {
                main: false,
                bursts: g.len(),
                frames,
                offset_hz: r1(
                    off.unwrap_or_else(|| median(g.iter().map(|&i| bursts[i].offset_hz).collect()))
                ),
                frames_per_burst: r1(frames as f64 / g.len() as f64),
                min_pressure: ps.iter().min().copied(),
                max_pressure: ps.iter().max().copied(),
                rf_dbfs: (!rf.is_empty()).then(|| r1(median(rf))),
                settled_bursts: g.iter().filter(|&&i| bursts[i].settled).count(),
                keyup_step_hz: step.map(r1),
                keyup_only: only,
                members: g,
            }
        })
        .collect();
    out.sort_by_key(|t| (t.keyup_only, std::cmp::Reverse(t.frames)));
    if let Some(m) = out.first_mut() {
        m.main = true;
    }
    out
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
    /// Too few bursts from the main transmitter.
    TooFewBursts,
    /// No clear step from approaching to receding (slow, stopped, or closest approach not heard).
    NoClearPass,
}

/// Minutes of bursts on each side of closest approach used by the fit.
const FIT_WINDOW_MS: i64 = 15 * 60_000;
const MIN_SIDE: usize = 3;
/// Fastest speed searched, m/s (about 100 mph). A best fit at this limit is no estimate.
const V_MAX: f64 = 45.0;
/// Longest gap between bursts across closest approach, s. The unit is nearest and loudest
/// there; a longer silence means its bursts were lost or taken for another transmitter, and
/// the step across the gap is not a Doppler curve.
const MAX_GAP_S: f64 = 240.0;

/// Fit the Doppler curve of a train passing on a straight track `d` metres away:
/// offset(t) = c0 + c1 (t - t0) - (f v / c) x / sqrt(d^2 + x^2), x = v (t - t0)
/// (c0: SDR and transmitter frequency error; c1: slow drift). Grid search over v and t0,
/// least squares for c0 and c1. Returns a speed only for a clear pass.
pub fn speed(bursts: &[Burst], track_distance_m: Option<f64>) -> Result<Speed, NoSpeed> {
    let d = track_distance_m.ok_or(NoSpeed::NoTrackDistance)?;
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

    /// Bursts every 60 s of a unit passing at `v` m/s, `d` m from the track, plus a second
    /// transmitter 300 Hz higher every 3 minutes, drift and noise.
    fn passing(v: f64, d: f64, noise: f64, seed: u64) -> Vec<Point> {
        let mut rng = Lcg(seed);
        let mut pts = Vec::new();
        let t0 = 3_600.0;
        for k in 0..120 {
            let t = k as f64 * 60.0 + 7.0;
            let x = v * (t - t0);
            let doppler = -HZ_PER_MS * v * x / (d * d + x * x).sqrt();
            let drift = 280.0 + 15.0 * (t / 3600.0);
            for j in 0..8 {
                pts.push(Point {
                    ts_ms: ((t + j as f64 * 0.25) * 1000.0) as i64,
                    hot: false,
                    freq_offset_hz: Some(drift + doppler + noise * rng.gauss()),
                    rf_dbfs: Some(-40.0 - 20.0 * ((d * d + x * x).sqrt() / d).log10()),
                    bch_corrected: 0,
                    pressure: Some(86),
                    motion: true,
                    raw: None,
                });
            }
            if k % 3 == 1 {
                for j in 0..2 {
                    pts.push(Point {
                        ts_ms: ((t + 20.0 + j as f64 * 0.25) * 1000.0) as i64,
                        hot: false,
                        freq_offset_hz: Some(drift + 300.0 + doppler + noise * rng.gauss()),
                        rf_dbfs: Some(-35.0),
                        bch_corrected: 0,
                        pressure: Some(89),
                        motion: true,
                        raw: None,
                    });
                }
            }
        }
        pts.sort_by_key(|p| p.ts_ms);
        pts
    }

    fn main_bursts(pts: &[Point]) -> (Vec<Burst>, Vec<Transmitter>) {
        let b = bursts(pts);
        let tx = transmitters(&b);
        let main = tx[0].settled(&b);
        (main, tx)
    }

    #[test]
    fn separates_the_second_transmitter() {
        let (_, tx) = main_bursts(&passing(15.0, 600.0, 3.0, 1));
        assert_eq!(tx.len(), 2, "{tx:?}");
        assert!(tx[0].main && tx[0].frames_per_burst == 8.0, "{tx:?}");
        assert!(
            (tx[1].offset_hz - tx[0].offset_hz - 300.0).abs() < 30.0,
            "{tx:?}"
        );
        assert_eq!(tx[1].max_pressure, Some(89));
        // the 2-frame bursts never settle and are not in the main transmitter's settling range
        assert!(tx[1].keyup_only && tx[1].settled_bursts == 0, "{tx:?}");
        assert_eq!(tx[0].settled_bursts, 120);
    }

    /// Issue #1 (a real pass, 2026-12): each transmission starts about 270 Hz above its settled
    /// offset; frames at 0.5 s are still about 110 Hz above; 2- and 4-frame transmissions never
    /// settle. Near closest approach (strong signal) the long transmissions were heard only in
    /// part. Burst medians then jumped by 120-300 Hz, the hub split one unit into two
    /// transmitters and the fit read 100 mph. All bursts must stay on one transmitter, and the
    /// speed comes from settled frames only (or there is none).
    #[test]
    fn key_up_frames_stay_on_one_transmitter() {
        let (v, d, settled_hz) = (15.0, 720.0, -747.0);
        let mut rng = Lcg(11);
        let mut pts = Vec::new();
        let t0 = 3_600.0;
        let mut push = |t: f64, k: usize, settle: f64, raw: &str, rf: f64, pts: &mut Vec<Point>| {
            let x = v * (t - t0);
            let doppler = -HZ_PER_MS * v * x / (d * d + x * x).sqrt();
            for j in 0..k {
                // frames in pairs 0.13 s apart, pairs 0.5 s apart
                let dt = (j / 2) as f64 * 0.5 + (j % 2) as f64 * 0.13;
                let step = if dt < 0.3 {
                    270.0
                } else if dt < 0.9 {
                    110.0
                } else {
                    0.0
                };
                pts.push(Point {
                    ts_ms: ((t + dt) * 1000.0) as i64,
                    hot: false,
                    freq_offset_hz: Some(settle + doppler + step + 3.0 * rng.gauss()),
                    rf_dbfs: Some(rf),
                    bch_corrected: 0,
                    pressure: Some(88),
                    motion: true,
                    raw: Some(raw.into()),
                });
            }
        };
        for m in 0..90 {
            let t = m as f64 * 58.3 + 5.0;
            let near = (t - t0).abs() < 100.0;
            let rf = -45.0 + 30.0 * (-((t - t0) / 120.0).powi(2)).exp();
            // long transmission (10 frames), cut to 4 near closest approach, a 4-frame one every third minute
            let k = if near || m % 3 == 0 { 4 } else { 10 };
            push(t, k, settled_hz, "5e", rf, &mut pts);
            // the short 2-frame transmission on the same address, between the long ones
            push(t + 25.0, 2, settled_hz, "5a", rf, &mut pts);
        }
        pts.sort_by_key(|p| p.ts_ms);
        let b = bursts(&pts);
        let tx = transmitters(&b);
        assert_eq!(tx.len(), 1, "{tx:?}");
        assert!(tx[0].main && !tx[0].keyup_only);
        assert!((tx[0].offset_hz - settled_hz).abs() < 25.0, "{tx:?}");
        assert!(
            (tx[0].keyup_step_hz.unwrap() - 270.0).abs() < 10.0,
            "{tx:?}"
        );
        let main = tx[0].settled(&b);
        assert!(main.iter().all(|x| (x.offset_hz - settled_hz).abs() < 30.0));
        match speed(&main, Some(d)) {
            Ok(s) => assert!((s.speed_ms - v).abs() <= 2.0, "{s:?}"),
            Err(e) => assert_eq!(e, NoSpeed::NoClearPass),
        }
    }

    #[test]
    fn finds_the_speed_of_a_passing_train() {
        for (v, seed) in [(8.0, 2), (15.0, 3), (25.0, 4), (35.0, 5)] {
            let (b, _) = main_bursts(&passing(v, 600.0, 3.0, seed));
            let s = speed(&b, Some(600.0)).unwrap_or_else(|e| panic!("v={v}: {e:?}"));
            assert!((s.speed_ms - v).abs() <= 1.5, "v={v}: {s:?}");
            assert!((s.closest_ms / 1000 - 3600).abs() <= 60, "v={v}: {s:?}");
        }
    }

    /// A real pass (2026-12, about 15 m/s by wayside times) gave 100 mph: the main transmitter's
    /// bursts were missing for 6 minutes around closest approach and its offset was about 120 Hz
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
                settled: true,
                keyup_hz: None,
                rf_dbfs: Some(-40.0 + 12.0 * (-((t - 1_180.0) / 300.0).powi(2)).exp()),
                pressure: Some(88),
                motion: true,
            })
            .collect();
        assert_eq!(speed(&b, Some(720.0)).unwrap_err(), NoSpeed::NoClearPass);
    }

    #[test]
    fn no_speed_for_a_stopped_or_drifting_unit() {
        let (b, _) = main_bursts(&passing(0.0, 600.0, 3.0, 6));
        assert_eq!(speed(&b, Some(600.0)).unwrap_err(), NoSpeed::NoClearPass);
        assert_eq!(speed(&b, None).unwrap_err(), NoSpeed::NoTrackDistance);
        assert_eq!(
            speed(&b[..4], Some(600.0)).unwrap_err(),
            NoSpeed::TooFewBursts
        );
    }
}
