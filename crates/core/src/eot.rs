//! EOT (rear-of-train -> head-of-train) frame layout and field parsing.
//!
//! On air, after the bit-sync preamble (`...101010`), a frame is 74 bits:
//! 11 frame-sync bits `11100010010`, 45 data bits, 18 check bits.
//! Data bit `k` (0-based, in air order) is the coefficient of `x^k` in the
//! BCH data polynomial, and multi-bit fields are sent LSB first.
//! Check bits are sent MSB first, XORed with [`crate::bch::CHECK_KEY`].
//! One more bit follows the frame, outside the check bits: [`DIRECT_BIT`] when the train sent
//! it, the other value when a repeater on the ground sent a copy.

use crate::bch;
use serde::Serialize;

/// Last 6 bits of the bit-sync preamble plus the 11-bit frame sync, first bit in the MSB.
pub const SYNC_WORD: u32 = 0b1_0101_0111_0001_0010;
pub const SYNC_BITS: u32 = 17;
/// The 11-bit frame sync alone.
pub const FRAME_SYNC: u32 = 0b111_0001_0010;
/// Bits after the 17-bit sync word: 45 data + 18 check.
pub const PAYLOAD_BITS: usize = 63;
/// The bit after a frame that comes from the train itself (a repeater sends the other value).
pub const DIRECT_BIT: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryCondition {
    NotMonitored,
    VeryLow,
    Low,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmStatus {
    Normal,
    Arming,
    Armed,
}

/// Decoded EOT data fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EotFrame {
    pub unit_addr: u32,
    pub pressure_psig: u8,
    pub battery_cond: BatteryCondition,
    /// Raw 7-bit battery field: percent of the charge used (0..=100; 101..=127 = no valid data).
    pub battery_charge_raw: u8,
    /// Percent of the battery charge used; `None` when the unit sends no valid value.
    pub battery_used_pct: Option<u8>,
    /// Percent of the battery charge left (100 - used).
    pub battery_charge_pct: Option<u8>,
    pub message_type: u8,
    pub arm_status: ArmStatus,
    pub motion: bool,
    pub marker_light: bool,
    pub marker_battery: bool,
    pub turbine: bool,
    pub valve_circuit: bool,
    pub confirmation: bool,
    pub chaining: u8,
    pub spare: bool,
}

fn field(data: u64, lsb: u32, width: u32) -> u64 {
    (data >> lsb) & ((1 << width) - 1)
}

impl EotFrame {
    /// Parse the 45 data bits.
    pub fn from_data(data: u64) -> Self {
        let bit = |k: u32| field(data, k, 1) == 1;
        let battery_cond = match field(data, 2, 2) {
            3 => BatteryCondition::Ok,
            2 => BatteryCondition::Low,
            1 => BatteryCondition::VeryLow,
            _ => BatteryCondition::NotMonitored,
        };
        let message_type = field(data, 4, 3) as u8;
        let confirmation = bit(40);
        let arm_status = match (message_type, confirmation) {
            (7, false) => ArmStatus::Arming,
            (7, true) => ArmStatus::Armed,
            _ => ArmStatus::Normal,
        };
        let raw = field(data, 32, 7) as u8;
        let used = (raw <= 100).then_some(raw);
        EotFrame {
            chaining: field(data, 0, 2) as u8,
            battery_cond,
            message_type,
            unit_addr: field(data, 7, 17) as u32,
            pressure_psig: field(data, 24, 7) as u8,
            battery_charge_raw: raw,
            battery_used_pct: used,
            battery_charge_pct: used.map(|u| 100 - u),
            spare: bit(31),
            valve_circuit: bit(39),
            confirmation,
            turbine: bit(41),
            motion: bit(42),
            marker_battery: bit(43),
            marker_light: bit(44),
            arm_status,
        }
    }

    /// Inverse of [`from_data`](Self::from_data) (arm status and percentages are derived, so ignored).
    pub fn to_data(&self) -> u64 {
        let b = |v: bool, k: u32| (v as u64) << k;
        let cond = match self.battery_cond {
            BatteryCondition::Ok => 3,
            BatteryCondition::Low => 2,
            BatteryCondition::VeryLow => 1,
            BatteryCondition::NotMonitored => 0,
        };
        (self.chaining as u64 & 3)
            | (cond << 2)
            | ((self.message_type as u64 & 7) << 4)
            | ((self.unit_addr as u64 & 0x1_ffff) << 7)
            | ((self.pressure_psig as u64 & 0x7f) << 24)
            | ((self.battery_charge_raw as u64 & 0x7f) << 32)
            | b(self.spare, 31)
            | b(self.valve_circuit, 39)
            | b(self.confirmation, 40)
            | b(self.turbine, 41)
            | b(self.motion, 42)
            | b(self.marker_battery, 43)
            | b(self.marker_light, 44)
    }
}

