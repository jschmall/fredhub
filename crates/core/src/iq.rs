//! IQ -> narrowband FM audio for one channel: frequency shift, decimating
//! low-pass FIR, FM discriminator. Several [`Channel`]s can share one capture.

use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct C32 {
    pub re: f32,
    pub im: f32,
}

/// Convert RTL-SDR style unsigned 8-bit interleaved IQ.
pub fn cu8_to_c32(bytes: &[u8], out: &mut Vec<C32>) {
    out.extend(bytes.chunks_exact(2).map(|p| C32 {
        re: (p[0] as f32 - 127.5) / 127.5,
        im: (p[1] as f32 - 127.5) / 127.5,
    }));
}

/// Windowed-sinc low-pass taps (Blackman), normalised to unity DC gain.
pub fn lowpass(cutoff_hz: f64, sample_rate: f64, taps: usize) -> Vec<f32> {
    let n = taps.max(3) | 1;
    let fc = cutoff_hz / sample_rate;
    let mid = (n / 2) as f64;
    let mut h: Vec<f64> = (0..n)
        .map(|i| {
            let x = i as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (TAU * fc * x).sin() / (PI * x)
            };
            let w = 0.42 - 0.5 * (TAU * i as f64 / (n - 1) as f64).cos()
                + 0.08 * (2.0 * TAU * i as f64 / (n - 1) as f64).cos();
            sinc * w
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h.into_iter().map(|v| v as f32).collect()
}

/// Order-3 CIC decimator (exact integer arithmetic, wrapping by design).
/// Cheap first stage for multi-MS/s captures: its nulls sit exactly on the
/// frequencies that would alias onto the channel.
struct Cic {
    decim: usize,
    integ: [[i64; 2]; 3],
    comb: [[i64; 2]; 3],
    phase: usize,
    scale: f64,
}

const CIC_IN_SCALE: f64 = (1u64 << 24) as f64;

impl Cic {
    fn new(decim: usize) -> Self {
        Cic {
            decim,
            integ: [[0; 2]; 3],
            comb: [[0; 2]; 3],
            phase: 0,
            scale: 1.0 / (CIC_IN_SCALE * (decim as f64).powi(3)),
        }
    }

    #[inline]
    fn push(&mut self, re: f64, im: f64) -> Option<C32> {
        let mut v = [(re * CIC_IN_SCALE) as i64, (im * CIC_IN_SCALE) as i64];
        for st in &mut self.integ {
            for k in 0..2 {
                st[k] = st[k].wrapping_add(v[k]);
                v[k] = st[k];
            }
        }
        self.phase += 1;
        if self.phase < self.decim {
            return None;
        }
        self.phase = 0;
        for st in &mut self.comb {
            for k in 0..2 {
                let d = v[k].wrapping_sub(st[k]);
                st[k] = v[k];
                v[k] = d;
            }
        }
        Some(C32 {
            re: (v[0] as f64 * self.scale) as f32,
            im: (v[1] as f64 * self.scale) as f32,
        })
    }
}

/// Channel power over a reporting interval, dBFS (full-scale complex sine = 0 dB).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PowerStats {
    pub mean_dbfs: f32,
    /// Highest ~10 ms average in the interval: shows a burst even if nothing decoded.
    pub peak_dbfs: f32,
}

/// One channel of a wideband capture, producing FM-demodulated audio:
/// shift -> CIC (to ~200 kHz, multi-MS/s inputs only) -> FIR low-pass/decimate -> FM discriminator.
pub struct Channel {
    /// Channel frequency minus capture centre frequency, Hz.
    pub offset_hz: f64,
    rot: (f64, f64),
    osc: (f64, f64),
    cic: Option<Cic>,
    taps: Vec<f32>,
    hist: Vec<C32>,
    pos: usize,
    decim: usize,
    phase: usize,
    prev: C32,
    gain: f32,
    count: u32,
    pow_sum: f64,
    pow_n: u64,
    pow_ema: f64,
    pow_alpha: f64,
    pow_peak: f64,
    pub audio_rate: f64,
}

/// Rate the CIC stage aims for (at least this, so the FIR stage sees ±7 kHz well inside).
const CIC_TARGET: f64 = 192_000.0;

fn db(p: f64) -> f32 {
    (10.0 * p.max(1e-20).log10()) as f32
}

