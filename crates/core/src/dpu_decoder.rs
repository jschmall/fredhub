//! FM audio -> DPU messages: 1200 baud AFSK (1300 Hz = 1, 2100 Hz = 0), async 11-bit words.
//!
//! The messages have no preamble, so a clock-recovery loop has nothing to lock on. Instead the
//! two sync words are found by correlation on a soft bit stream, which also gives the bit
//! timing, and the words after them are sampled from there.

use crate::decoder::Stats;
use crate::dpu::{self, DpuFrame, LENGTHS, MAX_LEN, MIN_LEN};
use crate::ffsk::{bandpass, BAUD};
use crate::iq::{dot8, lowpass, pad8};
use std::f64::consts::TAU;

const CENTRE_HZ: f64 = 1700.0;
const SHIFT_HZ: f32 = 400.0;
const WORD: usize = 11;
/// Correlation with the sync words (1.0 = perfect) that starts a decode.
const SYNC_MIN: f32 = 0.5;
/// After a correlation crosses `SYNC_MIN`, its peak is taken from this many bits.
const PEAK_BITS: f64 = 10.0;
/// Words with bad parity that a repair may touch.
const MAX_REPAIR: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct DpuDecoded {
    pub bytes: Vec<u8>,
    pub frame: DpuFrame,
    /// Words repaired to make the checksums pass (0 = received clean).
    pub corrected: u8,
    /// Index (in input samples) of the end of the message.
    pub end_sample: u64,
    /// RMS audio level over the message, dBFS.
    pub level_dbfs: f32,
    /// Mean channel power over the message, dBFS (when power samples were given).
    pub rf_dbfs: Option<f32>,
    /// Mean of the audio over the message: the carrier offset in discriminator units.
    pub audio_mean: f32,
}

/// Streaming FIR filter for one real signal.
struct Fir {
    taps: Vec<f32>,
    buf: Vec<f32>,
    delay: usize,
}

impl Fir {
    fn new(taps: Vec<f32>) -> Self {
        let delay = taps.len() / 2;
        let taps = pad8(&taps);
        let buf = vec![0.0; taps.len() - 1];
        Fir { taps, buf, delay }
    }
    /// Filter a block (taps are symmetric).
    fn run(&mut self, x: &[f32]) -> Vec<f32> {
        self.buf.extend_from_slice(x);
        let out = self
            .buf
            .windows(self.taps.len())
            .map(|w| dot8(w, &self.taps))
            .collect();
        self.buf.drain(..x.len());
        out
    }
}

enum Outcome {
    /// More samples are needed.
    Wait,
    Fail,
    /// Message bytes, words repaired, end position (absolute soft-bit index).
    Message(Vec<u8>, u8, f64),
}

pub struct DpuDecoder {
    /// Samples per bit.
    spb: f64,
    pre: Fir,
    lp_i: Fir,
    lp_q: Fir,
    osc: f64,
    prev: (f32, f32),
    smooth: Fir,
    sample_rate: f64,
    /// Soft bits (about +-1), audio and channel power from absolute sample `base` on.
    soft: Vec<f32>,
    audio: Vec<f32>,
    power: Vec<f32>,
    base: u64,
    /// Next absolute sample to test for sync.
    next: u64,
    /// Soft bits lag the audio by this many samples.
    delay: u64,
    /// Sync bit signs and their sample offsets.
    sync: Vec<(usize, f32)>,
    stats: Stats,
}

