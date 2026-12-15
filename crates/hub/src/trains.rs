//! Trains: an EOT unit's (or a HOT-only unit's) presence near the station, built from its passes,
//! with the transmitters heard under its address and a Doppler speed estimate.
//!
//! Observations this is built on (one main-line site, 2026-12):
//! - A unit is often in range for hours: passes separated by a few minutes belong together.
//! - A locomotive may poll an EOT that is out of range for hours: HOT frames only ("polling").
//! - Two transmitters can use one EOT address: the rear unit (8-frame bursts every ~60 s) and a
//!   second one ~300 Hz off with 2-frame bursts. They are told apart by carrier offset.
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
    /// Median carrier offset, Hz.
    pub offset_hz: f64,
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
        .map(|b| Burst {
            ts_ms: b[0].ts_ms,
            frames: b.len(),
            offset_hz: median(b.iter().filter_map(|p| p.freq_offset_hz).collect()),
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
    /// The one with the most frames: the EOT unit itself (8-frame bursts).
    pub main: bool,
    pub bursts: usize,
    pub frames: usize,
    pub offset_hz: f64,
    pub frames_per_burst: f64,
    pub min_pressure: Option<i64>,
    pub max_pressure: Option<i64>,
    pub rf_dbfs: Option<f64>,
    /// Indexes into the burst list.
    #[serde(skip)]
    pub members: Vec<usize>,
}

/// Split bursts into transmitters by carrier offset (single-link clustering).
pub fn transmitters(bursts: &[Burst]) -> Vec<Transmitter> {
    let mut idx: Vec<usize> = (0..bursts.len()).collect();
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
    let mut out: Vec<Transmitter> = groups
        .into_iter()
        .map(|mut g| {
            g.sort();
            let frames: usize = g.iter().map(|&i| bursts[i].frames).sum();
            let ps: Vec<i64> = g.iter().filter_map(|&i| bursts[i].pressure).collect();
            let rf: Vec<f64> = g.iter().filter_map(|&i| bursts[i].rf_dbfs).collect();
            Transmitter {
                main: false,
                bursts: g.len(),
                frames,
                offset_hz: (median(g.iter().map(|&i| bursts[i].offset_hz).collect()) * 10.0)
                    .round()
                    / 10.0,
                frames_per_burst: ((frames as f64 / g.len() as f64) * 10.0).round() / 10.0,
                min_pressure: ps.iter().min().copied(),
                max_pressure: ps.iter().max().copied(),
                rf_dbfs: (!rf.is_empty()).then(|| (median(rf) * 10.0).round() / 10.0),
                members: g,
            }
        })
        .collect();
    out.sort_by_key(|t| std::cmp::Reverse(t.frames));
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
        let main: Vec<Burst> = tx[0].members.iter().map(|&i| b[i].clone()).collect();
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
