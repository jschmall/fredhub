//! pi/4-DQPSK demodulator and sync search for one symbol rate.
//!
//! The input (complex baseband, one 25 kHz channel) is interpolated to 12 samples per symbol.
//! Each sample is differentially detected against the sample one symbol earlier
//! (z = s[n] * conj(s[n-12])), which gives a bit stream for each of the 12 sample phases. Phase
//! advance -> dibit (first bit first): +pi/4 00, +3pi/4 01, -pi/4 10, -3pi/4 11, so the first
//! bit is 1 when Im z < 0 and the second when Re z < 0. The 64-bit sync is searched in every
//! phase (up to 6 bit errors); the best phase around a hit decodes the header and body.

use super::conv::viterbi_tailbiting;
use super::frame::{self, Header, SYNC};
use super::{ItcPacket, Mode};
use crate::iq::{lowpass, C32};

pub const SPS: usize = 12;
const SYNC_SYMS: usize = 32;
const HEADER_SYMS: usize = 24;
pub const SYNC_MAX_ERRORS: u32 = 6;
const TAPS_PER_PHASE: usize = 16;
const PRE_TAPS_48K: usize = 49;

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
            Mode::HR => 6_000.0,
            Mode::FR => 11_000.0,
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
            regs: [0; SPS],
            stats: RateStats::default(),
        }
    }

    fn interpolate(&mut self, input: &[C32]) {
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
                match self.try_decode(k, last) {
                    None => break, // wait for more samples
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
            }
        }
    }

    /// None: need more samples. Some(None): not a packet. Some(Some): a packet with a valid
    /// header, and the buffer index after its last symbol. Every sample phase around the hit
    /// whose sync fits is tried, best fit first, until one passes the CRC.
    #[allow(clippy::type_complexity)]
    fn try_decode(&mut self, k: usize, last: bool) -> Option<Option<(ItcPacket, usize)>> {
        let wait = |last: bool| if last { Some(None) } else { None };
        if k + SPS > self.buf.len() {
            return wait(last);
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
        self.stats.syncs += 1;
        let mut fallback = None;
        for &(kb, errs, _) in &cands {
            match self.decode_at(kb, errs) {
                Err(()) => return wait(last),
                Ok(None) => {}
                Ok(Some(r)) if r.0.ok => {
                    self.count(&r.0);
                    return Some(Some(r));
                }
                Ok(Some(r)) => {
                    if fallback.is_none() {
                        fallback = Some(r);
                    }
                }
            }
        }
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

    /// Decode with the last sync symbol at buffer index kb. Err: need more samples.
    fn decode_at(&self, kb: usize, sync_errors: u32) -> Result<Option<(ItcPacket, usize)>, ()> {
        let n = self.buf.len();
        if kb + SPS * HEADER_SYMS >= n {
            return Err(());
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
            return Err(());
        }
        let mut air = vec![0u8; e];
        let mut rel = vec![0f32; e];
        for (b, byte) in air.iter_mut().enumerate() {
            let mut r = f32::MAX;
            for s in 0..4 {
                let z = sym(HEADER_SYMS + 4 * b + s);
                *byte = *byte << 2 | dibit(z) as u8;
                let m = (z.re * z.re + z.im * z.im).sqrt() + 1e-12;
                r = r.min(z.re.abs().min(z.im.abs()) / m);
            }
            rel[b] = r;
        }
        let body = frame::decode_body_soft(&air, Some(&rel), len);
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
}
