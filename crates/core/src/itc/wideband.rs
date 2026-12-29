//! Several ITC channels from one wideband capture (for example one RTL-SDR at 2.4 MS/s that
//! covers 220.1-222.0 MHz).
//!
//! The channels share one overlap-save FFT channelizer ([`FftBank`]): one forward FFT of the
//! input per block, then per channel only the bins around it, folded to 48 kS/s, and one small
//! inverse FFT. The low-pass is flat to 11.5 kHz and 70 dB down from 13.5 kHz (about -6 dB at
//! 12.5 kHz), like the filter of the test recordings; a gentler one lost about 1% of their
//! packets. An optional power gate for each channel feeds the
//! [`ItcReceiver`] only while the channel carries a signal (with preroll and hang time), which
//! saves most of the decoding work on quiet channels.

use super::{frame, ItcPacket, ItcReceiver, Mode};
use crate::iq::{dot8, C32};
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

/// Split a decimation into two stages: the second (sharp) one by 2-6, the first by the rest.
fn split_decim(total: usize) -> (usize, usize) {
    for d2 in [5, 4, 6, 3, 2] {
        if total.is_multiple_of(d2) && total / d2 >= 2 {
            return (total / d2, d2);
        }
    }
    (1, total)
}

/// Group delay (input samples) of 0.10.0's down-converter: a Kaiser stage that decimates by
/// `d1`, then the sharp one by `d2`.
fn two_stage_delay(input_rate: f64, decim: usize) -> isize {
    let (d1, _) = split_decim(decim);
    let mid = input_rate / d1 as f64;
    let n2 = kaiser_lowpass(PASS_HZ, STOP_HZ, mid, ATTEN_DB).len();
    let n1 = if d1 > 1 {
        kaiser_lowpass(STOP_HZ, mid - STOP_HZ, input_rate, ATTEN_DB).len()
    } else {
        1
    };
    ((n2 - 1) / 2 * d1 + (n1 - 1) / 2) as isize
}

/// Inverse FFT size per channel: one block gives this many 48 kS/s samples, of which the first
/// `overlap / decim` are discarded. The filter spans about 104 output samples at any input rate
/// (its length grows with the rate), so 384 keeps about 73% of each block.
const BLOCK_OUT: usize = 384;

type Cf = rustfft::num_complex::Complex<f32>;

/// One channel of an [`FftBank`].
struct FftChan {
    /// Channel offset in FFT bins (rounded).
    bin: i64,
    /// What the rounding left, as a rotator at the output rate: (cos, sin) per output sample.
    resid: Option<((f64, f64), (f64, f64))>,
    fold: Vec<Cf>,
}

/// Overlap-save FFT channelizer: one forward FFT of the wideband input per block, then for each
/// channel the bins around its offset times the low-pass response, folded to 48 kS/s, and one
/// small inverse FFT. Mathematically the same as mixing each channel to 0 Hz, filtering with the
/// FIR low-pass and keeping every `decim`-th sample (the folding drops only what the filter
/// already took 70 dB down).
pub struct FftBank {
    n: usize,
    m: usize,
    decim: usize,
    overlap: usize,
    /// Filter response for bins -m/2..m/2 (index k mod m), scaled by 1/n.
    h: Vec<Cf>,
    fwd: std::sync::Arc<dyn rustfft::Fft<f32>>,
    inv: std::sync::Arc<dyn rustfft::Fft<f32>>,
    /// `overlap` samples of history, then up to `n - overlap` new ones.
    buf: Vec<Cf>,
    /// Absolute input index of `buf[0]` (starts negative: zero history).
    start: i64,
    work: Vec<Cf>,
    scratch: Vec<Cf>,
    chans: Vec<FftChan>,
    /// Filter length (taps at the input rate).
    taps: usize,
}