impl Channel {
    /// `audio_target`: wanted audio rate; the real rate is in [`Channel::audio_rate`].
    pub fn new(input_rate: f64, offset_hz: f64, audio_target: f64) -> Self {
        let cic_decim = (input_rate / CIC_TARGET).floor() as usize;
        let (cic, mid_rate) = if cic_decim >= 2 {
            (Some(Cic::new(cic_decim)), input_rate / cic_decim as f64)
        } else {
            (None, input_rate)
        };
        let decim = (mid_rate / audio_target).round().max(1.0) as usize;
        let audio_rate = mid_rate / decim as f64;
        // NFM 12.5 kHz channel: pass ±7 kHz, stop by the output Nyquist.
        let cutoff = 7_000f64.min(audio_rate * 0.45);
        let transition = (audio_rate / 2.0 - cutoff).max(2_000.0);
        let ntaps = ((4.0 * mid_rate / transition) as usize).clamp(15, 1023);
        let taps = if decim == 1 {
            vec![1.0]
        } else {
            lowpass((cutoff + audio_rate / 2.0) / 2.0, mid_rate, ntaps)
        };
        let w = -TAU * offset_hz / input_rate;
        Channel {
            offset_hz,
            rot: (w.cos(), w.sin()),
            osc: (1.0, 0.0),
            cic,
            hist: vec![C32::default(); taps.len()],
            taps,
            pos: 0,
            decim,
            phase: 0,
            prev: C32::default(),
            // ±5 kHz deviation -> ±1.0
            gain: (audio_rate / (TAU * 5_000.0)) as f32,
            count: 0,
            pow_sum: 0.0,
            pow_n: 0,
            pow_ema: 0.0,
            pow_alpha: 1.0 - (-1.0 / (0.010 * audio_rate)).exp(),
            pow_peak: 0.0,
            audio_rate,
        }
    }

    /// Current channel power (10 ms average), dBFS.
    pub fn power_now_dbfs(&self) -> f32 {
        db(self.pow_ema)
    }

    /// Channel power since the last call (None if no samples were processed).
    pub fn take_power(&mut self) -> Option<PowerStats> {
        if self.pow_n == 0 {
            return None;
        }
        let s = PowerStats {
            mean_dbfs: db(self.pow_sum / self.pow_n as f64),
            peak_dbfs: db(self.pow_peak),
        };
        self.pow_sum = 0.0;
        self.pow_n = 0;
        self.pow_peak = 0.0;
        Some(s)
    }