impl DpuDecoder {
    pub fn new(sample_rate: f64) -> Self {
        let spb = sample_rate / BAUD;
        let pre = Fir::new(bandpass(
            700.0,
            2900.0,
            sample_rate,
            (sample_rate / 400.0) as usize,
        ));
        let lp = lowpass(1000.0, sample_rate, (sample_rate / 500.0) as usize);
        let n = ((0.7 * spb).round() as usize).max(1) | 1;
        let smooth = Fir::new(vec![1.0 / n as f32; n]);
        let (lp_i, lp_q) = (Fir::new(lp.clone()), Fir::new(lp));
        let delay = (pre.delay + lp_i.delay + smooth.delay) as u64;
        let sync = dpu::SYNC
            .iter()
            .flat_map(|&b| dpu::word_bits(b))
            .enumerate()
            .map(|(i, b)| {
                let at = ((i as f64 + 0.5) * spb).round() as usize;
                (at, (b as f32 * 2.0 - 1.0) / (2 * WORD) as f32)
            })
            .collect();
        DpuDecoder {
            spb,
            pre,
            lp_i,
            lp_q,
            osc: 0.0,
            prev: (0.0, 0.0),
            smooth,
            sample_rate,
            soft: Vec::new(),
            audio: Vec::new(),
            power: Vec::new(),
            base: 0,
            next: 0,
            delay,
            sync,
            stats: Stats::default(),
        }
    }

    /// `frames` = messages, `syncs` = sync words followed by a plausible length,
    /// `bch_failed` = those whose checksums failed.
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Feed audio (and, for IQ inputs, the channel power of each audio sample).
    pub fn process(&mut self, audio: &[f32], power: Option<&[f32]>, out: &mut Vec<DpuDecoded>) {
        self.stats.samples += audio.len() as u64;
        self.stats.bits = (self.stats.samples as f64 / self.spb) as u64;
        // noise between transmissions is much wider than the signal
        let clipped: Vec<f32> = audio.iter().map(|x| x.clamp(-1.2, 1.2)).collect();
        let y = self.pre.run(&clipped);
        let w = TAU * CENTRE_HZ / self.sample_rate;
        let (mut i, mut q) = (Vec::with_capacity(y.len()), Vec::with_capacity(y.len()));
        for v in y {
            let (s, c) = self.osc.sin_cos();
            i.push(v * c as f32);
            q.push(-v * s as f32);
            self.osc = (self.osc + w) % TAU;
        }
        let (i, q) = (self.lp_i.run(&i), self.lp_q.run(&q));
        let hz = (self.sample_rate / TAU) as f32;
        let tone: Vec<f32> = i
            .into_iter()
            .zip(q)
            .map(|z| {
                let p = std::mem::replace(&mut self.prev, z);
                let f = (z.1 * p.0 - z.0 * p.1).atan2(z.0 * p.0 + z.1 * p.1) * hz;
                // low tone = 1
                -f.clamp(-900.0, 900.0) / SHIFT_HZ
            })
            .collect();
        let soft = self.smooth.run(&tone);
        self.soft
            .extend(soft.into_iter().map(|s| s.clamp(-1.2, 1.2)));
        self.audio.extend_from_slice(audio);
        if let Some(p) = power {
            self.power.extend_from_slice(p);
        }
        self.scan(out);
    }

    /// End of the input: decode what is still buffered.
    pub fn finish(&mut self, out: &mut Vec<DpuDecoded>) {
        let n = (self.sample_rate * 0.9) as usize;
        let silent = vec![0.0; n];
        let power = (!self.power.is_empty()).then_some(&silent[..]);
        let samples = self.stats.samples;
        self.process(&silent, power, out);
        self.stats.samples = samples;
    }

    fn correlation(&self, at: usize) -> f32 {
        self.sync.iter().map(|&(o, k)| k * self.soft[at + o]).sum()
    }