impl FftBank {
    /// `offsets_hz`: each channel's frequency minus the capture's centre. The input rate must be
    /// a multiple of 48 kS/s.
    pub fn new(input_rate: f64, offsets_hz: &[f64]) -> Result<Self, String> {
        let total = input_rate / CHANNEL_RATE;
        if total.fract() != 0.0 || total < 1.0 {
            return Err(format!(
                "ITC needs a sample rate that is a multiple of 48000 S/s (got {input_rate})"
            ));
        }
        let decim = total as usize;
        let mut taps = kaiser_lowpass(PASS_HZ, STOP_HZ, input_rate, ATTEN_DB);
        // zeros on both ends: the group delay of the two FIR stages of 0.10.0, so packet times
        // (and the sample instants, relative to the input) stay as they were
        let pad = two_stage_delay(input_rate, decim) - ((taps.len() - 1) / 2) as isize;
        if pad > 0 && (pad as usize) < taps.len() {
            let pad = pad as usize;
            let mut t = vec![0.0; pad];
            t.extend_from_slice(&taps);
            t.resize(taps.len() + 2 * pad, 0.0);
            taps = t;
        }
        let overlap = (taps.len() - 1).div_ceil(decim) * decim;
        let mut m = BLOCK_OUT;
        while m * decim < 2 * overlap {
            m *= 2;
        }
        let n = m * decim;
        let mut planner = rustfft::FftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(m);
        // response of the zero-padded FIR, kept on the m bins around 0 Hz
        let mut hf: Vec<Cf> = vec![Cf::default(); n];
        for (i, &t) in taps.iter().enumerate() {
            hf[i] = Cf::new(t / n as f32, 0.0);
        }
        fwd.process(&mut hf);
        let h = (0..m)
            .map(|k| {
                let k = if k < m / 2 {
                    k as i64
                } else {
                    k as i64 - m as i64
                };
                hf[k.rem_euclid(n as i64) as usize]
            })
            .collect();
        let scratch_len = fwd
            .get_inplace_scratch_len()
            .max(inv.get_inplace_scratch_len());
        let mut bank = FftBank {
            n,
            m,
            decim,
            overlap,
            h,
            fwd,
            inv,
            buf: vec![Cf::default(); overlap],
            start: -(overlap as i64),
            work: vec![Cf::default(); n],
            scratch: vec![Cf::default(); scratch_len],
            chans: Vec::new(),
            taps: taps.len(),
        };
        for &off in offsets_hz {
            bank.add(off, input_rate);
        }
        Ok(bank)
    }

    /// Add a channel, `offset_hz` from the capture's centre. Its first output sample is
    /// [`FftBank::next_output`].
    fn add(&mut self, offset_hz: f64, input_rate: f64) {
        let bin_hz = input_rate / self.n as f64;
        let bin = (offset_hz / bin_hz).round() as i64;
        let r = offset_hz - bin as f64 * bin_hz;
        let w = -std::f64::consts::TAU * r * self.decim as f64 / input_rate;
        self.chans.push(FftChan {
            bin,
            resid: (r != 0.0).then_some(((1.0, 0.0), (w.cos(), w.sin()))),
            fold: vec![Cf::default(); self.m],
        });
    }

    /// Index of the next output sample of every channel, counted from the start of the input.
    fn next_output(&self) -> u64 {
        ((self.start + self.overlap as i64) / self.decim as i64) as u64
    }

    /// Input samples per output sample.
    pub fn decim(&self) -> usize {
        self.decim
    }

    /// Output sample j represents input sample `j * decim - delay` (filter group delay).
    pub fn delay(&self) -> f64 {
        (self.taps - 1) as f64 / 2.0
    }

    /// Append each channel's new 48 kS/s samples to `out[channel]`.
    pub fn process(&mut self, iq: &[C32], out: &mut [Vec<C32>]) {
        let mut rest = iq;
        while !rest.is_empty() {
            let take = (self.n - self.buf.len()).min(rest.len());
            self.buf
                .extend(rest[..take].iter().map(|z| Cf::new(z.re, z.im)));
            rest = &rest[take..];
            if self.buf.len() == self.n {
                self.block(out);
            }
        }
    }

    fn block(&mut self, out: &mut [Vec<C32>]) {
        let (n, m) = (self.n as i64, self.m as i64);
        self.work.copy_from_slice(&self.buf);
        self.fwd
            .process_with_scratch(&mut self.work, &mut self.scratch);
        let keep_from = self.overlap / self.decim;
        for (c, o) in self.chans.iter_mut().zip(out.iter_mut()) {
            for k in 0..m {
                let kk = if k < m / 2 { k } else { k - m };
                let x = self.work[(kk + c.bin).rem_euclid(n) as usize];
                c.fold[k as usize] = x * self.h[k as usize];
            }
            self.inv
                .process_with_scratch(&mut c.fold, &mut self.scratch);
            // the bin shift mixes relative to buf[0]: rotate to absolute sample time
            let ph =
                -std::f64::consts::TAU * ((c.bin * self.start).rem_euclid(n) as f64) / n as f64;
            let rot = Cf::new(ph.cos() as f32, ph.sin() as f32);
            o.reserve(self.m - keep_from);
            for y in &c.fold[keep_from..] {
                let mut v = y * rot;
                if let Some((z, step)) = &mut c.resid {
                    v *= Cf::new(z.0 as f32, z.1 as f32);
                    *z = (z.0 * step.0 - z.1 * step.1, z.0 * step.1 + z.1 * step.0);
                }
                o.push(C32 { re: v.re, im: v.im });
            }
            if let Some((z, _)) = &mut c.resid {
                let a = (z.0 * z.0 + z.1 * z.1).sqrt();
                *z = (z.0 / a, z.1 / a);
            }
        }
        self.buf.drain(..self.n - self.overlap);
        self.start += n - self.overlap as i64;
    }
}

