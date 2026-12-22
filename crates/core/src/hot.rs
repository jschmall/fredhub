//! HOT (head-of-train -> rear) frame layout and parsing.
//!
//! Layout (from public reverse-engineering work, see NOTICE.md, checked against
//! real captures): an alternating bit-sync preamble, a 24-bit frame sync
//! `100011110001000100101001`, then 64 bits: 30 data bits (LSB first per field),
//! 33 BCH(63,30) check bits (MSB first, no key), and an odd-parity bit over the
//! 63 code bits. The 64 bits are sent three times.
//!
//! Some head-end units send a few non-alternating bits (e.g. `0110011`) between
//! the preamble and the frame sync, so fredd syncs on the frame sync alone.

use crate::bch::HOT as CODE;
use serde::Serialize;

/// 24-bit frame sync, first bit in the MSB (searched for without the preamble).
pub const FRAME_SYNC: u32 = 0b1000_1111_0001_0001_0010_1001;
pub const SYNC_WORD: u32 = FRAME_SYNC;
pub const SYNC_BITS: u32 = 24;
/// 30 data + 33 check + 1 parity.
pub const PAYLOAD_BITS: usize = 64;
/// The payload is sent three times in a row after one frame sync.
pub const BLOCKS: usize = 3;

pub const CMD_STATUS_REQUEST: u8 = 0x55;
pub const CMD_EMERGENCY: u8 = 0xAA;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HotCommand {
    StatusRequest,
    Emergency,
    Unknown,
}

/// Decoded HOT data fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HotFrame {
    /// Address of the EOT unit the command is for.
    pub unit_addr: u32,
    pub command: HotCommand,
    pub command_code: u8,
    /// Data bits 0-4 as one number: `chaining` (low 2 bits) and `message_type` (high 3).
    pub header: u8,
    /// First/last block flags of a chained message; 3 = a message of one block.
    pub chaining: u8,
    pub message_type: u8,
    /// The trailing odd-parity bit matched.
    pub parity_ok: bool,
}

impl HotFrame {
    pub fn from_data(data: u64, parity_ok: bool) -> Self {
        let command_code = ((data >> 22) & 0xff) as u8;
        HotFrame {
            header: (data & 0x1f) as u8,
            chaining: (data & 3) as u8,
            message_type: ((data >> 2) & 7) as u8,
            unit_addr: ((data >> 5) & 0x1_ffff) as u32,
            command_code,
            command: match command_code {
                CMD_STATUS_REQUEST => HotCommand::StatusRequest,
                CMD_EMERGENCY => HotCommand::Emergency,
                _ => HotCommand::Unknown,
            },
            parity_ok,
        }
    }

    pub fn to_data(&self) -> u64 {
        (self.header as u64 & 0x1f)
            | ((self.unit_addr as u64 & 0x1_ffff) << 5)
            | ((self.command_code as u64) << 22)
    }
}

/// Bits after the sync word -> (codeword, parity bit as received).
pub fn payload_to_codeword(bits: &[u8]) -> (u64, u8) {
    let data = bits[..30]
        .iter()
        .enumerate()
        .fold(0u64, |d, (k, &b)| d | (b as u64 & 1) << k);
    let check = bits[30..63]
        .iter()
        .fold(0u64, |c, &b| (c << 1) | (b as u64 & 1));
    (CODE.codeword(data, check), bits[63] & 1)
}

/// Odd-parity bit for the 63 code bits (all 64 bits then hold an odd number of ones).
/// Every real frame seen so far follows this.
pub fn parity(cw: u64) -> u8 {
    1 ^ (cw.count_ones() & 1) as u8
}

pub fn codeword_to_payload(cw: u64) -> [u8; PAYLOAD_BITS] {
    let data = CODE.data_of(cw);
    let check = CODE.check_of(cw);
    let mut bits = [0u8; PAYLOAD_BITS];
    for (k, b) in bits[..30].iter_mut().enumerate() {
        *b = ((data >> k) & 1) as u8;
    }
    for (i, b) in bits[30..63].iter_mut().enumerate() {
        *b = ((check >> (32 - i)) & 1) as u8;
    }
    bits[63] = parity(cw);
    bits
}

/// Full on-air bit sequence: alternating preamble ending `...010101`, frame sync, the payload
/// [`BLOCKS`] times.
pub fn air_bits(frame: &HotFrame, preamble_bits: usize) -> Vec<u8> {
    let n = preamble_bits.max(6);
    let mut out: Vec<u8> = (0..n).map(|i| ((n - i) % 2 == 1) as u8).collect();
    out.extend((0..24).rev().map(|i| ((FRAME_SYNC >> i) & 1) as u8));
    let data = frame.to_data();
    let block = codeword_to_payload(CODE.codeword(data, CODE.check(data)));
    for _ in 0..BLOCKS {
        out.extend_from_slice(&block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_word_follows_preamble() {
        let bits = air_bits(&HotFrame::from_data(0, true), 6);
        let w = bits[6..30].iter().fold(0u32, |a, &b| (a << 1) | b as u32);
        assert_eq!(w, SYNC_WORD);
    }

    /// Frames as received (raw = corrected codeword, parity bit as received). The first has the
    /// layout of a real status request with a made-up unit address, encoded with `CODE`.
    #[test]
    fn real_frames() {
        for (raw, unit, parity_bit) in [
            (0x2a8d_42c6_bf3c_77cf_u64, 13579, 1),
            (0x2ae1_a7c7_d259_7a66, 99999, 1),
        ] {
            assert_eq!(CODE.syndrome(raw), 0);
            let f = HotFrame::from_data(CODE.data_of(raw), parity(raw) == parity_bit);
            assert_eq!(
                (f.unit_addr, f.command, f.header, f.parity_ok),
                (unit, HotCommand::StatusRequest, 3, true)
            );
            assert_eq!((f.chaining, f.message_type), (3, 0));
        }
    }

    #[test]
    fn roundtrip() {
        for (addr, cmd) in [
            (13579u32, CMD_STATUS_REQUEST),
            (1, CMD_EMERGENCY),
            (0x1_ffff, 0x12),
        ] {
            let f = HotFrame {
                unit_addr: addr,
                command_code: cmd,
                header: 0b10110,
                ..HotFrame::from_data(0, true)
            };
            let f = HotFrame::from_data(f.to_data(), true);
            let bits = air_bits(&f, 24);
            let (cw, p) = payload_to_codeword(&bits[bits.len() - 64..]);
            assert_eq!(CODE.syndrome(cw), 0);
            assert_eq!(p, parity(cw));
            assert_eq!(HotFrame::from_data(CODE.data_of(cw), true), f);
        }
        assert_eq!(
            HotFrame::from_data(0xAA << 22, true).command,
            HotCommand::Emergency
        );
    }
}