    fn scan(&mut self, out: &mut Vec<DpuDecoded>) {
        let peak = (PEAK_BITS * self.spb) as usize;
        let need = (2.0 * WORD as f64 * self.spb) as usize + 1;
        loop {
            let at = (self.next - self.base) as usize;
            if at + need > self.soft.len() {
                break;
            }
            let c = self.correlation(at);
            if c <= SYNC_MIN {
                self.next += 1;
                continue;
            }
            if at + peak + need > self.soft.len() {
                break;
            }
            let (k, q) = (at..at + peak)
                .map(|k| (k, self.correlation(k)))
                .reduce(|a, b| if b.1 > a.1 { b } else { a })
                .expect("not empty");
            match self.read(k, q) {
                Outcome::Wait => break,
                Outcome::Fail => self.next = self.base + (k + peak) as u64,
                Outcome::Message(bytes, corrected, end) => {
                    self.next = self.base + end as u64;
                    self.stats.frames += 1;
                    self.stats.bch_corrected += (corrected > 0) as u64;
                    out.push(self.decoded(bytes, corrected, k, end as usize));
                }
            }
        }
        // keep what the next scan and the level measurement still need
        let keep = self.next.saturating_sub(self.delay);
        let n = (keep - self.base.min(keep)) as usize;
        self.soft.drain(..n);
        self.audio.drain(..n);
        self.power.drain(..n.min(self.power.len()));
        self.base += n as u64;
    }

    fn decoded(&self, bytes: Vec<u8>, corrected: u8, start: usize, end: usize) -> DpuDecoded {
        let d = self.delay as usize;
        let span = start.saturating_sub(d)..end.saturating_sub(d).max(1);
        let mean = |v: &[f32]| v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64;
        let a = &self.audio[span.clone()];
        let sq: Vec<f32> = a.iter().map(|x| x * x).collect();
        let db = |p: f64| (10.0 * p.max(1e-20).log10()) as f32;
        DpuDecoded {
            frame: DpuFrame::parse(&bytes).expect("validated"),
            bytes,
            corrected,
            end_sample: self.base + span.end as u64,
            level_dbfs: db(mean(&sq)) + 3.0103,
            rf_dbfs: self.power.get(span).map(|p| db(mean(p))),
            audio_mean: mean(a) as f32,
        }
    }

    /// Soft values of the word starting at `pos`.
    fn word(&self, pos: f64) -> [f32; WORD] {
        std::array::from_fn(|i| {
            let at = (pos + (i as f64 + 0.5) * self.spb).round() as usize;
            self.soft[at.min(self.soft.len() - 1)]
        })
    }

    /// Read a message whose sync starts at `k` (index into `soft`), sync quality `q`.
    fn read(&mut self, k: usize, q: f32) -> Outcome {
        let have = self.soft.len() as f64;
        let word_len = WORD as f64 * self.spb;
        let mut pos = k as f64;
        let mut bytes: Vec<u8> = Vec::new();
        let mut len = None;
        let mut head_ok = true;
        while bytes.len() < len.unwrap_or(3) {
            if pos + word_len + self.spb > have {
                return Outcome::Wait;
            }
            let quality = |v: &[f32; WORD]| v.iter().map(|x| x.abs()).sum::<f32>();
            let (mut adj, mut v) = (0.0, self.word(pos));
            for a in [-self.spb / 20.0, self.spb / 20.0] {
                let w = self.word(pos + a);
                if quality(&w) > quality(&v) + 0.15 {
                    (adj, v) = (a, w);
                }
            }
            let (b, framing, parity) = word_value(&v);
            bytes.push(b);
            pos += adj + word_len;
            if bytes.len() <= 3 {
                head_ok &= framing && parity;
            }
            if bytes.len() == 3 {
                len = Some(b as usize);
                if !(MIN_LEN..=MAX_LEN).contains(&(b as usize)) {
                    break;
                }
            }
        }
        if dpu::valid(&bytes) {
            self.stats.syncs += 1;
            return Outcome::Message(bytes, 0, pos);
        }
        let longest = LENGTHS[LENGTHS.len() - 1];
        if k as f64 + longest as f64 * word_len + self.spb > have {
            return Outcome::Wait;
        }
        if let Some((m, n)) = self.repair(k, q) {
            self.stats.syncs += 1;
            let end = k as f64 + m.len() as f64 * word_len;
            return Outcome::Message(m, n, end);
        }
        if head_ok && bytes.len() > 3 {
            self.stats.syncs += 1;
            self.stats.bch_failed += 1;
        }
        Outcome::Fail
    }