/// Digital down-converter: one channel of a wideband capture to 48 kS/s (an [`FftBank`] with
/// one channel).
pub struct Ddc {
    bank: FftBank,
    tmp: [Vec<C32>; 1],
    /// Input samples per output sample.
    pub decim: usize,
    /// Output sample j represents input sample `j * decim - delay` (filter group delay).
    pub delay: f64,
}

impl Ddc {
    /// `offset_hz` = channel frequency minus the capture's centre. The input rate must be a
    /// multiple of 48 kS/s.
    pub fn new(input_rate: f64, offset_hz: f64) -> Result<Self, String> {
        let bank = FftBank::new(input_rate, &[offset_hz])?;
        Ok(Ddc {
            decim: bank.decim(),
            delay: bank.delay(),
            bank,
            tmp: [Vec::new()],
        })
    }

    pub fn process(&mut self, iq: &[C32], out: &mut Vec<C32>) {
        self.bank.process(iq, &mut self.tmp);
        out.append(&mut self.tmp[0]);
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
    /// 48 kS/s index of the channel's first sample (0, or later for an added channel).
    first: u64,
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
    fn new(freq_hz: u64, gate: Option<GateConfig>, first: u64) -> Self {
        Channel {
            freq_hz,
            first,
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
        }
    }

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
    fft: FftBank,
    /// The FFT bank's output per channel (reused).
    out48: Vec<Vec<C32>>,
    input_rate: f64,
    center_hz: f64,
    gate: Option<GateConfig>,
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
        let mut bank = ItcBank {
            out48: Vec::new(),
            chans: Vec::new(),
            fft: FftBank::new(input_rate, &[])?,
            input_rate,
            center_hz,
            gate,
        };
        for &f in channels_hz {
            bank.add_channel(f)?;
        }
        Ok(bank)
    }

    /// Decode one more channel from the next block of samples on. An error if it is outside the
    /// capture. Call it between two calls of [`ItcBank::process`]; the other channels do not change.
    pub fn add_channel(&mut self, freq_hz: u64) -> Result<(), String> {
        if !self.reaches(freq_hz) {
            return Err(format!(
                "ITC channel {freq_hz} Hz is outside the capture ({} Hz +- {} Hz)",
                self.center_hz,
                self.input_rate / 2.0
            ));
        }
        let first = self.fft.next_output();
        self.fft
            .add(freq_hz as f64 - self.center_hz, self.input_rate);
        self.chans.push(Channel::new(freq_hz, self.gate, first));
        self.out48.push(Vec::new());
        Ok(())
    }

    /// The whole channel is inside the capture.
    pub fn reaches(&self, freq_hz: u64) -> bool {
        (freq_hz as f64 - self.center_hz).abs() <= self.input_rate / 2.0 - 12_500.0
    }

    pub fn input_rate(&self) -> f64 {
        self.input_rate
    }

    pub fn channels_hz(&self) -> Vec<u64> {
        self.chans.iter().map(|c| c.freq_hz).collect()
    }

    fn convert(fft: &FftBank, c: &Channel, ci: usize, p: ItcPacket, out: &mut Vec<WidePacket>) {
        let input = ((c.first + p.sample) as f64 * fft.decim() as f64 - fft.delay()).max(0.0);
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
        self.fft.process(iq, &mut self.out48);
        for (ci, c) in self.chans.iter_mut().enumerate() {
            std::mem::swap(&mut c.out48, &mut self.out48[ci]);
            c.run(&mut tmp);
            std::mem::swap(&mut c.out48, &mut self.out48[ci]);
            for p in tmp.drain(..) {
                Self::convert(&self.fft, c, ci, p, out);
            }
        }
    }

