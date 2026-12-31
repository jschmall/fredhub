//! pi/4-DQPSK demodulator and sync search for one symbol rate.
//!
//! The input (complex baseband, one 25 kHz channel) is interpolated to 12 samples per symbol.
//! Each sample is differentially detected against the sample one symbol earlier
//! (z = s[n] * conj(s[n-12])), which gives a bit stream for each of the 12 sample phases. Phase
//! advance -> dibit (first bit first): +pi/4 00, +3pi/4 01, -pi/4 10, -3pi/4 11, so the first
//! bit is 1 when Im z < 0 and the second when Re z < 0. The 64-bit sync is searched in every
//! phase (up to [`SYNC_MAX_ERRORS`] bit errors); the best phase around a hit decodes the header and body.
//!
//! The body is detected coherently first: the sync and the decoded header are known symbols, which
//! give the carrier phase, and each symbol is then compared with the decided symbol before it, not
//! with the noisy sample (see [`Demod::coherent`]). The differential bits are the second try.

use super::conv::{encode_tailbiting, viterbi_tailbiting};
use super::frame::{self, Header, SYNC};
use super::{ItcPacket, Mode};
use crate::iq::{lowpass, C32};

pub const SPS: usize = 12;
const SYNC_SYMS: usize = 32;
const HEADER_SYMS: usize = 24;
/// Bit errors accepted in the 64-bit sync. The header check, RS and the CRC follow, so false syncs
/// cost little.
pub const SYNC_MAX_ERRORS: u32 = 10;
const TAPS_PER_PHASE: usize = 16;
const PRE_TAPS_48K: usize = 49;
/// Carrier loop of the coherent detector: share of the phase error taken over per symbol, and
/// share that goes into the frequency.
const LOOP_PHASE: f32 = 0.1;
const LOOP_FREQ: f32 = 0.003;

fn cmul_conj(a: C32, b: C32) -> C32 {
    C32 {
        re: a.re * b.re + a.im * b.im,
        im: a.im * b.re - a.re * b.im,
    }
}

fn rot(z: C32, c: C32) -> C32 {
    C32 {
        re: z.re * c.re - z.im * c.im,
        im: z.re * c.im + z.im * c.re,
    }
}

/// Unit phasor of an angle.
fn phasor(a: f32) -> C32 {
    C32 {
        re: a.cos(),
        im: a.sin(),
    }
}

fn dibit(z: C32) -> u64 {
    ((z.im < 0.0) as u64) << 1 | (z.re < 0.0) as u64
}

/// Ideal differential phasor for a dibit.
fn ideal(d: u64) -> C32 {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    C32 {
        re: if d & 1 != 0 { -s } else { s },
        im: if d & 2 != 0 { -s } else { s },
    }
}

#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
pub struct RateStats {
    pub syncs: u64,
    pub headers: u64,
    pub packets_ok: u64,
    pub crc_fail: u64,
}

pub struct Demod {
    mode: Mode,
    up: usize,
    taps: Vec<f32>,
    hist: Vec<C32>,
    /// Channel filter at the input rate (cutoff per symbol rate).
    pre: Vec<f32>,
    pre_hist: Vec<C32>,
    buf: Vec<C32>,
    /// Absolute (interpolated) index of buf[0].
    base: u64,
    pos: usize,
    quiet_until: usize,
    pending: Option<usize>,
    /// Buffer index that the pending packet waits for: it is not tried again before.
    need: usize,
    regs: [u64; SPS],
    delay: f64,
    pub stats: RateStats,
}

