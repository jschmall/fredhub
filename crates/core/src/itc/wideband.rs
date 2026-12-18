//! Several ITC channels from one wideband capture (for example one RTL-SDR at 2.4 MS/s that
//! covers 220.1-222.0 MHz).
//!
//! Each channel has its own digital down-converter: a mixer (an exact table of the local
//! oscillator when the offset allows it), then two decimating FIR low-pass stages to 48 kS/s,
//! for example /10 then /5 from 2.4 MS/s. The second stage is flat to 11.5 kHz and 70 dB down
//! from 13.5 kHz (about -6 dB at 12.5 kHz), like the filter of the test recordings; a gentler
//! one lost about 1% of their packets. An optional power gate for each channel feeds the
//! [`ItcReceiver`] only while the channel carries a signal (with preroll and hang time), which
//! saves most of the decoding work on quiet channels.

use super::{frame, ItcPacket, ItcReceiver, Mode};
use crate::iq::C32;
use std::collections::VecDeque;

/// Sample rate of each channel after the down-converter.
pub const CHANNEL_RATE: f64 = 48_000.0;
/// Second stage: flat to here ...
const PASS_HZ: f64 = 11_500.0;
/// ... and at least `ATTEN_DB` down from here (about -6 dB at 12.5 kHz).
const STOP_HZ: f64 = 13_500.0;
const ATTEN_DB: f64 = 70.0;

/// Modified Bessel function of the first kind, order 0.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-12 * sum {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