    /// Flip weak bits of at most [`MAX_REPAIR`] words with bad parity until the checksums pass.
    /// Only tried on a good sync with every start and stop bit right, so that noise cannot
    /// reach the (24-bit) checksums often enough to pass by chance.
    fn repair(&self, k: usize, q: f32) -> Option<(Vec<u8>, u8)> {
        if q < 0.65 {
            return None;
        }
        for len in LENGTHS {
            let mut bytes = Vec::with_capacity(len);
            let mut bad: Vec<(usize, [usize; 2])> = Vec::new();
            let mut framed = true;
            for j in 0..len {
                let v = self.word(k as f64 + (j * WORD) as f64 * self.spb);
                let (b, framing, parity) = word_value(&v);
                framed &= framing;
                bytes.push(b);
                if !parity && j > 2 {
                    let mut o: Vec<usize> = (1..=9).collect();
                    o.sort_by(|&a, &b| v[a].abs().total_cmp(&v[b].abs()));
                    bad.push((j, [o[0], o[1]]));
                }
            }
            if !framed || bad.len() > MAX_REPAIR {
                continue;
            }
            bytes[..2].copy_from_slice(&dpu::SYNC);
            bytes[2] = len as u8;
            for choice in 0..1usize << bad.len() {
                let mut m = bytes.clone();
                for (n, (j, o)) in bad.iter().enumerate() {
                    // bit 9 is the parity bit itself: the data byte is fine then
                    let bit = o[choice >> n & 1];
                    if bit < 9 {
                        m[*j] ^= 1 << (bit - 1);
                    }
                }
                if dpu::valid(&m) {
                    return Some((m, bad.len().max(1) as u8));
                }
            }
        }
        None
    }
}

