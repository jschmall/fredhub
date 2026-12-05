//! 1200 baud FFSK (mark 1200 Hz = 1, space 1800 Hz = 0) modem for FM-demodulated audio.

use std::f64::consts::TAU;

pub const BAUD: f64 = 1200.0;
pub const MARK_HZ: f64 = 1200.0;
pub const SPACE_HZ: f64 = 1800.0;

/// Phase-continuous FFSK modulator, amplitude `amp`.
pub fn modulate(bits: &[u8], sample_rate: f64, amp: f32) -> Vec<f32> {
    let spb = sample_rate / BAUD;
    let mut out = Vec::with_capacity((bits.len() as f64 * spb) as usize + 1);
    let mut phase = 0.0f64;
    let mut t = 0.0f64; // bit-time accumulator in samples
    for &b in bits {
        let f = if b != 0 { MARK_HZ } else { SPACE_HZ };
        t += spb;
        while t >= 1.0 {
            out.push((phase.sin() as f32) * amp);
            phase = (phase + TAU * f / sample_rate) % TAU;
            t -= 1.0;
        }
    }
    out
}

/// Sliding single-tone correlator over one bit period.
struct Tone {
    step: (f64, f64), // e^{-jω}
    osc: (f64, f64),
    ring: Vec<(f64, f64)>,
    sum: (f64, f64),
    pos: usize,
    renorm: u32,
}

impl Tone {
    fn new(freq: f64, sample_rate: f64, len: usize) -> Self {
        let w = TAU * freq / sample_rate;
        Tone {
            step: (w.cos(), -w.sin()),
            osc: (1.0, 0.0),
            ring: vec![(0.0, 0.0); len],
            sum: (0.0, 0.0),
            pos: 0,
            renorm: 0,
        }
    }

    /// Push a sample, return |correlation|^2 over the window.
    fn push(&mut self, x: f64) -> f64 {
        let v = (x * self.osc.0, x * self.osc.1);
        let old = self.ring[self.pos];
        self.ring[self.pos] = v;
        self.pos = (self.pos + 1) % self.ring.len();
        self.sum.0 += v.0 - old.0;
        self.sum.1 += v.1 - old.1;
        let (a, b) = self.osc;
        self.osc = (
            a * self.step.0 - b * self.step.1,
            a * self.step.1 + b * self.step.0,
        );
        self.renorm += 1;
        if self.renorm >= 4096 {
            // keep the oscillator on the unit circle and the running sum exact
            self.renorm = 0;
            let m = (self.osc.0 * self.osc.0 + self.osc.1 * self.osc.1).sqrt();
            self.osc = (self.osc.0 / m, self.osc.1 / m);
            self.sum = self
                .ring
                .iter()
                .fold((0.0, 0.0), |s, v| (s.0 + v.0, s.1 + v.1));
        }
        self.sum.0 * self.sum.0 + self.sum.1 * self.sum.1
    }
}

/// Non-coherent FFSK demodulator with a zero-crossing clock-recovery loop.
pub struct Demodulator {
    /// Clock-recovery loop gain (fraction of the timing error corrected per transition).
    pub gain: f64,
    /// Optional band-pass prefilter taps (applied before the correlators).
    pre: Option<(Vec<f32>, Vec<f32>, usize)>,
    mark: Tone,
    space: Tone,
    phase: f64,
    step: f64,
    last: f64,
    dc: f64,
    dc_alpha: f64,
}

impl Demodulator {
    pub fn new(sample_rate: f64) -> Self {
        Self::with_options(sample_rate, 0.1, true)
    }

    pub fn with_options(sample_rate: f64, gain: f64, prefilter: bool) -> Self {
        let len = (sample_rate / BAUD).round().max(4.0) as usize;
        let pre = prefilter.then(|| {
            let taps = bandpass(700.0, 2300.0, sample_rate, (sample_rate / 400.0) as usize);
            let n = taps.len();
            (taps, vec![0f32; n], 0usize)
        });
        Demodulator {
            pre,
            mark: Tone::new(MARK_HZ, sample_rate, len),
            space: Tone::new(SPACE_HZ, sample_rate, len),
            phase: 0.0,
            step: BAUD / sample_rate,
            gain,
            last: 0.0,
            dc: 0.0,
            dc_alpha: 1.0 - (-TAU * 30.0 / sample_rate).exp(),
        }
    }

    /// Feed one audio sample; returns a decided bit (0/1) when the clock samples.
    #[inline]
    pub fn push(&mut self, x: f32) -> Option<u8> {
        let x = match &mut self.pre {
            None => x,
            Some((taps, hist, pos)) => {
                let n = taps.len();
                hist[*pos] = x;
                *pos = (*pos + 1) % n;
                let (older, newer) = hist.split_at(*pos);
                taps.iter()
                    .zip(newer.iter().chain(older.iter()))
                    .map(|(t, v)| t * v)
                    .sum()
            }
        };
        let x = x as f64;
        self.dc += (x - self.dc) * self.dc_alpha;
        let x = x - self.dc;
        let m = self.mark.push(x);
        let s = self.space.push(x);
        let d = (m - s) / (m + s + 1e-12);

        // A sign change of d marks a bit boundary; ideally it happens at phase 0.
        if (d >= 0.0) != (self.last >= 0.0) {
            let err = if self.phase < 0.5 {
                self.phase
            } else {
                self.phase - 1.0
            };
            self.phase -= self.gain * err;
        }
        self.last = d;

        let before = self.phase;
        self.phase += self.step;
        let mut out = None;
        if before < 0.5 && self.phase >= 0.5 {
            out = Some((d > 0.0) as u8);
        }
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        } else if self.phase < 0.0 {
            self.phase += 1.0;
        }
        out
    }
}

/// Windowed-sinc band-pass FIR (Blackman window), `taps` rounded up to odd.
pub fn bandpass(lo: f64, hi: f64, sample_rate: f64, taps: usize) -> Vec<f32> {
    let n = taps.max(5) | 1;
    let mid = (n / 2) as f64;
    let (a, b) = (lo / sample_rate, hi / sample_rate);
    (0..n)
        .map(|i| {
            let x = i as f64 - mid;
            let h = if x == 0.0 {
                2.0 * (b - a)
            } else {
                ((TAU * b * x).sin() - (TAU * a * x).sin()) / (std::f64::consts::PI * x)
            };
            let w = 0.42 - 0.5 * (TAU * i as f64 / (n - 1) as f64).cos()
                + 0.08 * (2.0 * TAU * i as f64 / (n - 1) as f64).cos();
            (h * w) as f32
        })
        .collect()
}
