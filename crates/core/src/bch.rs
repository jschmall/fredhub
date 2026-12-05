//! BCH(63,45) code used by EOT/HOT frames.
//!
//! A codeword is held in a `u64` as `data << 18 | check`, i.e. bit `p` is the
//! coefficient of `x^p`. The transmitted check bits are XORed with a fixed key
//! ([`CHECK_KEY`]); callers undo that before calling [`syndrome`] / [`correct`].

use std::collections::HashMap;
use std::sync::OnceLock;

/// Generator polynomial, degree 18 (x^18 + x^17 + x^16 + x^15 + x^12 + x^11 + x^9 + x^3 + x^2 + x + 1).
pub const GENERATOR: u32 = 0b111_1001_1010_0000_1111;
/// Key XORed onto the 18 check bits before transmission.
pub const CHECK_KEY: u32 = 0b10_1011_0111_0111_0000;
pub const DATA_BITS: u32 = 45;
pub const CHECK_BITS: u32 = 18;
pub const CODE_BITS: u32 = DATA_BITS + CHECK_BITS;

const DATA_MASK: u64 = (1 << DATA_BITS) - 1;
const CHECK_MASK: u64 = (1 << CHECK_BITS) - 1;

/// Remainder of `v` (any polynomial up to degree 63) modulo [`GENERATOR`].
pub fn poly_mod(mut v: u64) -> u32 {
    for i in (CHECK_BITS..64).rev() {
        if (v >> i) & 1 == 1 {
            v ^= (GENERATOR as u64) << (i - CHECK_BITS);
        }
    }
    (v & CHECK_MASK) as u32
}

/// Check bits (before the key XOR) for 45 data bits.
pub fn check_bits(data: u64) -> u32 {
    poly_mod((data & DATA_MASK) << CHECK_BITS)
}

/// Build a codeword from data and (un-keyed) check bits.
pub fn codeword(data: u64, check: u32) -> u64 {
    ((data & DATA_MASK) << CHECK_BITS) | (check as u64 & CHECK_MASK)
}

pub fn data_of(cw: u64) -> u64 {
    (cw >> CHECK_BITS) & DATA_MASK
}

pub fn syndrome(cw: u64) -> u32 {
    poly_mod(cw)
}

/// Syndrome -> error pattern, for every pattern of weight 1 and 2.
fn table() -> &'static HashMap<u32, u64> {
    static TABLE: OnceLock<HashMap<u32, u64>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let n = CODE_BITS;
        let single: Vec<u32> = (0..n).map(|p| poly_mod(1u64 << p)).collect();
        let mut t = HashMap::with_capacity(2100);
        for i in 0..n {
            t.insert(single[i as usize], 1u64 << i);
            for j in (i + 1)..n {
                t.insert(
                    single[i as usize] ^ single[j as usize],
                    (1u64 << i) | (1u64 << j),
                );
            }
        }
        t
    })
}

/// Correct up to `max_errors` (0..=2) bit errors. Returns the corrected
/// codeword and the number of bits flipped, or `None` if uncorrectable.
///
/// The code has minimum distance 7, so it could correct 3 errors, but on
/// noise that accepts too many false frames; 2 is the hard cap here.
pub fn correct(cw: u64, max_errors: u8) -> Option<(u64, u8)> {
    let s = syndrome(cw);
    if s == 0 {
        return Some((cw, 0));
    }
    if max_errors == 0 {
        return None;
    }
    let pattern = *table().get(&s)?;
    let weight = pattern.count_ones() as u8;
    (weight <= max_errors).then_some((cw ^ pattern, weight))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_has_degree_18() {
        assert_eq!(32 - GENERATOR.leading_zeros(), 19);
    }

    #[test]
    fn valid_codeword_has_zero_syndrome() {
        for data in [0u64, 1, 0x123_4567_89ab, DATA_MASK] {
            assert_eq!(syndrome(codeword(data, check_bits(data))), 0);
        }
    }

    #[test]
    fn table_has_no_collisions() {
        // 63 single + 1953 double patterns must all have distinct, non-zero syndromes.
        assert_eq!(table().len(), 63 + 63 * 62 / 2);
        assert!(!table().contains_key(&0));
    }

    #[test]
    fn corrects_one_and_two_errors() {
        let data = 0xbad_cafe_0123 & DATA_MASK;
        let cw = codeword(data, check_bits(data));
        for i in 0..CODE_BITS {
            assert_eq!(correct(cw ^ (1 << i), 1), Some((cw, 1)));
            for j in (i + 1)..CODE_BITS {
                let bad = cw ^ (1 << i) ^ (1 << j);
                assert_eq!(correct(bad, 1), None);
                assert_eq!(correct(bad, 2), Some((cw, 2)));
            }
        }
    }
}
