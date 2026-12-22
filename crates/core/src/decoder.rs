//! Audio -> EOT/HOT frames: FFSK demodulation, sync search, BCH check, parsing.

use crate::bch;
use crate::carrier;
use crate::eot::{self, EotFrame};
use crate::ffsk::{Demodulator, BAUD};
use crate::hot::{self, HotFrame};
use crate::iq::HZ_PER_UNIT;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Bit errors tolerated in the 17-bit EOT sync word.
    pub max_sync_errors: u8,
    /// Bit errors the EOT BCH decoder may correct (0..=2).
    pub max_bch_errors: u8,
    /// Bit errors tolerated in the 24-bit HOT frame sync.
    pub hot_max_sync_errors: u8,
    /// Bit errors the HOT BCH(63,30) decoder may correct (0..=3).
    pub hot_max_bch_errors: u8,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            max_sync_errors: 1,
            max_bch_errors: 1,
            hot_max_sync_errors: 2,
            hot_max_bch_errors: 3,
        }
    }
}

/// Bit errors corrected in a HOT block after the first (see `Protocol::decode_block`).
const REPEAT_MAX_BCH_ERRORS: u8 = 2;

/// Which frame format a framer looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// End-of-train (rear -> head), 457.9375 MHz.
    Eot,
    /// Head-of-train (head -> rear), 452.9375 MHz.
    Hot,
}

impl Protocol {
    fn sync(self) -> (u32, u32) {
        match self {
            Protocol::Eot => (eot::SYNC_WORD, eot::SYNC_BITS),
            Protocol::Hot => (hot::SYNC_WORD, hot::SYNC_BITS),
        }
    }

    fn payload_bits(self) -> usize {
        match self {
            Protocol::Eot => eot::PAYLOAD_BITS,
            Protocol::Hot => hot::PAYLOAD_BITS,
        }
    }

    /// How many times the payload is sent after one sync.
    fn blocks(self) -> usize {
        match self {
            Protocol::Eot => 1,
            Protocol::Hot => hot::BLOCKS,
        }
    }

    /// Decode the newest block of a capture (`bits` ends with it). The first block is taken as
    /// it is. A repeat, or the majority of all three, is one more chance for noise to pass, so
    /// it must also have the right parity and need at most [`REPEAT_MAX_BCH_ERRORS`] corrections.
    fn decode_block(self, bits: &[u8], cfg: &Config) -> Option<(Frame, u64, u8)> {
        let n = self.payload_bits();
        let block = bits.len() / n;
        if block == 1 {
            return self.decode(bits, cfg);
        }
        let strict = Config {
            hot_max_bch_errors: cfg.hot_max_bch_errors.min(REPEAT_MAX_BCH_ERRORS),
            ..*cfg
        };
        let repeat = |bits: &[u8]| {
            self.decode(bits, &strict)
                .filter(|(f, _, _)| matches!(f, Frame::Hot(h) if h.parity_ok))
        };
        repeat(&bits[(block - 1) * n..]).or_else(|| {
            if block < self.blocks() {
                return None;
            }
            let vote: Vec<u8> = (0..n)
                .map(|i| {
                    let ones: usize = (0..block).map(|b| bits[b * n + i] as usize).sum();
                    (2 * ones > block) as u8
                })
                .collect();
            repeat(&vote)
        })
    }

    fn max_sync_errors(self, cfg: &Config) -> u8 {
        match self {
            Protocol::Eot => cfg.max_sync_errors,
            Protocol::Hot => cfg.hot_max_sync_errors,
        }
    }