impl Demod {
    pub fn new(mode: Mode, sample_rate: f64) -> Self {
        let out_rate = mode.symbol_rate() * SPS as f64;
        let up = (out_rate / sample_rate).round() as usize;
        assert!(
            up >= 1 && (up as f64 * sample_rate - out_rate).abs() < 1e-6,
            "ITC needs an input rate that divides {out_rate} S/s (48 kS/s works)"
        );
        let n = up * TAPS_PER_PHASE;
        let mut taps = lowpass(14_000.0, out_rate, n - 1);
        taps.push(0.0);
        taps.iter_mut().for_each(|t| *t *= up as f32);
        // Channel filter: cutoffs chosen on the test recordings (the pulse shape is not documented).
        let cut = match mode {
            Mode::HR => 5_000.0,
            Mode::FR => 9_000.0,
        };
        let pre = lowpass(
            cut,
            sample_rate,
            PRE_TAPS_48K * (sample_rate / 48_000.0).round().max(1.0) as usize,
        );
        Demod {
            mode,
            up,
            delay: (n - 2) as f64 / 2.0 / up as f64 + (pre.len() - 1) as f64 / 2.0,
            pre_hist: vec![C32::default(); pre.len()],
            pre,
            taps,
            hist: vec![C32::default(); TAPS_PER_PHASE],
            buf: Vec::new(),
            base: 0,
            pos: SPS,
            quiet_until: 0,
            pending: None,
            need: 0,
            regs: [0; SPS],
            stats: RateStats::default(),
        }
    }

    fn interpolate(&mut self, input: &[C32]) {
        match (self.pre.len(), self.up) {
            (PRE_TAPS_48K, 2) => self.interpolate_block::<2>(input),
            (PRE_TAPS_48K, 4) => self.interpolate_block::<4>(input),
            _ => self.interpolate_scalar(input),
        }
    }

    /// Filter adjacent samples in parallel so each sum follows the scalar tap order.
    fn interpolate_block<const UP: usize>(&mut self, input: &[C32]) {
        const LANES: usize = 16;
        const TILE: usize = 256;
        const A: usize = PRE_TAPS_48K;
        const B: usize = TAPS_PER_PHASE;
        const { assert!(TILE.is_multiple_of(LANES)) };

        // History is newest first. Reverse it for chronological windows.
        // Visit the windows from newest to oldest so tap zero comes first.
        #[inline(always)]
        fn fir<const STEP: usize>(x: &[C32], taps: &[f32]) -> [C32; LANES] {
            let mut sum = [C32::default(); LANES];
            for (h, &t) in x.windows(LANES).rev().zip(taps.iter().step_by(STEP)) {
                for i in 0..LANES {
                    sum[i].re += t * h[i].re;
                    sum[i].im += t * h[i].im;
                }
            }
            sum
        }

        self.buf.reserve(input.len() * UP);
        let mut raw = [C32::default(); A + TILE];
        let mut filtered = [C32::default(); B + TILE];
        raw[..A].copy_from_slice(&self.pre_hist);
        raw[..A].reverse();
        filtered[..B].copy_from_slice(&self.hist);
        filtered[..B].reverse();
        for part in input.chunks(TILE) {
            let n = part.len();
            raw[A..A + n].copy_from_slice(part);
            for j in (0..n).step_by(LANES) {
                let pre = fir::<1>(&raw[j + 1..j + A + LANES], &self.pre);
                filtered[j + B..j + B + LANES].copy_from_slice(&pre);
                let phases: [[C32; LANES]; UP] = std::array::from_fn(|p| {
                    fir::<UP>(&filtered[j + 1..j + B + LANES], &self.taps[p..])
                });
                // The last tile may be short. Extra lanes affect neither
                // the emitted stream nor history carried into the next call.
                let mut out = [[C32::default(); UP]; LANES];
                for (p, values) in phases.iter().enumerate() {
                    for i in 0..LANES {
                        out[i][p] = values[i];
                    }
                }
                self.buf
                    .extend_from_slice(out[..(n - j).min(LANES)].as_flattened());
            }
            raw.copy_within(n..n + A, 0);
            filtered.copy_within(n..n + B, 0);
        }
        self.pre_hist.copy_from_slice(&raw[..A]);
        self.pre_hist.reverse();
        self.hist.copy_from_slice(&filtered[..B]);
        self.hist.reverse();
    }