    /// Decode what is left at the end of the input.
    pub fn finish(&mut self, out: &mut Vec<WidePacket>) {
        let mut tmp = Vec::new();
        for (ci, c) in self.chans.iter_mut().enumerate() {
            c.retire(&mut tmp);
            for p in tmp.drain(..) {
                Self::convert(&self.fft, c, ci, p, out);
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
            assert!(o.len() > 4800 - 384, "{}", o.len()); // whole FFT blocks only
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
    fn fft_bank_output_is_continuous_across_blocks() {
        // a tone in the channel comes out as a clean tone: no phase or level step at block edges
        let off = -918_750.0;
        for (f, chunk) in [(3_000.0, 65_536), (-7_123.0, 10_007)] {
            let x: Vec<C32> = (0..480_000)
                .map(|n| {
                    let w = std::f64::consts::TAU * (off + f) * n as f64 / RATE;
                    C32 {
                        re: w.cos() as f32,
                        im: w.sin() as f32,
                    }
                })
                .collect();
            let mut d = Ddc::new(RATE, off).unwrap();
            let mut o = Vec::new();
            for c in x.chunks(chunk) {
                d.process(c, &mut o);
            }
            let step = std::f64::consts::TAU * f / CHANNEL_RATE;
            let mut worst = 0f64;
            for w in o[500..].windows(2) {
                let (a, b) = (w[0], w[1]);
                let dp =
                    ((b.im * a.re - b.re * a.im) as f64).atan2((b.re * a.re + b.im * a.im) as f64);
                let e = (dp - step + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                    - std::f64::consts::PI;
                worst = worst.max(e.abs());
                assert!(((b.re * b.re + b.im * b.im) as f64 - 1.0).abs() < 1e-3);
            }
            assert!(worst < 1e-3, "phase step {worst} rad at {f} Hz");
        }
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
    fn a_channel_added_later_gives_the_same_packets_and_times() {
        let center = 221_056_250.0;
        let (old, new) = (220_137_500u64, 221_437_500u64);
        let payload: Vec<u8> = (0..43u8).map(|i| i.wrapping_mul(29)).collect();
        let mut wide = vec![C32::default(); (5.0 * RATE) as usize];
        for (f, mode, at_s) in [
            (old, Mode::HR, 0.5),
            (new, Mode::FR, 0.5), // before the channel is added
            (old, Mode::HR, 3.0),
            (new, Mode::FR, 3.2),
        ] {
            let mut w = up(&modulate(&packet_bits(0x70, &payload), mode, 0.0), RATE);
            let start = (at_s * RATE) as usize;
            shift(&mut w, f as f64 - center, RATE, start as u64);
            for (o, s) in wide[start..].iter_mut().zip(&w) {
                o.re += 0.3 * s.re;
                o.im += 0.3 * s.im;
            }
        }
        let mut x: u32 = 12345;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.02
        };
        for s in &mut wide {
            s.re += rnd();
            s.im += rnd();
        }
        for gate in [None, Some(GateConfig::default())] {
            let run = |first: &[u64], add_at: Option<usize>| {
                let mut b = ItcBank::new(RATE, center, first, gate).unwrap();
                let mut out = Vec::new();
                for (i, c) in wide.chunks(65_536).enumerate() {
                    if add_at == Some(i) {
                        b.add_channel(new).unwrap();
                    }
                    b.process(c, &mut out);
                }
                b.finish(&mut out);
                out.retain(|p| p.packet.ok);
                out.sort_by_key(|p| p.sample);
                out.iter()
                    .map(|p| (p.channel_hz, p.sample, p.packet.payload().to_vec()))
                    .collect::<Vec<_>>()
            };
            let all = run(&[old, new], None);
            assert_eq!(all.len(), 4);
            let later = run(&[old], Some(50)); // at 1.4 s
            assert_eq!(later.len(), 3);
            for p in &later {
                // the 10 ms frames start at another sample: allow one 48 kS/s sample
                assert!(
                    all.iter()
                        .any(|a| a.0 == p.0 && a.2 == p.2 && a.1.abs_diff(p.1) <= 50),
                    "{p:?}"
                );
            }
        }
        let mut b = ItcBank::new(RATE, center, &[old], None).unwrap();
        assert!(b.add_channel(217_612_500).is_err());
        assert_eq!(b.channels_hz(), [old]);
    }

    #[test]
    fn rates_that_are_not_a_multiple_of_48k_are_refused() {
        assert!(Ddc::new(1_024_000.0, 0.0).is_err());
        assert!(Ddc::new(1_536_000.0, 100_000.0).is_ok());
        assert!(ItcBank::new(RATE, 221e6, &[223_000_000], None).is_err());
    }
}
