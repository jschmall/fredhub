//! ITC (220 MHz PTC radio) receiver: complex baseband for one 25 kHz channel in, link-layer
//! packets out. Clean-room implementation from the protocol facts in `docs/technical/itc.md`.
//!
//! Chain: pi/4-DQPSK (8 ksym/s half rate and 16 ksym/s full rate, both searched) -> 64-bit
//! sync -> tail-biting K=7 header -> byte de-interleave -> RS(16,12) -> CRC-16/ARC -> [`link`].
//!
//! ```no_run
//! use fredhub_core::itc::ItcReceiver;
//! # let iq = vec![];
//! let mut rx = ItcReceiver::new(48_000.0);
//! let mut packets = Vec::new();
//! rx.process(&iq, &mut packets);
//! rx.finish(&mut packets);
//! for p in packets.iter().filter(|p| p.ok) {
//!     println!("{} {:?}", p.ty, p.message());
//! }
//! ```

pub mod codes;
pub mod conv;
pub mod crc;
pub mod demod;
pub mod frame;
pub mod link;
pub mod rs;
pub mod wideband;

use crate::iq::C32;
use serde::Serialize;

pub use link::Message;

/// Data rate of a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Mode {
    /// Half rate: 8 ksym/s, 16 kbps.
    HR,
    /// Full rate: 16 ksym/s, 32 kbps.
    FR,
}

impl Mode {
    pub fn symbol_rate(self) -> f64 {
        match self {
            Mode::HR => 8_000.0,
            Mode::FR => 16_000.0,
        }
    }
}

/// One packet with a valid header. `ok` = every RS block decoded and the CRC-16 holds;
/// only those packets should be trusted.
#[derive(Debug, Clone, Serialize)]
pub struct ItcPacket {
    /// Input sample index of the start of the sync word.
    pub sample: u64,
    pub mode: Mode,
    /// Header length: payload bytes + CRC.
    pub len: u16,
    /// Link type.
    #[serde(rename = "type")]
    pub ty: u8,
    pub ok: bool,
    /// Corrected bytes per RS block, -1 = uncorrectable.
    pub rs: Vec<i8>,
    pub sync_errors: u32,
    /// Coded header bits that differ from the re-encoded header.
    pub header_errors: u32,
    /// The 48 received coded header bits (hard decisions, first bit in bit 47).
    #[serde(skip)]
    pub header_coded: u64,
    pub freq_offset_hz: f32,
    /// The L bytes after RS (payload, tail, CRC).
    #[serde(skip)]
    pub body: Vec<u8>,
}

impl ItcPacket {
    /// Link payload (see [`frame::payload_len`]).
    pub fn payload(&self) -> &[u8] {
        &self.body[..frame::payload_len(self.ty, self.body.len())]
    }

    /// The 4 bytes between payload and CRC for types other than 0x01-0x05 and 0x70 (the HMAC
    /// for wayside types, per the docs); empty otherwise.
    pub fn tail(&self) -> &[u8] {
        let n = self.body.len().saturating_sub(2);
        &self.body[frame::payload_len(self.ty, self.body.len()).min(n)..n]
    }

    /// Typed view of the payload; `None` when the CRC failed.
    pub fn message(&self) -> Option<Message> {
        self.ok.then(|| link::parse(self.ty, self.payload()))
    }
}

/// Counters per rate.
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Stats {
    pub hr: demod::RateStats,
    pub fr: demod::RateStats,
}

/// Receiver for one channel. Feed complex baseband centred on the channel (48 kS/s, or a rate
/// that divides 96 kS/s, the half-rate demod's 12 samples per symbol).
pub struct ItcReceiver {
    hr: demod::Demod,
    fr: demod::Demod,
}

impl ItcReceiver {
    pub fn new(sample_rate: f64) -> Self {
        ItcReceiver {
            hr: demod::Demod::new(Mode::HR, sample_rate),
            fr: demod::Demod::new(Mode::FR, sample_rate),
        }
    }

    /// Decode a block of samples. Packets are appended as soon as they are complete, half-rate
    /// ones first within a call.
    pub fn process(&mut self, iq: &[C32], out: &mut Vec<ItcPacket>) {
        self.hr.process(iq, out);
        self.fr.process(iq, out);
    }

    /// Decode what is left at the end of the input.
    pub fn finish(&mut self, out: &mut Vec<ItcPacket>) {
        self.hr.finish(out);
        self.fr.finish(out);
    }

    pub fn stats(&self) -> Stats {
        Stats {
            hr: self.hr.stats,
            fr: self.fr.stats,
        }
    }
}