    fn interpolate_scalar(&mut self, input: &[C32]) {
        self.buf.reserve(input.len() * self.up);
        for &x in input {
            self.pre_hist.rotate_right(1);
            self.pre_hist[0] = x;
            let mut x = C32::default();
            for (t, h) in self.pre.iter().zip(&self.pre_hist) {
                x.re += t * h.re;
                x.im += t * h.im;
            }
            self.hist.rotate_right(1);
            self.hist[0] = x;
            for p in 0..self.up {
                let mut acc = C32::default();
                for (k, h) in self.hist.iter().enumerate() {
                    let t = self.taps[p + k * self.up];
                    acc.re += t * h.re;
                    acc.im += t * h.im;
                }
                self.buf.push(acc);
            }
        }
    }

    fn z(&self, k: usize) -> C32 {
        cmul_conj(self.buf[k], self.buf[k - SPS])
    }

    /// Sync bit errors and match quality with the last sync symbol at buffer index k.
    fn sync_fit(&self, k: usize) -> (u32, f32) {
        let mut reg = 0u64;
        let mut q = 0.0;
        for i in 0..SYNC_SYMS {
            let j = k - SPS * (SYNC_SYMS - 1 - i);
            let z = self.z(j);
            reg = reg << 2 | dibit(z);
            let id = ideal(SYNC >> (2 * (SYNC_SYMS - 1 - i)) & 3);
            let m = (z.re * z.re + z.im * z.im).sqrt() + 1e-12;
            q += (z.re * id.re + z.im * id.im) / m;
        }
        ((reg ^ SYNC).count_ones(), q)
    }

    pub fn process(&mut self, input: &[C32], out: &mut Vec<ItcPacket>) {
        self.interpolate(input);
        self.scan(out, false);
    }

    pub fn finish(&mut self, out: &mut Vec<ItcPacket>) {
        self.scan(out, true);
    }

    fn scan(&mut self, out: &mut Vec<ItcPacket>, last: bool) {
        loop {
            if let Some(k) = self.pending {
                if !last && self.buf.len() <= self.need {
                    break; // wait for more samples
                }
                self.need = 0;
                match self.try_decode(k, last) {
                    None => break,
                    Some(None) => {
                        self.pending = None;
                        self.quiet_until = k + SPS;
                        self.pos = k + 1;
                    }
                    Some(Some((pkt, end))) => {
                        let ok = pkt.ok;
                        out.push(pkt);
                        self.pending = None;
                        if ok {
                            self.pos = end;
                            self.regs = [0; SPS];
                            self.quiet_until = end;
                        } else {
                            self.quiet_until = k + SPS;
                            self.pos = k + 1;
                        }
                    }
                }
                continue;
            }
            if self.pos >= self.buf.len() {
                break;
            }
            let k = self.pos;
            let ph = (self.base as usize + k) % SPS;
            self.regs[ph] = self.regs[ph] << 2 | dibit(self.z(k));
            self.pos += 1;
            if k >= self.quiet_until
                && k >= SPS * (SYNC_SYMS + 1)
                && (self.regs[ph] ^ SYNC).count_ones() <= SYNC_MAX_ERRORS
            {
                self.pending = Some(k);
            }
        }
        self.trim();
    }

    fn trim(&mut self) {
        let keep_from = self.pending.unwrap_or(self.pos).min(self.pos);
        let drop = keep_from.saturating_sub(SPS * (SYNC_SYMS + 4));
        if drop > 1 << 16 {
            self.buf.drain(..drop);
            self.base += drop as u64;
            self.pos -= drop;
            self.quiet_until = self.quiet_until.saturating_sub(drop);
            if let Some(p) = self.pending.as_mut() {
                *p -= drop;
                self.need = self.need.saturating_sub(drop);
            }
        }
    }

