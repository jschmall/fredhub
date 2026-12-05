//! Audio -> EOT frames: FFSK demodulation, sync search, BCH check, parsing.

use crate::bch;
use crate::eot::{self, EotFrame, PAYLOAD_BITS, SYNC_BITS, SYNC_WORD};
use crate::ffsk::Demodulator;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    /// Bit errors tolerated in the 17-bit sync word.
    pub max_sync_errors: u8,
    /// Bit errors the BCH decoder may correct (0..=2).
    pub max_bch_errors: u8,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            max_sync_errors: 1,
            max_bch_errors: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    pub frame: EotFrame,
    /// Corrected codeword (check bits un-keyed): `data << 18 | check`.
    pub codeword: u64,
    pub bch_corrected: u8,
    pub sync_errors: u8,
    /// Index (in input samples) of the last sample of the frame.
    pub end_sample: u64,
    /// RMS input level around the frame, dBFS.
    pub level_dbfs: f32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub samples: u64,
    pub bits: u64,
    pub syncs: u64,
    pub frames: u64,
    pub bch_corrected: u64,
    pub bch_failed: u64,
}

struct Capture {
    bits: [u8; PAYLOAD_BITS],
    len: usize,
    sync_errors: u8,
}

/// Bit stream -> frames. Several captures can run at once, so a false sync
/// just before a real frame does not swallow it.
pub struct Framer {
    cfg: Config,
    shift: u32,
    captures: Vec<Capture>,
}

impl Framer {
    pub fn new(cfg: Config) -> Self {
        Framer {
            cfg,
            shift: 0,
            captures: Vec::new(),
        }
    }

    /// Push one bit; returns (frame, codeword, corrected, sync_errors) on success, and
    /// counts BCH failures in `stats`.
    pub fn push(&mut self, bit: u8, stats: &mut Stats) -> Option<(EotFrame, u64, u8, u8)> {
        let mut result = None;
        let mut done_ok = false;
        self.captures.retain_mut(|c| {
            if done_ok {
                return false;
            }
            c.bits[c.len] = bit;
            c.len += 1;
            if c.len < PAYLOAD_BITS {
                return true;
            }
            let cw = eot::payload_to_codeword(&c.bits);
            match bch::correct(cw, self.cfg.max_bch_errors) {
                Some((fixed, n)) => {
                    result = Some((
                        EotFrame::from_data(bch::data_of(fixed)),
                        fixed,
                        n,
                        c.sync_errors,
                    ));
                    done_ok = true;
                }
                None => stats.bch_failed += 1,
            }
            false
        });
        if done_ok {
            // Any other capture overlaps the frame just decoded.
            self.captures.clear();
        }

        self.shift = ((self.shift << 1) | bit as u32) & ((1 << SYNC_BITS) - 1);
        let errs = (self.shift ^ SYNC_WORD).count_ones() as u8;
        if errs <= self.cfg.max_sync_errors && !done_ok {
            stats.syncs += 1;
            self.captures.push(Capture {
                bits: [0; PAYLOAD_BITS],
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
    framer: Framer,
    stats: Stats,
    power: f64,
    power_alpha: f64,
}

impl Decoder {
    pub fn new(sample_rate: f64, cfg: Config) -> Self {
        // ~frame length (80 bits at 1200 baud = 67 ms) for the level average
        let power_alpha = 1.0 - (-1.0 / (0.067 * sample_rate)).exp();
        Decoder {
            demod: Demodulator::new(sample_rate),
            framer: Framer::new(cfg),
            stats: Stats::default(),
            power: 0.0,
            power_alpha,
        }
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Feed audio samples (any amplitude scale; full scale = 1.0 for the level estimate).
    pub fn process(&mut self, samples: &[f32], out: &mut Vec<Decoded>) {
        for &x in samples {
            self.stats.samples += 1;
            self.power += (x as f64 * x as f64 - self.power) * self.power_alpha;
            let Some(bit) = self.demod.push(x) else {
                continue;
            };
            self.stats.bits += 1;
            if let Some((frame, codeword, corrected, sync_errors)) =
                self.framer.push(bit, &mut self.stats)
            {
                self.stats.frames += 1;
                if corrected > 0 {
                    self.stats.bch_corrected += 1;
                }
                out.push(Decoded {
                    frame,
                    codeword,
                    bch_corrected: corrected,
                    sync_errors,
                    end_sample: self.stats.samples - 1,
                    level_dbfs: (10.0 * (self.power.max(1e-12)).log10() + 3.0103) as f32,
                });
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
                battery_charge_pct: 0,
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
        out
    }

    #[test]
    fn clean_roundtrip_at_common_rates() {
        let frames = [frame(1), frame(10690), frame(0x1ffff)];
        for fs in [8000.0, 16000.0, 22050.0, 44100.0, 48000.0] {
            let got = decode(&signal(&frames, fs, 0.0, 1), fs);
            let addrs: Vec<u32> = got.iter().map(|d| d.frame.unit_addr).collect();
            assert_eq!(addrs, vec![1, 10690, 0x1ffff], "fs={fs}");
            assert!(got.iter().all(|d| d.frame == frame(d.frame.unit_addr)));
        }
    }

    #[test]
    fn decodes_with_noise() {
        // 0.5 amplitude tone, noise sigma 0.25 -> ~6 dB SNR in the full audio band
        let frames: Vec<EotFrame> = (0..20).map(|i| frame(1000 + i)).collect();
        let got = decode(&signal(&frames, 16000.0, 0.25, 7), 16000.0);
        assert!(got.len() >= 18, "decoded {} of 20", got.len());
        assert!(got.iter().all(|d| d.frame == frame(d.frame.unit_addr)));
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
        bits[n - 30] ^= 1;
        let mut audio = vec![0.0; 1600];
        audio.extend(modulate(&bits, 16000.0, 0.5));
        audio.extend(vec![0.0; 1600]);
        let got = decode(&audio, 16000.0);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].frame, f);
        assert_eq!(got[0].bch_corrected, 1);
    }
}