/// (byte, start and stop bits right, odd parity right)
fn word_value(v: &[f32; WORD]) -> (u8, bool, bool) {
    let b = v[1..9]
        .iter()
        .enumerate()
        .fold(0, |a, (i, &x)| a | ((x > 0.0) as u8) << i);
    let ones = v[1..10].iter().filter(|&&x| x > 0.0).count();
    (b, v[0] <= 0.0 && v[10] > 0.0, ones % 2 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 ms of idle tone, then the message.
    fn modulate(m: &[u8], fs: f64, amp: f32) -> Vec<f32> {
        let mut bits = vec![1u8; 15];
        bits.extend(m.iter().flat_map(|&b| dpu::word_bits(b)));
        bits.push(1);
        let spb = fs / BAUD;
        let mut ph = 0.0f64;
        (0..(bits.len() as f64 * spb) as usize)
            .map(|i| {
                let one = bits[(i as f64 / spb) as usize] == 1;
                ph += TAU * if one { 1300.0 } else { 2100.0 } / fs;
                ph.sin() as f32 * amp
            })
            .collect()
    }

    fn noise(n: usize, sigma: f32, seed: u64) -> Vec<f32> {
        let mut s = seed;
        let mut u = move || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((s >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        };
        (0..n)
            .map(|_| ((-2.0 * u().ln()).sqrt() * (TAU * u()).cos()) as f32 * sigma)
            .collect()
    }

    fn decode(audio: &[f32], fs: f64, chunk: usize) -> Vec<DpuDecoded> {
        let mut d = DpuDecoder::new(fs);
        let mut out = Vec::new();
        for c in audio.chunks(chunk) {
            let p = vec![0.25; c.len()];
            d.process(c, Some(&p), &mut out);
        }
        d.finish(&mut out);
        out
    }

    fn messages() -> Vec<Vec<u8>> {
        LENGTHS
            .iter()
            .map(|&n| {
                let body: Vec<u8> = (0..n - 6).map(|i| (i * 37 + n) as u8).collect();
                dpu::encode(&body)
            })
            .collect()
    }

    fn stream(fs: f64, sigma: f32) -> Vec<f32> {
        let mut a = vec![0.0; (fs * 0.1) as usize];
        for m in messages() {
            a.extend(modulate(&m, fs, 0.4).iter().map(|x| x + 0.05));
            a.extend(vec![0.0; (fs * 0.05) as usize]);
        }
        let n = noise(a.len(), sigma, 5);
        a.iter().zip(n).map(|(x, y)| x + y).collect()
    }

    #[test]
    fn all_lengths_at_several_rates_and_block_sizes() {
        for fs in [16_000.0, 48_000.0, 51_200.0] {
            for chunk in [160, 3277, 1 << 20] {
                let got = decode(&stream(fs, 0.05), fs, chunk);
                let bytes: Vec<_> = got.iter().map(|d| d.bytes.clone()).collect();
                assert_eq!(bytes, messages(), "fs {fs} chunk {chunk}");
                for d in &got {
                    assert_eq!(d.corrected, 0);
                    assert!((d.audio_mean - 0.05).abs() < 0.01, "{}", d.audio_mean);
                    assert!((d.rf_dbfs.unwrap() + 6.02).abs() < 0.01);
                }
                // first message: 0.1 s of silence, 15 idle bits, 12 words
                let end = got[0].end_sample as f64 / fs;
                assert!((end - (0.1 + (15.0 + 132.0) / BAUD)).abs() < 0.002, "{end}");
            }
        }
    }

    #[test]
    fn a_repeated_copy_is_a_message_of_its_own() {
        let fs = 48_000.0;
        let first = dpu::encode(&[
            0x43, 1, 2, 3, 0x25, 0xa0, 10, 10, 10, 0x8e, 0, 0, 0x1d, 80, 0, 24, 0x3f,
        ]);
        let mut copy = first.clone();
        copy[3] ^= 8;
        copy[22] ^= 8;
        let mut a = vec![0.0; 4800];
        for m in [&first, &copy] {
            a.extend(modulate(m, fs, 0.4));
            a.extend(vec![0.0; 4800]);
        }
        let got = decode(&a, fs, 4096);
        let seen: Vec<_> = got
            .iter()
            .map(|d| (d.bytes.clone(), d.frame.repeated, d.corrected))
            .collect();
        assert_eq!(seen, [(first, false, 0), (copy, true, 0)]);
    }

    #[test]
    fn noisy_messages_decode_and_noise_gives_nothing() {
        let fs = 51_200.0;
        let got = decode(&stream(fs, 0.3), fs, 4096);
        assert!(got.len() >= 4, "{}", got.len());
        assert!(got.iter().all(|d| messages().contains(&d.bytes)));
        assert!(decode(&noise((fs * 120.0) as usize, 0.5, 9), fs, 4096).is_empty());
    }

    #[test]
    fn repairs_weak_bits_only_if_the_checksums_then_pass() {
        let m = messages().remove(1);
        // soft bits of the message with bit 2 of some words weakly wrong
        let read = |m: &[u8], words: &[usize]| {
            let mut d = DpuDecoder::new(48_000.0);
            for (j, &b) in m.iter().enumerate() {
                for (i, bit) in dpu::word_bits(b).into_iter().enumerate() {
                    let mut v = bit as f32 * 2.0 - 1.0;
                    if i == 3 && words.contains(&j) {
                        v *= -0.1;
                    }
                    d.soft.extend([v; 40]);
                }
            }
            d.soft.extend([1.0; 40 * WORD * 30]);
            match d.read(0, 1.0) {
                Outcome::Message(b, n, _) => Some((b, n)),
                _ => None,
            }
        };
        assert_eq!(read(&m, &[]), Some((m.clone(), 0)));
        assert_eq!(read(&m, &[8]), Some((m.clone(), 1)));
        assert_eq!(read(&m, &[8, 10, 18]), Some((m.clone(), 3)));
        assert_eq!(read(&m, &[6, 8, 10, 12]), None);
        // good parity everywhere, wrong checksum
        let mut x = m.clone();
        x[9] ^= 0x11;
        assert_eq!(read(&x, &[]), None);
    }
}