    /// None: need more samples, up to the index put in `need`. Some(None): not a packet. Some(Some): a packet with a valid
    /// header, and the buffer index after its last symbol. Every sample phase around the hit
    /// whose sync fits is tried, best fit first, until one passes the CRC.
    #[allow(clippy::type_complexity)]
    fn try_decode(&mut self, k: usize, last: bool) -> Option<Option<(ItcPacket, usize)>> {
        if k + SPS > self.buf.len() {
            self.need = k + SPS - 1;
            return last.then_some(None);
        }
        let mut cands: Vec<(usize, u32, f32)> = (k..k + SPS)
            .map(|c| {
                let (e, q) = self.sync_fit(c);
                (c, e, q)
            })
            .filter(|c| c.1 <= SYNC_MAX_ERRORS)
            .collect();
        cands.sort_by(|a, b| a.1.cmp(&b.1).then(b.2.total_cmp(&a.2)));
        if cands.is_empty() {
            return Some(None);
        }
        let mut fallback = None;
        for &(kb, errs, _) in &cands {
            match self.decode_at(kb, errs) {
                Err(need) if !last => {
                    self.need = need;
                    return None;
                }
                Err(_) => {
                    fallback = None;
                    break;
                }
                Ok(None) => {}
                Ok(Some(r)) if r.0.ok => {
                    fallback = Some(r);
                    break;
                }
                Ok(Some(r)) => {
                    if fallback.is_none() {
                        fallback = Some(r);
                    }
                }
            }
        }
        self.stats.syncs += 1;
        if let Some(r) = &fallback {
            self.count(&r.0);
        }
        Some(fallback)
    }

    fn count(&mut self, p: &ItcPacket) {
        self.stats.headers += 1;
        if p.ok {
            self.stats.packets_ok += 1;
        } else {
            self.stats.crc_fail += 1;
        }
    }

    /// Decode with the last sync symbol at buffer index kb. Err: the buffer
    /// index that it needs.
    fn decode_at(&self, kb: usize, sync_errors: u32) -> Result<Option<(ItcPacket, usize)>, usize> {
        let n = self.buf.len();
        let header_end = kb + SPS * HEADER_SYMS;
        if header_end >= n {
            return Err(header_end);
        }
        // Carrier offset from the sync symbols: mean of z * conj(ideal).
        let mut acc = C32::default();
        for i in 0..SYNC_SYMS {
            let j = kb - SPS * (SYNC_SYMS - 1 - i);
            let id = ideal(SYNC >> (2 * (SYNC_SYMS - 1 - i)) & 3);
            let z = cmul_conj(self.z(j), id);
            acc.re += z.re;
            acc.im += z.im;
        }
        let theta = acc.im.atan2(acc.re);
        let derot = C32 {
            re: theta.cos(),
            im: -theta.sin(),
        };
        let sym = |i: usize| rot(self.z(kb + SPS * (i + 1)), derot);
        let mut soft = Vec::with_capacity(48);
        for i in 0..HEADER_SYMS {
            let z = sym(i);
            let m = (z.re * z.re + z.im * z.im).sqrt() + 1e-12;
            soft.push(z.im / m);
            soft.push(z.re / m);
        }
        let (word, hdr_errs) = viterbi_tailbiting(&soft);
        let Some(Header { len, ty, .. }) = frame::parse_header(word) else {
            return Ok(None);
        };
        let len = len as usize;
        let e = frame::air_bytes(len);
        let end = kb + SPS * (HEADER_SYMS + 4 * e);
        if end >= n {
            return Err(end);
        }
        let coherent = self.coherent(kb, theta, word, 4 * e);
        let mut body = decode_symbols(&coherent, len);
        if !body.crc_ok {
            let differential: Vec<C32> = (0..4 * e)
                .map(|i| {
                    let z = sym(HEADER_SYMS + i);
                    let m = (z.re * z.re + z.im * z.im).sqrt() + 1e-12;
                    C32 {
                        re: z.re / m,
                        im: z.im / m,
                    }
                })
                .collect();
            let second = decode_symbols(&differential, len);
            if second.crc_ok {
                body = second;
            }
        }
        let start = (self.base + (kb - SPS * SYNC_SYMS) as u64) as f64 / self.up as f64;
        let pkt = ItcPacket {
            sample: (start - self.delay).max(0.0).round() as u64,
            mode: self.mode,
            len: len as u16,
            ty,
            ok: body.crc_ok,
            rs: body.rs,
            sync_errors,
            header_errors: hdr_errs,
            header_coded: soft.iter().fold(0u64, |a, &v| a << 1 | (v < 0.0) as u64),
            freq_offset_hz: theta / std::f32::consts::TAU * self.mode.symbol_rate() as f32,
            body: body.data,
        };
        Ok(Some((pkt, end - SPS / 2)))
    }