    pub fn process(&mut self, iq: &[C32], audio: &mut Vec<f32>) {
        let n = self.taps.len();
        for &s in iq {
            let (c, d) = self.osc;
            let re = s.re as f64 * c - s.im as f64 * d;
            let im = s.re as f64 * d + s.im as f64 * c;
            self.osc = (
                c * self.rot.0 - d * self.rot.1,
                c * self.rot.1 + d * self.rot.0,
            );
            self.count += 1;
            if self.count == 8192 {
                self.count = 0;
                let m = (self.osc.0 * self.osc.0 + self.osc.1 * self.osc.1).sqrt();
                self.osc = (self.osc.0 / m, self.osc.1 / m);
            }
            let mixed = match &mut self.cic {
                None => C32 {
                    re: re as f32,
                    im: im as f32,
                },
                Some(cic) => match cic.push(re, im) {
                    Some(v) => v,
                    None => continue,
                },
            };
            self.hist[self.pos] = mixed;
            self.pos = (self.pos + 1) % n;
            self.phase += 1;
            if self.phase < self.decim {
                continue;
            }
            self.phase = 0;
            // FIR over history; hist[pos] is the oldest sample
            let (mut re, mut im) = (0f32, 0f32);
            let (older, newer) = self.hist.split_at(self.pos);
            for (t, v) in self.taps.iter().zip(newer.iter().chain(older.iter())) {
                re += t * v.re;
                im += t * v.im;
            }
            let y = C32 { re, im };
            let p = (y.re * y.re + y.im * y.im) as f64;
            self.pow_sum += p;
            self.pow_n += 1;
            self.pow_ema += (p - self.pow_ema) * self.pow_alpha;
            self.pow_peak = self.pow_peak.max(self.pow_ema);
            // arg(y * conj(prev))
            let pr = y.re * self.prev.re + y.im * self.prev.im;
            let pi = y.im * self.prev.re - y.re * self.prev.im;
            self.prev = y;
            audio.push(pi.atan2(pr) * self.gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FM-modulate audio onto a carrier at `offset` Hz in a complex baseband capture.
    pub fn fm_modulate(
        audio: &[f32],
        audio_rate: f64,
        iq_rate: f64,
        offset: f64,
        dev: f64,
    ) -> Vec<C32> {
        let ratio = iq_rate / audio_rate;
        let n = (audio.len() as f64 * ratio) as usize;
        let mut ph = 0f64;
        (0..n)
            .map(|i| {
                let a = audio[((i as f64 / ratio) as usize).min(audio.len() - 1)] as f64;
                ph += TAU * (offset + dev * a) / iq_rate;
                ph %= TAU;
                C32 {
                    re: ph.cos() as f32 * 0.5,
                    im: ph.sin() as f32 * 0.5,
                }
            })
            .collect()
    }

    #[test]
    fn decodes_eot_from_iq_next_to_another_carrier() {
        use crate::eot::{air_bits, EotFrame};
        use crate::{Config, Decoder};
        let f = EotFrame::from_data(0x1_2345_6789);
        let ar = 48_000.0;
        let mut audio = vec![0f32; 4800];
        audio.extend(crate::ffsk::modulate(&air_bits(&f, 48), ar, 0.6));
        audio.extend(vec![0f32; 4800]);
        let fs = 960_000.0;
        // EOT at +100 kHz, an interfering tone-modulated carrier at -12.5 kHz from it
        let mut iq = fm_modulate(&audio, ar, fs, 100_000.0, 5_000.0);
        let tone: Vec<f32> = (0..audio.len())
            .map(|i| (TAU * 1000.0 * i as f64 / ar).sin() as f32)
            .collect();
        let other = fm_modulate(&tone, ar, fs, 87_500.0, 5_000.0);
        for (a, b) in iq.iter_mut().zip(other) {
            a.re += b.re;
            a.im += b.im;
        }
        let mut ch = Channel::new(fs, 100_000.0, 48_000.0);
        let mut out = Vec::new();
        for c in iq.chunks(16384) {
            ch.process(c, &mut out);
        }
        let mut dec = Decoder::new(ch.audio_rate, Config::default());
        let mut frames = Vec::new();
        dec.process(&out, &mut frames);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].frame, crate::Frame::Eot(f));
    }

    fn eot_audio(f: &crate::eot::EotFrame, ar: f64) -> Vec<f32> {
        let mut audio = vec![0f32; 4800];
        audio.extend(crate::ffsk::modulate(&crate::eot::air_bits(f, 48), ar, 0.6));
        audio.extend(vec![0f32; 4800]);
        audio
    }

    #[test]
    fn decodes_at_airspy_rates_with_cic() {
        use crate::eot::EotFrame;
        use crate::{Config, Decoder};
        let f = EotFrame::from_data(0x0_7654_3210);
        let ar = 48_000.0;
        let audio = eot_audio(&f, ar);
        for fs in [3_000_000.0, 6_000_000.0] {
            let mut iq = fm_modulate(&audio, ar, fs, 200_000.0, 4_000.0);
            // strong carrier 250 kHz away must not leak in
            let tone: Vec<f32> = vec![0.0; audio.len()];
            let other = fm_modulate(&tone, ar, fs, -50_000.0, 0.0);
            for (a, b) in iq.iter_mut().zip(other) {
                a.re += 4.0 * b.re;
                a.im += 4.0 * b.im;
            }
            let mut ch = Channel::new(fs, 200_000.0, 48_000.0);
            assert!(
                (ch.audio_rate - 48_000.0).abs() < 3_000.0,
                "{}",
                ch.audio_rate
            );
            let mut out = Vec::new();
            for c in iq.chunks(65536) {
                ch.process(c, &mut out);
            }
            let mut dec = Decoder::new(ch.audio_rate, Config::default());
            let mut frames = Vec::new();
            dec.process(&out, &mut frames);
            assert_eq!(frames.len(), 1, "fs={fs}");
            assert_eq!(frames[0].frame, crate::Frame::Eot(f));
            let p = ch.take_power().unwrap();
            // carrier amplitude 0.5 -> -6 dBFS while keyed
            assert!((p.peak_dbfs + 6.0).abs() < 1.0, "{p:?}");
            assert!(ch.take_power().is_none());
        }
    }
}