/// Bits on air (sync, header, body) for a packet; test and simulation helper.
pub fn packet_bits(ty: u8, payload_and_tail: &[u8]) -> Vec<u8> {
    let mut body = payload_and_tail.to_vec();
    body.extend(crc::crc16_arc(&body).to_le_bytes());
    let h = frame::Header {
        len: body.len() as u16,
        mode: frame::MODE,
        ty,
    };
    let mut bits: Vec<u8> = (0..64)
        .rev()
        .map(|i| (frame::SYNC >> i & 1) as u8)
        .collect();
    bits.extend(conv::encode_tailbiting(frame::header_word(h), 24));
    for b in frame::encode_body(&body) {
        bits.extend((0..8).rev().map(|i| b >> i & 1));
    }
    bits
}

/// pi/4-DQPSK modulator at 48 kS/s for tests: shaped with a low-pass filter (the real pulse
/// shape is not documented).
pub fn modulate(bits: &[u8], mode: Mode, freq_offset_hz: f64) -> Vec<C32> {
    use std::f64::consts::{FRAC_PI_4, TAU};
    let fs = 192_000.0;
    let sps = (fs / mode.symbol_rate()) as usize;
    let mut phase = 0.0f64;
    let mut syms = vec![C32::default(); 64 * sps];
    // a few idle symbols first so the sync is preceded by signal
    let mut all = vec![0u8; 16];
    all.extend_from_slice(bits);
    all.extend([0u8; 16]);
    for d in all.chunks(2) {
        let dphi = match (d[0], d.get(1).copied().unwrap_or(0)) {
            (0, 0) => FRAC_PI_4,
            (0, _) => 3.0 * FRAC_PI_4,
            (_, 0) => -FRAC_PI_4,
            _ => -3.0 * FRAC_PI_4,
        };
        phase += dphi;
        for _ in 0..sps {
            syms.push(C32 {
                re: phase.cos() as f32,
                im: phase.sin() as f32,
            });
        }
    }
    syms.extend(vec![C32::default(); 64 * sps]);
    let h = crate::iq::lowpass(0.6 * mode.symbol_rate(), fs, 8 * sps + 1);
    let mut out = Vec::new();
    for n in (h.len()..syms.len()).step_by(4) {
        let mut acc = C32::default();
        for (k, t) in h.iter().enumerate() {
            acc.re += t * syms[n - k].re;
            acc.im += t * syms[n - k].im;
        }
        let w = TAU * freq_offset_hz * (n as f64 / fs);
        let (s, c) = (w.sin() as f32, w.cos() as f32);
        out.push(C32 {
            re: 0.5 * (acc.re * c - acc.im * s),
            im: 0.5 * (acc.re * s + acc.im * c),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(iq: &[C32]) -> Vec<ItcPacket> {
        let mut rx = ItcReceiver::new(48_000.0);
        let mut out = Vec::new();
        for c in iq.chunks(1000) {
            rx.process(c, &mut out);
        }
        rx.finish(&mut out);
        out
    }

    #[test]
    fn synthetic_packets_both_rates() {
        let payload: Vec<u8> = (0..43u8).map(|i| i.wrapping_mul(37)).collect();
        for (mode, off) in [
            (Mode::HR, 0.0),
            (Mode::FR, 0.0),
            (Mode::HR, 300.0),
            (Mode::FR, -600.0),
        ] {
            let iq = modulate(&packet_bits(0x70, &payload), mode, off);
            let got = run(&iq);
            let ok: Vec<_> = got.iter().filter(|p| p.ok).collect();
            assert_eq!(ok.len(), 1, "{mode:?} {off}: {got:?}");
            assert_eq!(ok[0].mode, mode);
            assert_eq!(ok[0].ty, 0x70);
            assert_eq!(ok[0].payload(), &payload[..]);
        }
    }

    #[test]
    fn back_to_back_and_tail() {
        let mut bits = packet_bits(
            0x33,
            &[
                0xb5, 0xad, 0x7f, 0xbb, 0x73, 0x82, 0x07, 0x4f, 0x73, 0x80, 1, 2, 3, 4,
            ],
        );
        bits.extend(packet_bits(0x01, &[0x49, 0, 1, 0x48, 0, 2, 0, 0, 0x2d]));
        let got: Vec<_> = run(&modulate(&bits, Mode::FR, 0.0))
            .into_iter()
            .filter(|p| p.ok)
            .collect();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].tail(), &[1, 2, 3, 4]);
        assert_eq!(got[0].payload().len(), 10);
        assert!(matches!(got[0].message(), Some(Message::Wayside(_))));
        assert!(matches!(got[1].message(), Some(Message::Qstat(_))));
    }

    #[test]
    fn noise_gives_no_packets() {
        let mut x: u32 = 12345;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) - 0.5
        };
        let iq: Vec<C32> = (0..480_000)
            .map(|_| C32 {
                re: rnd(),
                im: rnd(),
            })
            .collect();
        assert!(run(&iq).iter().all(|p| !p.ok));
    }
}