    /// The `n` body symbols after the header as differential phasors, detected coherently.
    ///
    /// The sync and the header (`word`, encoded again) are a known run of phase steps. With the
    /// steps taken off, what is left of those symbols is the carrier: a fixed phase that turns by
    /// the frequency error. `theta` is the turn per symbol measured on the sync; the known run
    /// refines it. A second-order loop then follows the carrier through the body, steered by the
    /// symbol decisions. Each result is the received symbol against the *decided* one before it,
    /// so it carries the noise of one sample, where the differential detector has that of two.
    fn coherent(&self, kb: usize, theta: f32, word: u32, n: usize) -> Vec<C32> {
        let header = encode_tailbiting(word, 24);
        let steps = (0..SYNC_SYMS)
            .map(|i| SYNC >> (2 * (SYNC_SYMS - 1 - i)) & 3)
            .chain(
                header
                    .chunks_exact(2)
                    .map(|b| (b[0] as u64) << 1 | b[1] as u64),
            );
        // the symbol before the sync is the reference of its first step
        let first = kb - SPS * SYNC_SYMS;
        let mut sent = phasor(0.0);
        let mut carrier = vec![self.buf[first]];
        for (i, d) in steps.enumerate() {
            sent = rot(sent, ideal(d));
            let x = cmul_conj(self.buf[first + SPS * (i + 1)], sent);
            carrier.push(rot(x, phasor(-theta * (i + 1) as f32)));
        }
        // what `theta` leaves over: the phase between the two halves of the run
        let half = carrier.len() / 2;
        let sum = |c: &[C32]| {
            c.iter().fold(C32::default(), |a, x| C32 {
                re: a.re + x.re,
                im: a.im + x.im,
            })
        };
        let turn = cmul_conj(sum(&carrier[half..]), sum(&carrier[..half]));
        let rest = turn.im.atan2(turn.re) / (carrier.len() as f32 / 2.0);
        let last = carrier.len() - 1;
        let fitted: Vec<C32> = carrier
            .iter()
            .enumerate()
            .map(|(i, &x)| rot(x, phasor(rest * (last - i) as f32)))
            .collect();
        let mean = sum(&fitted);
        let amp = (mean.re * mean.re + mean.im * mean.im).sqrt() / fitted.len() as f32 + 1e-12;

        let mut freq = theta + rest;
        let mut phase = mean.im.atan2(mean.re) + theta * last as f32;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            phase += freq;
            let x = rot(self.buf[first + SPS * (last + 1 + i)], phasor(-phase));
            let z = cmul_conj(x, sent);
            out.push(C32 {
                re: z.re / amp,
                im: z.im / amp,
            });
            let step = ideal(dibit(z));
            let e = cmul_conj(z, step);
            let err = e.im.atan2(e.re);
            phase += LOOP_PHASE * err;
            freq += LOOP_FREQ * err;
            sent = rot(sent, step);
        }
        out
    }
}