/// Bits that follow the sync word on air -> codeword (check bits un-keyed).
pub fn payload_to_codeword(bits: &[u8; PAYLOAD_BITS]) -> u64 {
    let data = bits[..45]
        .iter()
        .enumerate()
        .fold(0u64, |d, (k, &b)| d | (b as u64 & 1) << k);
    // check bits are sent MSB first
    let check = bits[45..]
        .iter()
        .fold(0u32, |c, &b| (c << 1) | (b as u32 & 1));
    bch::codeword(data, check ^ bch::CHECK_KEY)
}

/// Codeword -> bits as sent after the sync word.
pub fn codeword_to_payload(cw: u64) -> [u8; PAYLOAD_BITS] {
    let data = bch::data_of(cw);
    let check = (cw as u32 & ((1 << 18) - 1)) ^ bch::CHECK_KEY;
    let mut bits = [0u8; PAYLOAD_BITS];
    for (k, b) in bits[..45].iter_mut().enumerate() {
        *b = ((data >> k) & 1) as u8;
    }
    for (i, b) in bits[45..].iter_mut().enumerate() {
        *b = ((check >> (17 - i)) & 1) as u8;
    }
    bits
}

/// The 80 bits of a frame that the decoder looks for: sync word, data and check bits.
pub fn frame_bits(cw: u64) -> [u8; SYNC_BITS as usize + PAYLOAD_BITS] {
    let payload = codeword_to_payload(cw);
    std::array::from_fn(|i| match i.checked_sub(SYNC_BITS as usize) {
        None => ((SYNC_WORD >> (SYNC_BITS as usize - 1 - i)) & 1) as u8,
        Some(k) => payload[k],
    })
}

/// Full on-air bit sequence for a frame: `preamble_bits` of alternating bit sync
/// (ending in `...1010`), then the 11-bit frame sync, data and check bits, and the bit that says
/// that the train itself sent it.
pub fn air_bits(frame: &EotFrame, preamble_bits: usize) -> Vec<u8> {
    let preamble_bits = preamble_bits.max(6);
    let mut out: Vec<u8> = (0..preamble_bits)
        .map(|i| (preamble_bits - i).is_multiple_of(2) as u8)
        .collect();
    out.extend((0..11).rev().map(|i| ((FRAME_SYNC >> i) & 1) as u8));
    let data = frame.to_data();
    let cw = bch::codeword(data, bch::check_bits(data));
    out.extend_from_slice(&codeword_to_payload(cw));
    out.push(DIRECT_BIT);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> EotFrame {
        EotFrame::from_data(
            EotFrame {
                unit_addr: 10690,
                pressure_psig: 66,
                battery_cond: BatteryCondition::Ok,
                battery_charge_raw: 81,
                battery_used_pct: None,
                battery_charge_pct: None,
                message_type: 0,
                arm_status: ArmStatus::Normal,
                motion: true,
                marker_light: false,
                marker_battery: true,
                turbine: false,
                valve_circuit: true,
                confirmation: false,
                chaining: 0,
                spare: false,
            }
            .to_data(),
        )
    }

    #[test]
    fn data_roundtrip() {
        let f = sample();
        assert_eq!(EotFrame::from_data(f.to_data()), f);
        assert_eq!(
            (f.battery_used_pct, f.battery_charge_pct),
            (Some(81), Some(19))
        );
    }

    #[test]
    fn battery_field() {
        let f = |v: u64| EotFrame::from_data(v << 32);
        let pct = |v| (f(v).battery_used_pct, f(v).battery_charge_pct);
        assert_eq!(pct(0), (Some(0), Some(100)));
        assert_eq!(pct(100), (Some(100), Some(0)));
        // 101-127: no valid data
        assert_eq!(pct(101), (None, None));
        assert_eq!((pct(127), f(127).battery_charge_raw), ((None, None), 127));
        // the neighbouring bits are the spare and the valve circuit
        assert!(!f(127).spare && !f(127).valve_circuit);
        let s = EotFrame::from_data(1 << 31);
        assert!(s.spare && s.battery_charge_raw == 0);
    }

    #[test]
    fn payload_roundtrip_is_valid_codeword() {
        let f = sample();
        let mut bits = air_bits(&f, 24);
        assert_eq!(bits.pop(), Some(DIRECT_BIT));
        let sync = bits[bits.len() - 63 - 17..bits.len() - 63]
            .iter()
            .fold(0u32, |a, &b| (a << 1) | b as u32);
        assert_eq!(sync, SYNC_WORD);
        let payload: [u8; 63] = bits[bits.len() - 63..].try_into().unwrap();
        let cw = payload_to_codeword(&payload);
        assert_eq!(bch::syndrome(cw), 0);
        assert_eq!(EotFrame::from_data(bch::data_of(cw)), f);
        assert_eq!(codeword_to_payload(cw), payload);
    }

    #[test]
    fn arm_status() {
        let mut f = sample();
        f.message_type = 7;
        assert_eq!(
            EotFrame::from_data(f.to_data()).arm_status,
            ArmStatus::Arming
        );
        f.confirmation = true;
        assert_eq!(
            EotFrame::from_data(f.to_data()).arm_status,
            ArmStatus::Armed
        );
    }
}
