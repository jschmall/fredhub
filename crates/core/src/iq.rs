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

/// Dot product of two slices whose length is a multiple of 8 (eight accumulators, so the
/// compiler can use SIMD without reordering a single sum).
#[inline]
pub(crate) fn dot8(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// Filter taps for [`dot8`]: zeros in front, where the oldest samples are, up to a multiple of 8.
pub(crate) fn pad8(taps: &[f32]) -> Vec<f32> {
    let mut v = vec![0.0; taps.len().next_multiple_of(8) - taps.len()];
    v.extend_from_slice(taps);
    v
}

/// The last `len` samples of a signal as one slice, oldest first.
pub(crate) struct Window {
    buf: Vec<f32>,
    len: usize,
    end: usize,
}

impl Window {
    /// Samples taken before the window moves back to the start of the buffer.
    const ROOM: usize = 1024;

    pub(crate) fn new(len: usize) -> Self {
        Window {
            buf: vec![0.0; len + Self::ROOM],
            len,
            end: len,
        }
    }

    #[inline]
    pub(crate) fn push(&mut self, x: f32) {
        if self.end == self.buf.len() {
            self.buf.copy_within(self.end - self.len.., 0);
            self.end = self.len;
        }
        self.buf[self.end] = x;
        self.end += 1;
    }

    #[inline]
    pub(crate) fn get(&self) -> &[f32] {
        &self.buf[self.end - self.len..self.end]
    }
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

/// Audio full scale (1.0) of the FM discriminator output corresponds to this deviation, Hz.
/// The mean of the audio over a transmission is therefore about its carrier offset / `HZ_PER_UNIT`.
pub const HZ_PER_UNIT: f64 = 5_000.0;

/// Rate the CIC stage aims for (at least this, so the FIR stage sees ±7 kHz well inside).
const CIC_TARGET: f64 = 192_000.0;
/// Channel filter: -6 dB at this offset from the channel centre ...
const CHANNEL_CUTOFF_HZ: f64 = 7_500.0;
/// ... over this transition width. Passes an EOT/HOT signal (±5 kHz incl. transmitter
/// tolerance) and stops a neighbour 12.5 kHz away (e.g. DPU next to EOT) from ~9 kHz on.
const CHANNEL_TRANSITION_HZ: f64 = 3_000.0;

fn db(p: f64) -> f32 {
    (10.0 * p.max(1e-20).log10()) as f32
}

/// Complex oscillator that shifts a signal down by a fixed frequency.
struct Mixer {
    rot: (f64, f64),
    osc: (f64, f64),
    count: u32,
}

impl Mixer {
    fn new(offset_hz: f64, rate: f64) -> Self {
        let w = -TAU * offset_hz / rate;
        Mixer {
            rot: (w.cos(), w.sin()),
            osc: (1.0, 0.0),
            count: 0,
        }
    }

    #[inline]
    fn mix(&mut self, s: C32) -> (f64, f64) {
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
        (re, im)
    }
}

/// First stage, shared by channels close together: shift by `offset_hz` and (for
/// multi-MS/s inputs) CIC-decimate to ~192 kHz. Neighbouring channels within about
/// ±80 kHz of the shift frequency can be taken from its output by a [`Back`].
pub struct Front {
    /// Shift frequency minus capture centre frequency, Hz.
    pub offset_hz: f64,
    mixer: Mixer,
    cic: Option<Cic>,
    /// Output sample rate.
    pub mid_rate: f64,
}

impl Front {
    pub fn new(input_rate: f64, offset_hz: f64) -> Self {
        let cic_decim = (input_rate / CIC_TARGET).floor() as usize;
        let (cic, mid_rate) = if cic_decim >= 2 {
            (Some(Cic::new(cic_decim)), input_rate / cic_decim as f64)
        } else {
            (None, input_rate)
        };
        Front {
            offset_hz,
            mixer: Mixer::new(offset_hz, input_rate),
            cic,
            mid_rate,
        }
    }

    /// Largest |channel offset| from this front's shift frequency that a [`Back`] can take.
    pub fn reach_hz(&self) -> f64 {
        (self.mid_rate / 2.0 - CHANNEL_CUTOFF_HZ - CHANNEL_TRANSITION_HZ).max(0.0)
    }

    pub fn process(&mut self, iq: &[C32], out: &mut Vec<C32>) {
        for &s in iq {
            let (re, im) = self.mixer.mix(s);
            match &mut self.cic {
                None => out.push(C32 {
                    re: re as f32,
                    im: im as f32,
                }),
                Some(cic) => {
                    if let Some(v) = cic.push(re, im) {
                        out.push(v)
                    }
                }
            }
        }
    }
}

/// Second stage: fine shift to the channel (0 for the front's own channel), channel
/// filter + decimation to audio rate, FM discriminator, channel power.
pub struct Back {
    mixer: Option<Mixer>,
    taps: Vec<f32>,
    hist_re: Window,
    hist_im: Window,
    decim: usize,
    phase: usize,
    prev: C32,
    gain: f32,
    pow_sum: f64,
    pow_n: u64,
    pow_ema: f64,
    pow_alpha: f64,
    /// Power averaged over about one frame (67 ms), for the level of a decoded frame.
    pow_frame: f64,
    pow_frame_alpha: f64,
    pow_peak: f64,
    pub audio_rate: f64,
}

impl Back {
    /// `offset_hz`: channel frequency minus the front's shift frequency.
    pub fn new(mid_rate: f64, offset_hz: f64, audio_target: f64) -> Self {
        let decim = (mid_rate / audio_target).round().max(1.0) as usize;
        let audio_rate = mid_rate / decim as f64;
        let taps = if decim == 1 {
            vec![1.0]
        } else {
            let cutoff = CHANNEL_CUTOFF_HZ.min(audio_rate * 0.4);
            let ntaps = ((5.5 * mid_rate / CHANNEL_TRANSITION_HZ) as usize).clamp(15, 2047);
            lowpass(cutoff, mid_rate, ntaps)
        };
        let taps = pad8(&taps);
        Back {
            mixer: (offset_hz != 0.0).then(|| Mixer::new(offset_hz, mid_rate)),
            hist_re: Window::new(taps.len()),
            hist_im: Window::new(taps.len()),
            taps,
            decim,
            phase: 0,
            prev: C32::default(),
            gain: (audio_rate / (TAU * HZ_PER_UNIT)) as f32,
            pow_sum: 0.0,
            pow_n: 0,
            pow_ema: 0.0,
            pow_alpha: 1.0 - (-1.0 / (0.010 * audio_rate)).exp(),
            pow_frame: 0.0,
            pow_frame_alpha: 1.0 - (-1.0 / (0.067 * audio_rate)).exp(),
            pow_peak: 0.0,
            audio_rate,
        }
    }

    /// Current channel power (10 ms average), dBFS.
    pub fn power_now_dbfs(&self) -> f32 {
        db(self.pow_ema)
    }

    /// Channel power over about the last frame (67 ms average), dBFS: the RF level of a
    /// frame that just ended. Unlike the audio level of FM, it falls with distance.
    pub fn power_frame_dbfs(&self) -> f32 {
        db(self.pow_frame)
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

    pub fn process(&mut self, mid: &[C32], audio: &mut Vec<f32>) {
        self.process_with(mid, audio, |_| {});
    }

    /// Like [`Back::process`], also appending the channel power of each audio sample.
    pub fn process_power(&mut self, mid: &[C32], audio: &mut Vec<f32>, power: &mut Vec<f32>) {
        self.process_with(mid, audio, |p| power.push(p as f32));
    }

    fn process_with(&mut self, mid: &[C32], audio: &mut Vec<f32>, mut power: impl FnMut(f64)) {
        for &s in mid {
            let s = match &mut self.mixer {
                None => s,
                Some(m) => {
                    let (re, im) = m.mix(s);
                    C32 {
                        re: re as f32,
                        im: im as f32,
                    }
                }
            };
            self.hist_re.push(s.re);
            self.hist_im.push(s.im);
            self.phase += 1;
            if self.phase < self.decim {
                continue;
            }
            self.phase = 0;
            let y = C32 {
                re: dot8(&self.taps, self.hist_re.get()),
                im: dot8(&self.taps, self.hist_im.get()),
            };
            let p = (y.re * y.re + y.im * y.im) as f64;
            power(p);
            self.pow_sum += p;
            self.pow_n += 1;
            self.pow_ema += (p - self.pow_ema) * self.pow_alpha;
            self.pow_frame += (p - self.pow_frame) * self.pow_frame_alpha;
            self.pow_peak = self.pow_peak.max(self.pow_ema);
            // arg(y * conj(prev))
            let pr = y.re * self.prev.re + y.im * self.prev.im;
            let pi = y.im * self.prev.re - y.re * self.prev.im;
            self.prev = y;
            audio.push(pi.atan2(pr) * self.gain);
        }
    }
}

/// One channel of a wideband capture, producing FM-demodulated audio:
/// a [`Front`] of its own followed by a [`Back`].
pub struct Channel {
    /// Channel frequency minus capture centre frequency, Hz.
    pub offset_hz: f64,
    front: Front,
    back: Back,
    mid: Vec<C32>,
    pub audio_rate: f64,
}

impl Channel {
    /// `audio_target`: wanted audio rate; the real rate is in [`Channel::audio_rate`].
    pub fn new(input_rate: f64, offset_hz: f64, audio_target: f64) -> Self {
        let front = Front::new(input_rate, offset_hz);
        let back = Back::new(front.mid_rate, 0.0, audio_target);
        Channel {
            offset_hz,
            audio_rate: back.audio_rate,
            front,
            back,
            mid: Vec::new(),
        }
    }

    /// Current channel power (10 ms average), dBFS.
    pub fn power_now_dbfs(&self) -> f32 {
        self.back.power_now_dbfs()
    }

    /// Channel power since the last call (None if no samples were processed).
    pub fn take_power(&mut self) -> Option<PowerStats> {
        self.back.take_power()
    }

    pub fn process(&mut self, iq: &[C32], audio: &mut Vec<f32>) {
        self.mid.clear();
        self.front.process(iq, &mut self.mid);
        self.back.process(&self.mid, audio);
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
    fn windowed_filter_equals_the_plain_sum() {
        let x: Vec<f32> = (0..5000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 8) as f32 / (1 << 23) as f32 - 1.0)
            .collect();
        for n in [1, 7, 8, 29, 121, 353] {
            let taps: Vec<f32> = (0..n).map(|i| 1.0 / (i + 1) as f32).collect();
            let padded = pad8(&taps);
            let mut w = Window::new(padded.len());
            for (i, &v) in x.iter().enumerate() {
                w.push(v);
                let plain: f64 = taps
                    .iter()
                    .rev()
                    .zip(x[..=i].iter().rev())
                    .map(|(t, v)| *t as f64 * *v as f64)
                    .sum();
                assert!(
                    (dot8(&padded, w.get()) as f64 - plain).abs() < 1e-5,
                    "{n} {i}"
                );
            }
        }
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

    /// EOT-format frame at `offset` on a 6 MS/s capture, with an FM carrier carrying
    /// other data `neighbour_db` stronger 12.5 kHz below it.
    fn eot_next_to_strong_neighbour(
        f: &crate::eot::EotFrame,
        g: &crate::eot::EotFrame,
        fs: f64,
        offset: f64,
        neighbour_db: f32,
        carrier_err: f64,
    ) -> Vec<C32> {
        let ar = 48_000.0;
        let mut iq = fm_modulate(&eot_audio(f, ar), ar, fs, offset + carrier_err, 3_500.0);
        let other = fm_modulate(&eot_audio(g, ar), ar, fs, offset - 12_500.0, 3_500.0);
        let k = 10f32.powf(neighbour_db / 20.0);
        for (a, b) in iq.iter_mut().zip(other) {
            a.re += k * b.re;
            a.im += k * b.im;
        }
        iq
    }

    fn decode_all(audio: &[f32], rate: f64) -> Vec<crate::Decoded> {
        let mut dec = crate::Decoder::new(rate, crate::Config::default());
        let mut frames = Vec::new();
        dec.process(audio, &mut frames);
        frames
    }

    #[test]
    fn rejects_a_stronger_channel_12k5_away() {
        use crate::eot::EotFrame;
        let f = EotFrame::from_data(0x1_0203_0405);
        let g = EotFrame::from_data(0x0_5a5a_5a5a);
        let fs = 6_000_000.0;
        // wanted signal 1 kHz off its nominal frequency (transmitter tolerance)
        let iq = eot_next_to_strong_neighbour(&f, &g, fs, 2_500_000.0, 10.0, 1_000.0);
        let mut ch = Channel::new(fs, 2_500_000.0, 48_000.0);
        let mut out = Vec::new();
        for c in iq.chunks(65536) {
            ch.process(c, &mut out);
        }
        let frames = decode_all(&out, ch.audio_rate);
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert_eq!(frames[0].frame, crate::Frame::Eot(f));
    }

    #[test]
    fn neighbour_channel_from_a_shared_front() {
        use crate::eot::EotFrame;
        let f = EotFrame::from_data(0x1_0203_0405);
        let g = EotFrame::from_data(0x0_5a5a_5a5a);
        let fs = 6_000_000.0;
        // the neighbour (g) is the weaker one here: 10 dB below f
        let iq = eot_next_to_strong_neighbour(&f, &g, fs, 2_500_000.0, -10.0, 0.0);
        let mut front = Front::new(fs, 2_500_000.0);
        assert!(front.reach_hz() > 50_000.0, "{}", front.reach_hz());
        let mut own = Back::new(front.mid_rate, 0.0, 48_000.0);
        let mut nb = Back::new(front.mid_rate, -12_500.0, 48_000.0);
        let (mut mid, mut a, mut b) = (Vec::new(), Vec::new(), Vec::new());
        for c in iq.chunks(65536) {
            mid.clear();
            front.process(c, &mut mid);
            own.process(&mid, &mut a);
            nb.process(&mid, &mut b);
        }
        let fa = decode_all(&a, own.audio_rate);
        let fb = decode_all(&b, nb.audio_rate);
        assert_eq!(fa.len(), 1, "{fa:?}");
        assert_eq!(fa[0].frame, crate::Frame::Eot(f));
        assert_eq!(fb.len(), 1, "{fb:?}");
        assert_eq!(fb[0].frame, crate::Frame::Eot(g));
    }

    #[test]
    fn frame_mean_gives_the_carrier_offset() {
        use crate::eot::EotFrame;
        let f = EotFrame::from_data(0x1_2345_6789);
        let ar = 48_000.0;
        let fs = 6_000_000.0;
        for err in [-640.0, -25.0, 0.0, 37.0, 410.0] {
            let iq = fm_modulate(&eot_audio(&f, ar), ar, fs, 1_000_000.0 + err, 3_500.0);
            let mut ch = Channel::new(fs, 1_000_000.0, 48_000.0);
            let mut out = Vec::new();
            for c in iq.chunks(65536) {
                ch.process(c, &mut out);
            }
            let frames = decode_all(&out, ch.audio_rate);
            assert_eq!(frames.len(), 1);
            let hz = frames[0].offset_hz as f64;
            assert!(
                (hz - err).abs() < 1.0,
                "carrier {err:+} Hz measured {hz:+.1} Hz"
            );
        }
    }
}