/// Decode a body of `len` bytes from its differential phasors (magnitude about 1). A byte is as
/// reliable as its weakest bit.
fn decode_symbols(z: &[C32], len: usize) -> frame::Body {
    let (air, rel): (Vec<u8>, Vec<f32>) = z
        .chunks_exact(4)
        .map(|s| {
            s.iter().fold((0u8, f32::MAX), |(b, r), &z| {
                (b << 2 | dibit(z) as u8, r.min(z.re.abs().min(z.im.abs())))
            })
        })
        .unzip();
    frame::decode_body_soft(&air, Some(&rel), len)
}

#[cfg(test)]
mod tests {
    use super::Demod;
    use crate::iq::C32;
    use crate::itc::{modulate, packet_bits, ItcReceiver, Mode};

    fn noise(seed: &mut u32) -> C32 {
        let mut draw = || {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            *seed as i32 as f32 / 2_147_483_648.0
        };
        C32 {
            re: draw(),
            im: draw(),
        }
    }

    #[test]
    fn interpolation_matches_scalar_across_short_blocks() {
        let mut seed = 12345;
        for (mode, rate) in [
            (Mode::HR, 48_000.0),
            (Mode::FR, 48_000.0),
            (Mode::HR, 24_000.0),
        ] {
            let mut slow = Demod::new(mode, rate);
            let mut fast = Demod::new(mode, rate);
            for n in [0, 1, 15, 16, 17, 49, 255, 256, 257, 1300, 2400, 3] {
                let input: Vec<_> = (0..n).map(|_| noise(&mut seed)).collect();
                slow.interpolate_scalar(&input);
                fast.interpolate(&input);
                for (s, f) in [
                    (&slow.buf, &fast.buf),
                    (&slow.hist, &fast.hist),
                    (&slow.pre_hist, &fast.pre_hist),
                ] {
                    assert_eq!(s.len(), f.len());
                    for (a, b) in s.iter().zip(f) {
                        assert_eq!(a.re.to_bits(), b.re.to_bits());
                        assert_eq!(a.im.to_bits(), b.im.to_bits());
                    }
                }
                slow.buf.clear();
                fast.buf.clear();
            }
        }
    }

    /// Packets decoded of `n` sent in noise of this level, each with its own carrier offset.
    fn decoded(mode: Mode, noise: f32, n: u32) -> usize {
        let mut x: u32 = 2_463_534_242;
        let mut uniform = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 + 1.0) / (u32::MAX as f32 + 2.0)
        };
        let mut good = 0;
        for i in 0..n {
            let payload: Vec<u8> = (0..60u8).map(|k| k.wrapping_mul(29) ^ i as u8).collect();
            let off = (i as f64 / n as f64 - 0.5) * 600.0;
            let mut iq = modulate(&packet_bits(0x70, &payload), mode, off);
            for s in &mut iq {
                let r = noise * (-2.0 * uniform().ln()).sqrt();
                let a = std::f32::consts::TAU * uniform();
                *s = C32 {
                    re: s.re + r * a.cos(),
                    im: s.im + r * a.sin(),
                };
            }
            let (mut rx, mut out) = (ItcReceiver::new(48_000.0), Vec::new());
            rx.process(&iq, &mut out);
            rx.finish(&mut out);
            good += out.iter().any(|p| p.ok && p.payload() == payload) as usize;
        }
        good
    }

    /// Noise in which the differential detector alone decodes 19 of 60 (half rate) and 1 of 60.
    #[test]
    fn decodes_in_noise() {
        let (hr, fr) = (decoded(Mode::HR, 0.25, 60), decoded(Mode::FR, 0.2, 60));
        assert!(hr >= 54 && fr >= 45, "{hr} and {fr} of 60");
    }

    /// Prints how many packets decode at rising noise, to compare detectors.
    #[test]
    #[ignore]
    fn noise_sweep() {
        for mode in [Mode::HR, Mode::FR] {
            for noise in [0.1, 0.15, 0.2, 0.25, 0.3, 0.35] {
                eprintln!("{mode:?} {noise}: {} of 60", decoded(mode, noise, 60));
            }
        }
    }
}