    /// Payload bits -> (frame, corrected codeword, bits corrected).
    fn decode(self, bits: &[u8], cfg: &Config) -> Option<(Frame, u64, u8)> {
        match self {
            Protocol::Eot => {
                let cw = eot::payload_to_codeword(bits.try_into().ok()?);
                let (fixed, n) = bch::EOT.correct(cw, cfg.max_bch_errors)?;
                Some((
                    Frame::Eot(EotFrame::from_data(bch::EOT.data_of(fixed))),
                    fixed,
                    n,
                ))
            }
            Protocol::Hot => {
                let (cw, parity_bit) = hot::payload_to_codeword(bits);
                let (fixed, n) = bch::HOT.correct(cw, cfg.hot_max_bch_errors)?;
                let parity_ok = hot::parity(fixed) == parity_bit;
                Some((
                    Frame::Hot(HotFrame::from_data(bch::HOT.data_of(fixed), parity_ok)),
                    fixed,
                    n,
                ))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Eot(EotFrame),
    Hot(HotFrame),
}

impl Frame {
    pub fn protocol(&self) -> Protocol {
        match self {
            Frame::Eot(_) => Protocol::Eot,
            Frame::Hot(_) => Protocol::Hot,
        }
    }
    pub fn unit_addr(&self) -> u32 {
        match self {
            Frame::Eot(f) => f.unit_addr,
            Frame::Hot(f) => f.unit_addr,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub frame: Frame,
    /// Corrected codeword (EOT check bits un-keyed): `data << check_bits | check`.
    pub codeword: u64,
    pub bch_corrected: u8,
    pub sync_errors: u8,
    /// Index (in input samples) of the last sample of the frame (HOT: of its first block).
    pub end_sample: u64,
    /// RMS input level around the frame, dBFS.
    pub level_dbfs: f32,
    /// Carrier offset, Hz, for audio of an FM discriminator with the scale `iq::HZ_PER_UNIT`.
    /// EOT: from [`carrier::measure`]. HOT: the mean of the audio over the first block, in which
    /// the FFSK tones average out only to within several Hz.
    pub offset_hz: f32,
    /// EOT: how even the carrier was, 0 to 1 (see [`carrier::Carrier::quality`]).
    pub carrier_quality: Option<f32>,
    /// EOT: the bit after the frame says whether a repeater sent it (`true`) or the train itself.
    /// `None` for HOT, and when the input ended before that bit.
    pub repeater: Option<bool>,
}

impl Decoded {
    pub fn eot(&self) -> Option<&EotFrame> {
        match &self.frame {
            Frame::Eot(f) => Some(f),
            _ => None,
        }
    }
    pub fn hot(&self) -> Option<&HotFrame> {
        match &self.frame {
            Frame::Hot(f) => Some(f),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub samples: u64,
    pub bits: u64,
    pub syncs: u64,
    pub frames: u64,
    pub hot_frames: u64,
    pub bch_corrected: u64,
    pub bch_failed: u64,
}

struct Capture {
    bits: [u8; hot::BLOCKS * hot::PAYLOAD_BITS],
    len: usize,
    sync_errors: u8,
}

/// A frame found by a [`Framer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framed {
    pub frame: Frame,
    pub codeword: u64,
    pub corrected: u8,
    pub sync_errors: u8,
    /// Bits received after the first block: 0 unless a repeat had to be used.
    pub late_bits: usize,
}

/// Bit stream -> frames of one protocol. Several captures can run at once, so a
/// false sync just before a real frame does not swallow it.
pub struct Framer {
    cfg: Config,
    proto: Protocol,
    sync_word: u32,
    sync_mask: u32,
    max_sync_errors: u8,
    payload: usize,
    shift: u32,
    captures: Vec<Capture>,
}

impl Framer {
    pub fn new(cfg: Config) -> Self {
        Self::for_protocol(cfg, Protocol::Eot)
    }

    pub fn for_protocol(cfg: Config, proto: Protocol) -> Self {
        let (sync_word, sync_bits) = proto.sync();
        Framer {
            cfg,
            proto,
            sync_word,
            sync_mask: ((1u64 << sync_bits) - 1) as u32,
            max_sync_errors: proto.max_sync_errors(&cfg),
            payload: proto.payload_bits(),
            shift: 0,
            captures: Vec::new(),
        }
    }

    /// Push one bit; returns the frame on success, and counts BCH failures in `stats`.
    pub fn push(&mut self, bit: u8, stats: &mut Stats) -> Option<Framed> {
        let mut result = None;
        let mut done_ok = false;
        let (proto, cfg, payload) = (self.proto, self.cfg, self.payload);
        self.captures.retain_mut(|c| {
            if done_ok {
                return false;
            }
            c.bits[c.len] = bit;
            c.len += 1;
            if c.len % payload != 0 {
                return true;
            }
            let block = c.len / payload;
            match proto.decode_block(&c.bits[..c.len], &cfg) {
                Some((frame, codeword, corrected)) => {
                    result = Some(Framed {
                        frame,
                        codeword,
                        corrected,
                        sync_errors: c.sync_errors,
                        late_bits: c.len - payload,
                    });
                    done_ok = true;
                }
                None if block < proto.blocks() => return true,
                None => stats.bch_failed += 1,
            }
            false
        });
        if done_ok {
            // Any other capture overlaps the frame just decoded.
            self.captures.clear();
        }

        self.shift = ((self.shift << 1) | bit as u32) & self.sync_mask;
        let errs = (self.shift ^ self.sync_word).count_ones() as u8;
        if errs <= self.max_sync_errors && !done_ok {
            stats.syncs += 1;
            self.captures.push(Capture {
                bits: [0; hot::BLOCKS * hot::PAYLOAD_BITS],
                len: 0,
                sync_errors: errs,
            });
        }
        result
    }
}

/// Audio samples -> decoded frames.
pub struct Decoder {
    demod: Demodulator,
    framers: Vec<Framer>,
    stats: Stats,
    /// An EOT frame that waits for the bit after it.
    pending: Option<Decoded>,
    power: f64,
    power_alpha: f64,
    /// Recent input samples (ring), for the per-frame mean.
    recent: Vec<f32>,
    recent_pos: usize,
    sample_rate: f64,
    invert_bits: bool,
}

impl Decoder {
    /// EOT-only decoder.
    pub fn new(sample_rate: f64, cfg: Config) -> Self {
        Self::with_protocols(sample_rate, cfg, &[Protocol::Eot])
    }

    /// Decoder that looks for every protocol in `protos` on the same audio.
    pub fn with_protocols(sample_rate: f64, cfg: Config, protos: &[Protocol]) -> Self {
        // ~frame length (80 bits at 1200 baud = 67 ms) for the level average
        let power_alpha = 1.0 - (-1.0 / (0.067 * sample_rate)).exp();
        Decoder {
            demod: Demodulator::new(sample_rate),
            framers: protos
                .iter()
                .map(|&p| Framer::for_protocol(cfg, p))
                .collect(),
            stats: Stats::default(),
            pending: None,
            power: 0.0,
            power_alpha,
            // longest frame: HOT, 24 sync + 64 payload bits = 73 ms
            recent: vec![0.0; (0.08 * sample_rate).ceil() as usize + 1],
            recent_pos: 0,
            sample_rate,
            invert_bits: false,
        }
    }

    /// Complement every demodulated bit (mark and space tones swapped), for surveying
    /// unknown channels.
    pub fn invert_bits(mut self, on: bool) -> Self {
        self.invert_bits = on;
        self
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Whether a frame is complete but waits for the bit after it. It is the first frame that
    /// the next [`process`](Self::process) gives.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// End of the input: gives the frame that still waits for the bit after it.
    pub fn finish(&mut self, out: &mut Vec<Decoded>) {
        out.extend(self.pending.take());
    }

    /// Feed audio samples (any amplitude scale; full scale = 1.0 for the level estimate).
    pub fn process(&mut self, samples: &[f32], out: &mut Vec<Decoded>) {
        for &x in samples {
            self.stats.samples += 1;
            self.power += (x as f64 * x as f64 - self.power) * self.power_alpha;
            self.recent[self.recent_pos] = x;
            self.recent_pos = (self.recent_pos + 1) % self.recent.len();
            let Some(bit) = self.demod.push(x) else {
                continue;
            };
            let bit = bit ^ self.invert_bits as u8;
            self.stats.bits += 1;
            if let Some(mut d) = self.pending.take() {
                d.repeater = Some(bit != eot::DIRECT_BIT);
                out.push(d);
            }
            for fr in &mut self.framers {
                if let Some(Framed {
                    frame,
                    codeword,
                    corrected,
                    sync_errors,
                    late_bits,
                }) = fr.push(bit, &mut self.stats)
                {
                    self.stats.frames += 1;
                    if matches!(frame, Frame::Hot(_)) {
                        self.stats.hot_frames += 1;
                    }
                    if corrected > 0 {
                        self.stats.bch_corrected += 1;
                    }
                    let (sync_bits, payload) =
                        (frame.protocol().sync().1, frame.protocol().payload_bits());
                    let n = (((sync_bits as usize + payload) as f64 / BAUD) * self.sample_rate)
                        as usize;
                    let n = n.clamp(1, self.recent.len());
                    let late = (late_bits as f64 / BAUD * self.sample_rate) as u64;
                    let len = self.recent.len();
                    let carrier = match frame {
                        Frame::Eot(_) => {
                            let mut audio = self.recent.clone();
                            audio.rotate_left(self.recent_pos);
                            let bits =
                                eot::frame_bits(codeword).map(|b| b ^ self.invert_bits as u8);
                            carrier::measure(&audio, self.sample_rate, &bits)
                        }
                        Frame::Hot(_) => None,
                    };
                    let offset_hz = carrier.map_or_else(
                        || {
                            let sum: f64 = (1..=n)
                                .map(|k| self.recent[(self.recent_pos + len - k) % len] as f64)
                                .sum();
                            sum / n as f64 * HZ_PER_UNIT
                        },
                        |c| c.offset_hz,
                    ) as f32;
                    let d = Decoded {
                        frame,
                        codeword,
                        bch_corrected: corrected,
                        sync_errors,
                        // of the first block, also when a repeat was decoded
                        end_sample: (self.stats.samples - 1).saturating_sub(late),
                        level_dbfs: (10.0 * (self.power.max(1e-12)).log10() + 3.0103) as f32,
                        offset_hz,
                        carrier_quality: carrier.map(|c| c.quality as f32),
                        repeater: None,
                    };
                    match frame {
                        Frame::Eot(_) => self.pending = Some(d),
                        Frame::Hot(_) => out.push(d),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eot::{air_bits, ArmStatus, BatteryCondition};
    use crate::ffsk::modulate;

    fn frame(addr: u32) -> EotFrame {
        EotFrame::from_data(
            EotFrame {
                unit_addr: addr,
                pressure_psig: 88,
                battery_cond: BatteryCondition::Low,
                battery_charge_raw: 77,
                battery_used_pct: None,
                battery_charge_pct: None,
                message_type: 0,
                arm_status: ArmStatus::Normal,
                motion: true,
                marker_light: true,
                marker_battery: false,
                turbine: true,
                valve_circuit: false,
                confirmation: true,
                chaining: 0,
                spare: false,
            }
            .to_data(),
        )
    }

    /// Small deterministic PRNG so tests need no extra crates.
    struct Lcg(u64);
    impl Lcg {
        fn gauss(&mut self) -> f32 {
            let mut u = || {
                self.0 = self
                    .0
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
            };
            let (a, b) = (u(), u());
            ((-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()) as f32
        }
    }

    fn signal(frames: &[EotFrame], fs: f64, noise: f32, seed: u64) -> Vec<f32> {
        let mut rng = Lcg(seed);
        let mut audio: Vec<f32> = (0..(fs * 0.1) as usize).map(|_| 0.0).collect();
        for f in frames {
            audio.extend(modulate(&air_bits(f, 48), fs, 0.5));
            audio.extend((0..(fs * 0.05) as usize).map(|_| 0.0));
        }
        audio.iter().map(|x| x + noise * rng.gauss()).collect()
    }

    fn decode(audio: &[f32], fs: f64) -> Vec<Decoded> {
        let mut d = Decoder::new(fs, Config::default());
        let mut out = Vec::new();
        for chunk in audio.chunks(1000) {
            d.process(chunk, &mut out);
        }
        d.finish(&mut out);
        out
    }

    #[test]
    fn repeater_bit() {
        let fs = 48000.0;
        let f = frame(4242);
        let direct = air_bits(&f, 48);
        let mut copy = direct.clone();
        *copy.last_mut().unwrap() ^= 1;
        let mut audio = vec![0.0; 4800];
        for bits in [&direct, &copy] {
            audio.extend(modulate(bits, fs, 0.5));
            audio.extend(vec![0.0; 48_000]);
        }
        let got = decode(&audio, fs);
        let bits: Vec<_> = got.iter().map(|d| d.repeater).collect();
        assert_eq!(bits, [Some(false), Some(true)]);
        // the bit changes nothing else, and the frame still ends where it did before
        assert_eq!(got[0].frame, got[1].frame);
        assert!((got[0].level_dbfs - got[1].level_dbfs).abs() < 0.1);
        let end = 4800.0 + (direct.len() - 1) as f64 * fs / BAUD;
        let late = got[0].end_sample as f64 - end;
        assert!((0.0..100.0).contains(&late), "{late}");
        // the input stops before the bit: the frame is not lost
        let mut d = Decoder::new(fs, Config::default());
        let mut out = Vec::new();
        d.process(&audio[..got[0].end_sample as usize + 1], &mut out);
        assert!(out.is_empty() && d.has_pending());
        d.finish(&mut out);
        assert_eq!((out.len(), out[0].repeater), (1, None));
        assert!(!d.has_pending());
    }

    #[test]
    fn clean_roundtrip_at_common_rates() {
        let frames = [frame(1), frame(10690), frame(0x1ffff)];
        for fs in [8000.0, 16000.0, 22050.0, 44100.0, 48000.0] {
            let got = decode(&signal(&frames, fs, 0.0, 1), fs);
            let addrs: Vec<u32> = got.iter().map(|d| d.frame.unit_addr()).collect();
            assert_eq!(addrs, vec![1, 10690, 0x1ffff], "fs={fs}");
            assert!(got
                .iter()
                .all(|d| d.frame == Frame::Eot(frame(d.frame.unit_addr()))));
        }
    }

    #[test]
    fn decodes_with_noise() {
        // 0.5 amplitude tone, noise sigma 0.25 -> ~6 dB SNR in the full audio band
        let frames: Vec<EotFrame> = (0..20).map(|i| frame(1000 + i)).collect();
        let got = decode(&signal(&frames, 16000.0, 0.25, 7), 16000.0);
        assert!(got.len() >= 18, "decoded {} of 20", got.len());
        assert!(got
            .iter()
            .all(|d| d.frame == Frame::Eot(frame(d.frame.unit_addr()))));
    }

    #[test]
    #[ignore = "parameter sweep, run with --ignored --nocapture"]
    fn sweep() {
        let frames: Vec<EotFrame> = (0..50).map(|i| frame(1000 + i)).collect();
        for noise in [0.25f32, 0.35, 0.5] {
            for pre in [false, true] {
                for gain in [0.05, 0.1, 0.2, 0.3, 0.5] {
                    let fs = 16000.0;
                    let audio = signal(&frames, fs, noise, 7);
                    let mut d = Decoder::new(fs, Config::default());
                    d.demod = Demodulator::with_options(fs, gain, pre);
                    let mut out = Vec::new();
                    d.process(&audio, &mut out);
                    println!("noise {noise} pre {pre} gain {gain}: {}/50", out.len());
                }
            }
        }
    }

    #[test]
    fn pure_noise_gives_no_frames() {
        let mut rng = Lcg(42);
        let fs = 16000.0;
        let audio: Vec<f32> = (0..(fs as usize * 60)).map(|_| 0.3 * rng.gauss()).collect();
        assert!(decode(&audio, fs).is_empty());
    }

    #[test]
    fn corrects_single_bit_error_on_air() {
        let f = frame(4242);
        let mut bits = air_bits(&f, 48);
        let n = bits.len();
        bits[n - 31] ^= 1;
        let mut audio = vec![0.0; 1600];
        audio.extend(modulate(&bits, 16000.0, 0.5));
        audio.extend(vec![0.0; 1600]);
        let got = decode(&audio, 16000.0);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].frame, Frame::Eot(f));
        assert_eq!(got[0].bch_corrected, 1);
    }

    fn hot(addr: u32, cmd: u8) -> HotFrame {
        let f = HotFrame {
            unit_addr: addr,
            command_code: cmd,
            header: 0,
            ..HotFrame::from_data(0, true)
        };
        HotFrame::from_data(f.to_data(), true)
    }

    fn hot_signal(frames: &[HotFrame], fs: f64, noise: f32, seed: u64) -> Vec<f32> {
        let mut rng = Lcg(seed);
        let mut audio = vec![0f32; (fs * 0.1) as usize];
        for f in frames {
            audio.extend(modulate(&hot::air_bits(f, 48), fs, 0.5));
            audio.extend(vec![0f32; (fs * 0.05) as usize]);
        }
        audio.iter().map(|x| x + noise * rng.gauss()).collect()
    }

    fn decode_with(audio: &[f32], fs: f64, protos: &[Protocol]) -> Vec<Decoded> {
        let mut d = Decoder::with_protocols(fs, Config::default(), protos);
        let mut out = Vec::new();
        for chunk in audio.chunks(1000) {
            d.process(chunk, &mut out);
        }
        d.finish(&mut out);
        out
    }

    #[test]
    fn hot_roundtrip_clean_and_noisy() {
        let frames: Vec<HotFrame> = (0..20)
            .map(|i| hot(60000 + i, if i % 2 == 0 { 0x55 } else { 0xAA }))
            .collect();
        for (noise, min) in [(0.0, 20), (0.35, 18)] {
            let got = decode_with(
                &hot_signal(&frames, 48000.0, noise, 9),
                48000.0,
                &[Protocol::Hot],
            );
            assert!(got.len() >= min, "noise {noise}: {} of 20", got.len());
            for d in &got {
                let h = d.hot().unwrap();
                assert_eq!(*h, hot(h.unit_addr, h.command_code));
                assert!(h.parity_ok);
            }
        }
    }

    #[test]
    fn eot_and_hot_on_one_stream() {
        let fs = 16000.0;
        let mut audio = vec![0f32; 1600];
        audio.extend(modulate(&eot::air_bits(&frame(4242), 48), fs, 0.5));
        audio.extend(vec![0f32; 800]);
        audio.extend(modulate(&hot::air_bits(&hot(4242, 0x55), 48), fs, 0.5));
        audio.extend(vec![0f32; 1600]);
        let got = decode_with(&audio, fs, &[Protocol::Eot, Protocol::Hot]);
        let kinds: Vec<Protocol> = got.iter().map(|d| d.frame.protocol()).collect();
        assert_eq!(kinds, vec![Protocol::Eot, Protocol::Hot]);
        assert!(got.iter().all(|d| d.frame.unit_addr() == 4242));
        // an EOT-only decoder must not report the HOT frame, and vice versa
        assert_eq!(decode_with(&audio, fs, &[Protocol::Eot]).len(), 1);
        assert_eq!(decode_with(&audio, fs, &[Protocol::Hot]).len(), 1);
    }

    #[test]
    fn hot_corrects_three_bit_errors_on_air() {
        let f = hot(31337, 0xAA);
        let mut bits = hot::air_bits(&f, 48);
        // the first of the three blocks
        let n = bits.len() - 2 * hot::PAYLOAD_BITS;
        for k in [n - 60, n - 31, n - 5] {
            bits[k] ^= 1;
        }
        let mut audio = vec![0.0; 1600];
        audio.extend(modulate(&bits, 16000.0, 0.5));
        audio.extend(vec![0.0; 1600]);
        let got = decode_with(&audio, 16000.0, &[Protocol::Hot]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].frame, Frame::Hot(f));
        assert_eq!(got[0].bch_corrected, 3);
    }

    #[test]
    fn pure_noise_gives_no_hot_frames() {
        let mut rng = Lcg(4242);
        let fs = 16000.0;
        let audio: Vec<f32> = (0..(fs as usize * 120))
            .map(|_| 0.3 * rng.gauss())
            .collect();
        assert!(decode_with(&audio, fs, &[Protocol::Eot, Protocol::Hot]).is_empty());
    }

    /// A HOT command whose first block is damaged is read from a repeat, once, with the time of
    /// its first block.
    #[test]
    fn hot_repeats() {
        let f = hot(13579, hot::CMD_STATUS_REQUEST);
        let clean = hot::air_bits(&f, 48);
        let at = clean.len() - hot::BLOCKS * hot::PAYLOAD_BITS;
        let run = |bits: &[u8]| {
            let mut fr = Framer::for_protocol(Config::default(), Protocol::Hot);
            let mut st = Stats::default();
            let got: Vec<Framed> = bits.iter().filter_map(|&b| fr.push(b, &mut st)).collect();
            (got, st.bch_failed)
        };
        let hit = |bits: &mut [u8], block: usize, errors: &[usize]| {
            for e in errors {
                bits[at + block * hot::PAYLOAD_BITS + e] ^= 1;
            }
        };
        let ten: Vec<usize> = (0..10).map(|i| 3 + 6 * i).collect();
        let other: Vec<usize> = ten.iter().map(|e| e + 1).collect();
        let third: Vec<usize> = ten.iter().map(|e| e + 2).collect();
        // clean: once, from the first block
        let (got, _) = run(&clean);
        assert_eq!((got.len(), got[0].late_bits), (1, 0));
        // first block damaged: the second; first two damaged: the third
        let mut b = clean.clone();
        hit(&mut b, 0, &ten);
        let (got, failed) = run(&b);
        assert_eq!((got.len(), got[0].late_bits, failed), (1, 64, 0));
        assert_eq!(got[0].frame, Frame::Hot(f));
        hit(&mut b, 1, &other);
        assert_eq!(run(&b).0[0].late_bits, 128);
        // all three damaged in different places: the majority
        hit(&mut b, 2, &third);
        let (got, _) = run(&b);
        assert_eq!(
            (got.len(), got[0].frame, got[0].corrected),
            (1, Frame::Hot(f), 0)
        );
        // all three damaged in the same place: nothing, one failure
        let mut b = clean.clone();
        for block in 0..3 {
            hit(&mut b, block, &ten);
        }
        assert_eq!(run(&b), (vec![], 1));
    }
}