/// Kaiser-window low-pass taps (odd length, unity DC gain): flat to `pass_hz`, at least
/// `atten_db` down from `stop_hz`.
pub fn kaiser_lowpass(pass_hz: f64, stop_hz: f64, rate: f64, atten_db: f64) -> Vec<f32> {
    use std::f64::consts::{PI, TAU};
    let dw = TAU * (stop_hz - pass_hz) / rate;
    let n = (((atten_db - 8.0) / (2.285 * dw)).ceil() as usize + 1) | 1;
    let beta = if atten_db > 50.0 {
        0.1102 * (atten_db - 8.7)
    } else if atten_db >= 21.0 {
        0.5842 * (atten_db - 21.0).powf(0.4) + 0.07886 * (atten_db - 21.0)
    } else {
        0.0
    };
    let fc = (pass_hz + stop_hz) / 2.0 / rate;
    let mid = (n / 2) as f64;
    let i0b = bessel_i0(beta);
    let mut h: Vec<f64> = (0..n)
        .map(|i| {
            let x = i as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (TAU * fc * x).sin() / (PI * x)
            };
            let r = x / mid;
            sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0b
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h.into_iter().map(|v| v as f32).collect()
}

/// Dot product of two slices whose length is a multiple of 8 (eight accumulators, so the
/// compiler can use SIMD without reordering a single sum).
#[inline]
fn dot8(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            acc[i] += x[i] * y[i];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// Decimating FIR on split real/imaginary buffers.
struct Decim {
    /// Taps in time order (oldest first), zero-padded at the old end to a multiple of 8.
    rev: Vec<f32>,
    d: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Start of the next output's window in `re`/`im`.
    next: usize,
}

impl Decim {
    fn new(taps: &[f32], d: usize) -> Self {
        let n = taps.len().div_ceil(8) * 8;
        let mut rev = vec![0.0; n - taps.len()];
        rev.extend(taps.iter().rev());
        // n - 1 zeros of history: output m ends at input sample m * d
        Decim {
            re: vec![0.0; n - 1],
            im: vec![0.0; n - 1],
            rev,
            d,
            next: 0,
        }
    }

    fn run(&mut self, out_re: &mut Vec<f32>, out_im: &mut Vec<f32>) {
        let n = self.rev.len();
        while self.next + n <= self.re.len() {
            out_re.push(dot8(&self.rev, &self.re[self.next..self.next + n]));
            out_im.push(dot8(&self.rev, &self.im[self.next..self.next + n]));
            self.next += self.d;
        }
        let drop = self.next.min(self.re.len());
        self.re.drain(..drop);
        self.im.drain(..drop);
        self.next -= drop;
    }
}

/// Local oscillator e^(-j 2 pi f n / rate).
enum Lo {
    /// One period, when it is short (offsets on a 6.25 kHz grid at 2.4 MS/s repeat every 384).
    Table {
        re: Vec<f32>,
        im: Vec<f32>,
        pos: usize,
    },
    /// Recursive rotator, renormalised every block.
    Rot { z: (f64, f64), step: (f64, f64) },
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

impl Lo {
    fn new(rate: f64, offset_hz: f64) -> Self {
        use std::f64::consts::TAU;
        let w = -TAU * offset_hz / rate;
        let exact = rate.fract() == 0.0 && offset_hz.fract() == 0.0;
        let period = if exact {
            let r = rate as u64;
            r / gcd(r, offset_hz.abs() as u64).max(1)
        } else {
            u64::MAX
        };
        if period <= 1 << 16 {
            let p = period as usize;
            let ph = |n: usize| w * (n as f64);
            Lo::Table {
                re: (0..p).map(|n| ph(n).cos() as f32).collect(),
                im: (0..p).map(|n| ph(n).sin() as f32).collect(),
                pos: 0,
            }
        } else {
            Lo::Rot {
                z: (1.0, 0.0),
                step: (w.cos(), w.sin()),
            }
        }
    }

    fn mix(&mut self, iq: &[C32], re: &mut Vec<f32>, im: &mut Vec<f32>) {
        re.reserve(iq.len());
        im.reserve(iq.len());
        match self {
            Lo::Table {
                re: lr,
                im: li,
                pos,
            } => {
                let p = lr.len();
                let mut k = *pos;
                for x in iq {
                    let (c, s) = (lr[k], li[k]);
                    re.push(x.re * c - x.im * s);
                    im.push(x.re * s + x.im * c);
                    k += 1;
                    if k == p {
                        k = 0;
                    }
                }
                *pos = k;
            }
            Lo::Rot { z, step } => {
                for x in iq {
                    let (c, s) = (z.0 as f32, z.1 as f32);
                    re.push(x.re * c - x.im * s);
                    im.push(x.re * s + x.im * c);
                    *z = (z.0 * step.0 - z.1 * step.1, z.0 * step.1 + z.1 * step.0);
                }
                let m = (z.0 * z.0 + z.1 * z.1).sqrt();
                *z = (z.0 / m, z.1 / m);
            }
        }
    }
}

/// Split a decimation into two stages: the second (sharp) one by 2-6, the first by the rest.
fn split_decim(total: usize) -> (usize, usize) {
    for d2 in [5, 4, 6, 3, 2] {
        if total % d2 == 0 && total / d2 >= 2 {
            return (total / d2, d2);
        }
    }
    (1, total)
}

/// Digital down-converter: one channel of a wideband capture to 48 kS/s.
pub struct Ddc {
    lo: Lo,
    s1: Option<Decim>,
    s2: Decim,
    tmp_re: Vec<f32>,
    tmp_im: Vec<f32>,
    /// Input samples per output sample.
    pub decim: usize,
    /// Output sample j represents input sample `j * decim - delay` (filter group delay).
    pub delay: f64,
}

impl Ddc {
    /// `offset_hz` = channel frequency minus the capture's centre. The input rate must be a
    /// multiple of 48 kS/s.
    pub fn new(input_rate: f64, offset_hz: f64) -> Result<Self, String> {
        let total = input_rate / CHANNEL_RATE;
        if total.fract() != 0.0 || total < 1.0 {
            return Err(format!(
                "ITC needs a sample rate that is a multiple of 48000 S/s (got {input_rate})"
            ));
        }
        let total = total as usize;
        let (d1, d2) = split_decim(total);
        let mid_rate = input_rate / d1 as f64;
        let s1 = (d1 > 1).then(|| {
            let taps = kaiser_lowpass(STOP_HZ, mid_rate - STOP_HZ, input_rate, ATTEN_DB);
            (Decim::new(&taps, d1), taps.len())
        });
        let t2 = kaiser_lowpass(PASS_HZ, STOP_HZ, mid_rate, ATTEN_DB);
        let delay = (t2.len() - 1) as f64 / 2.0 * d1 as f64
            + s1.as_ref().map_or(0.0, |(_, n)| (*n - 1) as f64 / 2.0);
        Ok(Ddc {
            lo: Lo::new(input_rate, offset_hz),
            s1: s1.map(|(d, _)| d),
            s2: Decim::new(&t2, d2),
            tmp_re: Vec::new(),
            tmp_im: Vec::new(),
            decim: total,
            delay,
        })
    }

    pub fn process(&mut self, iq: &[C32], out: &mut Vec<C32>) {
        let (mut ore, mut oim) = (Vec::new(), Vec::new());
        match &mut self.s1 {
            Some(s1) => {
                self.lo.mix(iq, &mut s1.re, &mut s1.im);
                s1.run(&mut self.s2.re, &mut self.s2.im);
            }
            None => self.lo.mix(iq, &mut self.s2.re, &mut self.s2.im),
        }
        std::mem::swap(&mut ore, &mut self.tmp_re);
        std::mem::swap(&mut oim, &mut self.tmp_im);
        ore.clear();
        oim.clear();
        self.s2.run(&mut ore, &mut oim);
        out.extend(ore.iter().zip(&oim).map(|(&re, &im)| C32 { re, im }));
        self.tmp_re = ore;
        self.tmp_im = oim;
    }
}

/// Polyphase interpolator by `up` (test and simulation helper: makes wideband IQ from 48 kS/s
/// channel recordings). Taps with unity DC gain are scaled by `up`.
pub struct Interp {
    phases: Vec<Vec<f32>>,
    hist_re: Vec<f32>,
    hist_im: Vec<f32>,
}

impl Interp {
    pub fn new(taps: &[f32], up: usize) -> Self {
        let per = taps.len().div_ceil(up).div_ceil(8) * 8;
        // phase p uses taps p, p+up, ... ; stored oldest first to match the history window
        let phases = (0..up)
            .map(|p| {
                let mut v: Vec<f32> = (0..per)
                    .map(|j| taps.get(p + j * up).map_or(0.0, |t| t * up as f32))
                    .collect();
                v.reverse();
                v
            })
            .collect();
        Interp {
            phases,
            hist_re: vec![0.0; per - 1],
            hist_im: vec![0.0; per - 1],
        }
    }

    pub fn process(&mut self, x: &[C32], out: &mut Vec<C32>) {
        let per = self.phases[0].len();
        for s in x {
            self.hist_re.push(s.re);
            self.hist_im.push(s.im);
            let k = self.hist_re.len() - per;
            for ph in &self.phases {
                out.push(C32 {
                    re: dot8(ph, &self.hist_re[k..]),
                    im: dot8(ph, &self.hist_im[k..]),
                });
            }
            if self.hist_re.len() > 4096 {
                let drop = self.hist_re.len() - (per - 1);
                self.hist_re.drain(..drop);
                self.hist_im.drain(..drop);
            }
        }
    }
}

/// 48 kS/s channel -> `rate` (a multiple of 48 kS/s), the inverse of [`Ddc`]'s filters.
/// Test and simulation helper; returns the interpolators to chain.
pub fn upsampler(rate: f64) -> Vec<Interp> {
    let total = (rate / CHANNEL_RATE).round() as usize;
    let (d1, d2) = split_decim(total);
    let mid = CHANNEL_RATE * d2 as f64;
    let mut v = vec![Interp::new(
        &kaiser_lowpass(STOP_HZ, CHANNEL_RATE - STOP_HZ, mid, ATTEN_DB),
        d2,
    )];
    if d1 > 1 {
        v.push(Interp::new(
            &kaiser_lowpass(STOP_HZ, mid - STOP_HZ, rate, ATTEN_DB),
            d1,
        ));
    }
    v
}

/// Power gate settings (like the squelch of the test recordings).
#[derive(Debug, Clone, Copy)]
pub struct GateConfig {
    /// Opens when a 10 ms frame is this far over the noise floor, dB.
    pub open_db: f32,
    /// Stays open while frames are this far over the floor, dB.
    pub close_db: f32,
    /// Signal before the opening frame that is decoded too, seconds.
    pub preroll_s: f64,
    /// Closes after this long below `close_db`, seconds.
    pub hang_s: f64,
}

impl Default for GateConfig {
    fn default() -> Self {
        GateConfig {
            open_db: 10.0,
            close_db: 6.0,
            preroll_s: 0.3,
            hang_s: 0.5,
        }
    }
}

const FRAME: usize = 480; // 10 ms at 48 kS/s
const WARMUP_FRAMES: u64 = 20;
const FLOOR_UP_S: f64 = 10.0;
const FLOOR_DOWN_S: f64 = 0.5;
/// After this long open, a floor below the quietest frame of that time is raised to it (the
/// floor was wrong, e.g. the noise rose), so a gate can't stay open for ever.
const REFLOOR_S: f64 = 60.0;
/// Frame powers kept for packet levels.
const LEVEL_FRAMES: usize = 400;

fn db(p: f64) -> f32 {
    (10.0 * p.max(1e-20).log10()) as f32
}

/// One packet with a good header from a wideband channel.
#[derive(Debug, Clone)]
pub struct WidePacket {
    /// Index into the bank's channel list.
    pub channel: usize,
    pub channel_hz: u64,
    /// Input (wideband) sample index of the start of the sync word.
    pub sample: u64,
    /// Mean channel power over the packet, dBFS.
    pub level_dbfs: f32,
    pub packet: ItcPacket,
}

/// Counters for one channel.
#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
pub struct ChannelStats {
    /// 48 kS/s samples seen.
    pub samples: u64,
    /// Samples given to the receiver (all of them without a gate).
    pub decoded_samples: u64,
    pub gate_opens: u64,
    pub syncs: u64,
    pub headers: u64,
    pub packets_ok: u64,
    pub crc_fail: u64,
    pub floor_dbfs: f32,
}

struct Segment {
    rx: ItcReceiver,
    /// Channel sample index of the first sample given to `rx`.
    start: u64,
}

struct Channel {
    freq_hz: u64,
    ddc: Ddc,
    gate: Option<GateConfig>,
    seg: Option<Segment>,
    /// Samples of the frame being collected.
    frame: Vec<C32>,
    /// Recent samples for the preroll (gate only).
    pre: VecDeque<C32>,
    frames_seen: u64,
    floor_db: Option<f32>,
    quiet: usize,
    open_frames: u64,
    open_min_db: f32,
    /// (frame index, mean power) of recent frames.
    levels: VecDeque<(u64, f64)>,
    stats: ChannelStats,
    done: super::demod::RateStats,
    out48: Vec<C32>,
    found: Vec<ItcPacket>,
}

impl Channel {
    fn level(&self, start: u64, mode: Mode, len: u16) -> f32 {
        let bits = 64 + 48 + 8 * frame::air_bytes(len as usize) as u64;
        let dur = (bits as f64 / 2.0 / mode.symbol_rate() * CHANNEL_RATE) as u64;
        let (a, b) = (start / FRAME as u64, (start + dur) / FRAME as u64);
        let (mut sum, mut n) = (0.0, 0);
        for &(i, p) in &self.levels {
            if i >= a && i <= b {
                sum += p;
                n += 1;
            }
        }
        if n == 0 {
            -200.0
        } else {
            db(sum / n as f64)
        }
    }

    fn feed(seg: &mut Segment, x: &[C32], out: &mut Vec<ItcPacket>, stats: &mut ChannelStats) {
        seg.rx.process(x, out);
        stats.decoded_samples += x.len() as u64;
    }

    fn retire(&mut self, out: &mut Vec<ItcPacket>) {
        if let Some(mut seg) = self.seg.take() {
            let n = out.len();
            seg.rx.finish(out);
            Self::fix_times(&mut out[n..], seg.start);
            let s = seg.rx.stats();
            self.done.syncs += s.hr.syncs + s.fr.syncs;
            self.done.headers += s.hr.headers + s.fr.headers;
            self.done.packets_ok += s.hr.packets_ok + s.fr.packets_ok;
            self.done.crc_fail += s.hr.crc_fail + s.fr.crc_fail;
        }
    }

    /// Receiver sample index -> channel sample index.
    fn fix_times(out: &mut [ItcPacket], start: u64) {
        for p in out {
            p.sample += start;
        }
    }

    /// Process the channel's new 48 kS/s samples in `out48`.
    fn run(&mut self, out: &mut Vec<ItcPacket>) {
        let x = std::mem::take(&mut self.out48);
        let mut found = std::mem::take(&mut self.found);
        for &s in &x {
            self.frame.push(s);
            if self.frame.len() == FRAME {
                self.end_frame(&mut found);
            }
        }
        out.append(&mut found);
        self.found = found;
        self.out48 = x;
        self.out48.clear();
    }

    fn end_frame(&mut self, found: &mut Vec<ItcPacket>) {
        let frame = std::mem::take(&mut self.frame);
        let p = frame
            .iter()
            .map(|z| (z.re * z.re + z.im * z.im) as f64)
            .sum::<f64>()
            / FRAME as f64;
        let idx = self.frames_seen;
        self.frames_seen += 1;
        self.stats.samples += FRAME as u64;
        self.levels.push_back((idx, p));
        if self.levels.len() > LEVEL_FRAMES {
            self.levels.pop_front();
        }
        let pdb = db(p);
        let frame_start = idx * FRAME as u64;
        let Some(g) = self.gate else {
            let seg = self.seg.get_or_insert_with(|| Segment {
                rx: ItcReceiver::new(CHANNEL_RATE),
                start: 0,
            });
            // start is 0: times are already absolute
            Self::feed(seg, &frame, found, &mut self.stats);
            self.frame = frame;
            self.frame.clear();
            return;
        };
        let keep = (g.preroll_s * CHANNEL_RATE) as usize;
        let floor = *self.floor_db.get_or_insert(pdb);
        self.stats.floor_dbfs = floor;
        if idx < WARMUP_FRAMES {
            self.floor_db = Some(floor + (pdb - floor) * 0.2);
        } else if self.seg.is_none() {
            if pdb > floor + g.open_db {
                // open: decode the preroll, then this frame
                let start = frame_start - self.pre.len() as u64;
                let mut seg = Segment {
                    rx: ItcReceiver::new(CHANNEL_RATE),
                    start,
                };
                let n = found.len();
                let (a, b) = self.pre.as_slices();
                Self::feed(&mut seg, a, found, &mut self.stats);
                Self::feed(&mut seg, b, found, &mut self.stats);
                Self::feed(&mut seg, &frame, found, &mut self.stats);
                Self::fix_times(&mut found[n..], start);
                self.seg = Some(seg);
                self.stats.gate_opens += 1;
                self.quiet = 0;
                self.open_frames = 0;
                self.open_min_db = pdb;
            } else {
                // the floor falls quickly but rises slowly, so a carrier's ramp-up is not absorbed
                let tau = if pdb < floor {
                    FLOOR_DOWN_S
                } else {
                    FLOOR_UP_S
                };
                let a = 1.0 - (-(FRAME as f64) / (tau * CHANNEL_RATE)).exp();
                self.floor_db = Some(floor + (pdb - floor) * a as f32);
            }
        } else {
            let seg = self.seg.as_mut().unwrap();
            let n = found.len();
            Self::feed(seg, &frame, found, &mut self.stats);
            let start = seg.start;
            Self::fix_times(&mut found[n..], start);
            self.quiet = if pdb > floor + g.close_db {
                0
            } else {
                self.quiet + FRAME
            };
            self.open_frames += 1;
            self.open_min_db = self.open_min_db.min(pdb);
            if self.open_frames as f64 * FRAME as f64 >= REFLOOR_S * CHANNEL_RATE {
                if self.open_min_db > floor {
                    self.floor_db = Some(self.open_min_db);
                }
                self.open_frames = 0;
                self.open_min_db = pdb;
            }
            if self.quiet as f64 >= g.hang_s * CHANNEL_RATE {
                self.retire(found);
            }
        }
        self.pre.extend(&frame);
        while self.pre.len() > keep {
            self.pre.pop_front();
        }
        self.frame = frame;
        self.frame.clear();
    }
}

/// ITC receivers for a list of channels in one wideband capture.
pub struct ItcBank {
    chans: Vec<Channel>,
    input_rate: f64,
}

impl ItcBank {
    /// `channels_hz`: channel centres; `center_hz`: the capture's centre (after any frequency
    /// correction done by the SDR). `gate`: None decodes every sample.
    pub fn new(
        input_rate: f64,
        center_hz: f64,
        channels_hz: &[u64],
        gate: Option<GateConfig>,
    ) -> Result<Self, String> {
        Ddc::new(input_rate, 0.0)?; // the rate first: a clearer error than a channel range
        let mut chans = Vec::new();
        for &f in channels_hz {
            let offset = f as f64 - center_hz;
            if offset.abs() > input_rate / 2.0 - 12_500.0 {
                return Err(format!(
                    "ITC channel {f} Hz is outside the capture ({center_hz} Hz +- {} Hz)",
                    input_rate / 2.0
                ));
            }
            chans.push(Channel {
                freq_hz: f,
                ddc: Ddc::new(input_rate, offset)?,
                gate,
                seg: None,
                frame: Vec::with_capacity(FRAME),
                pre: VecDeque::new(),
                frames_seen: 0,
                floor_db: None,
                quiet: 0,
                open_frames: 0,
                open_min_db: 0.0,
                levels: VecDeque::new(),
                stats: ChannelStats::default(),
                done: Default::default(),
                out48: Vec::new(),
                found: Vec::new(),
            });
        }
        Ok(ItcBank { chans, input_rate })
    }

    pub fn input_rate(&self) -> f64 {
        self.input_rate
    }

    pub fn channels_hz(&self) -> Vec<u64> {
        self.chans.iter().map(|c| c.freq_hz).collect()
    }

    fn convert(c: &Channel, ci: usize, p: ItcPacket, out: &mut Vec<WidePacket>) {
        let input = (p.sample as f64 * c.ddc.decim as f64 - c.ddc.delay).max(0.0);
        out.push(WidePacket {
            channel: ci,
            channel_hz: c.freq_hz,
            sample: input.round() as u64,
            level_dbfs: c.level(p.sample, p.mode, p.len),
            packet: p,
        });
    }

    /// Decode a block of wideband samples; packets (good header, CRC good or not) are appended.
    pub fn process(&mut self, iq: &[C32], out: &mut Vec<WidePacket>) {
        let mut tmp = Vec::new();
        for (ci, c) in self.chans.iter_mut().enumerate() {
            let mut o = std::mem::take(&mut c.out48);
            c.ddc.process(iq, &mut o);
            c.out48 = o;
            c.run(&mut tmp);
            for p in tmp.drain(..) {
                Self::convert(c, ci, p, out);
            }
        }
    }

    /// Decode what is left at the end of the input.
    pub fn finish(&mut self, out: &mut Vec<WidePacket>) {
        let mut tmp = Vec::new();
        for (ci, c) in self.chans.iter_mut().enumerate() {
            c.retire(&mut tmp);
            for p in tmp.drain(..) {
                Self::convert(c, ci, p, out);
            }
        }
    }

    /// Counters for each channel, in the order given to [`ItcBank::new`].
    pub fn stats(&self) -> Vec<ChannelStats> {
        self.chans
            .iter()
            .map(|c| {
                let mut s = c.stats;
                let mut d = c.done;
                if let Some(seg) = &c.seg {
                    let r = seg.rx.stats();
                    d.syncs += r.hr.syncs + r.fr.syncs;
                    d.headers += r.hr.headers + r.fr.headers;
                    d.packets_ok += r.hr.packets_ok + r.fr.packets_ok;
                    d.crc_fail += r.hr.crc_fail + r.fr.crc_fail;
                }
                s.syncs = d.syncs;
                s.headers = d.headers;
                s.packets_ok = d.packets_ok;
                s.crc_fail = d.crc_fail;
                s
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{modulate, packet_bits};
    use super::*;

    const RATE: f64 = 2_400_000.0;

    fn up(x: &[C32], rate: f64) -> Vec<C32> {
        let mut cur = x.to_vec();
        for mut st in upsampler(rate) {
            let mut o = Vec::new();
            st.process(&cur, &mut o);
            cur = o;
        }
        cur
    }

    fn shift(x: &mut [C32], f: f64, rate: f64, start: u64) {
        for (n, s) in x.iter_mut().enumerate() {
            let w = std::f64::consts::TAU * f * ((start + n as u64) as f64) / rate;
            let (sn, cs) = (w.sin() as f32, w.cos() as f32);
            *s = C32 {
                re: s.re * cs - s.im * sn,
                im: s.re * sn + s.im * cs,
            };
        }
    }

    fn power(x: &[C32]) -> f64 {
        x.iter()
            .map(|z| (z.re * z.re + z.im * z.im) as f64)
            .sum::<f64>()
            / x.len() as f64
    }

    #[test]
    fn ddc_passes_its_channel_and_rejects_the_neighbour() {
        let tone = |f: f64| -> Vec<C32> {
            (0..240_000)
                .map(|n| {
                    let w = std::f64::consts::TAU * f * n as f64 / RATE;
                    C32 {
                        re: w.cos() as f32,
                        im: w.sin() as f32,
                    }
                })
                .collect()
        };
        let off = -918_750.0;
        let gain = |f: f64| {
            let mut d = Ddc::new(RATE, off).unwrap();
            let mut o = Vec::new();
            d.process(&tone(f), &mut o);
            assert_eq!(o.len(), 4800);
            10.0 * power(&o[1000..]).log10()
        };
        assert!(gain(off + 3_000.0).abs() < 0.1);
        assert!(gain(off - 9_000.0).abs() < 0.1);
        assert!((gain(off + 12_500.0) + 6.0).abs() < 1.5);
        assert!(gain(off + 25_000.0) < -65.0);
        assert!(gain(off - 25_000.0) < -65.0);
        // an alias of the first stage (240 kHz away) is rejected too
        assert!(gain(off + 240_000.0) < -65.0);
    }

    #[test]
    fn upsampler_roundtrip_keeps_level_and_time() {
        // a 2 ms pulse at 48k, through upsampler and Ddc, comes back at the same time
        let mut x = vec![C32::default(); 4800];
        for s in &mut x[2000..2096] {
            s.re = 1.0;
        }
        let wide = up(&x, RATE);
        assert_eq!(wide.len(), x.len() * 50);
        let mut d = Ddc::new(RATE, 0.0).unwrap();
        let mut o = Vec::new();
        d.process(&wide, &mut o);
        let centre = |v: &[C32]| {
            let (mut a, mut w) = (0.0, 0.0);
            for (i, z) in v.iter().enumerate() {
                let p = (z.re * z.re + z.im * z.im) as f64;
                a += p * i as f64;
                w += p;
            }
            a / w
        };
        // in: 2047.5 at 48k; the upsampler delays, the Ddc reports its own delay
        let up_delay: f64 = {
            let total = 50usize;
            let (d1, d2) = split_decim(total);
            let mid = CHANNEL_RATE * d2 as f64;
            let n2 = kaiser_lowpass(STOP_HZ, CHANNEL_RATE - STOP_HZ, mid, ATTEN_DB).len();
            let n1 = kaiser_lowpass(STOP_HZ, mid - STOP_HZ, RATE, ATTEN_DB).len();
            (n2 - 1) as f64 / 2.0 * d1 as f64 + (n1 - 1) as f64 / 2.0
        };
        let c_wide = centre(&wide);
        assert!((c_wide - up_delay - 2047.5 * 50.0).abs() < 60.0, "{c_wide}");
        let c_out = centre(&o) * 50.0 - d.delay;
        assert!((c_out - c_wide).abs() < 60.0, "{c_out} {c_wide}");
    }

    #[test]
    fn bank_decodes_packets_on_two_channels_with_gate() {
        let center = 221_056_250.0;
        let chans = [220_112_500u64, 220_137_500, 221_762_500];
        let payload: Vec<u8> = (0..43u8).map(|i| i.wrapping_mul(29)).collect();
        // 3 s of quiet, packet on ch0 (FR), 1 s later on ch2 (HR), same time on ch1 (HR)
        let n = (6.0 * RATE) as usize;
        let mut wide = vec![C32::default(); n];
        let mut put = |ch: usize, mode: Mode, at_s: f64, amp: f32| {
            let x = modulate(&packet_bits(0x70, &payload), mode, 0.0);
            let mut w = up(&x, RATE);
            let start = (at_s * RATE) as usize;
            shift(&mut w, chans[ch] as f64 - center, RATE, start as u64);
            for (i, s) in w.iter().enumerate() {
                wide[start + i].re += amp * s.re;
                wide[start + i].im += amp * s.im;
            }
        };
        put(0, Mode::FR, 3.0, 0.3);
        put(2, Mode::HR, 4.0, 0.3);
        put(1, Mode::HR, 4.0, 0.3);
        // noise
        let mut x: u32 = 99;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) - 0.5
        };
        for s in &mut wide {
            s.re += 0.02 * rnd();
            s.im += 0.02 * rnd();
        }
        for gate in [Some(GateConfig::default()), None] {
            let mut bank = ItcBank::new(RATE, center, &chans, gate).unwrap();
            let mut out = Vec::new();
            for c in wide.chunks(65_536) {
                bank.process(c, &mut out);
            }
            bank.finish(&mut out);
            let ok: Vec<_> = out.iter().filter(|p| p.packet.ok).collect();
            assert_eq!(ok.len(), 3, "{gate:?}: {out:?}");
            for p in &ok {
                assert_eq!(p.packet.payload(), &payload[..]);
                assert!(p.level_dbfs > -30.0, "{}", p.level_dbfs);
            }
            let by = |c: usize| ok.iter().find(|p| p.channel == c).unwrap();
            assert_eq!(by(0).packet.mode, Mode::FR);
            assert_eq!(by(2).packet.mode, Mode::HR);
            // modulate() starts the sync after 64 silent + 8 idle symbols at 192k, then the
            // upsampler's delay; within a few samples at 48k of that
            for (c, at, mode) in [(0, 3.0, Mode::FR), (2, 4.0, Mode::HR)] {
                let sps = 192_000.0 / mode.symbol_rate();
                let lead_192k = 64.0 * sps + 8.0 * sps;
                let expect = at * RATE + lead_192k / 4.0 * 50.0;
                let got = by(c).sample as f64;
                assert!(
                    (got - expect).abs() < 0.0015 * RATE,
                    "ch{c}: sample {got} expected about {expect}"
                );
            }
            let st = bank.stats();
            if gate.is_some() {
                // the gate decoded only a small part of the 6 s
                for s in &st {
                    assert!(s.decoded_samples < s.samples / 2, "{s:?}");
                }
                assert!(st[0].gate_opens >= 1);
            } else {
                assert!(st.iter().all(|s| s.decoded_samples == s.samples));
            }
        }
    }

    #[test]
    fn rates_that_are_not_a_multiple_of_48k_are_refused() {
        assert!(Ddc::new(1_024_000.0, 0.0).is_err());
        assert!(Ddc::new(1_536_000.0, 100_000.0).is_ok());
        assert!(ItcBank::new(RATE, 221e6, &[223_000_000], None).is_err());
    }
}
