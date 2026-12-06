//! Binary BCH codes of length 63 used by EOT (63,45) and HOT (63,30) frames.
//!
//! A codeword is held in a `u64` as `data << check_bits | check`, i.e. bit `p` is
//! the coefficient of `x^p`. EOT XORs its transmitted check bits with a fixed key
//! ([`EOT_CHECK_KEY`]); callers undo that before calling [`Bch::correct`].

use std::collections::HashMap;
use std::sync::OnceLock;

pub const CODE_BITS: u32 = 63;

/// A systematic BCH code of length 63 with syndrome-table error correction.
pub struct Bch {
    /// Generator polynomial, bit `i` = coefficient of `x^i`.
    pub generator: u64,
    pub check_bits: u32,
    pub data_bits: u32,
    /// Largest error weight the table holds (and so the most `correct` can fix).
    table_errors: u8,
    table: OnceLock<HashMap<u64, u64>>,
}

impl Bch {
    pub const fn new(generator: u64, check_bits: u32, table_errors: u8) -> Self {
        Bch {
            generator,
            check_bits,
            data_bits: CODE_BITS - check_bits,
            table_errors,
            table: OnceLock::new(),
        }
    }

    fn data_mask(&self) -> u64 {
        (1 << self.data_bits) - 1
    }

    fn check_mask(&self) -> u64 {
        (1 << self.check_bits) - 1
    }

    /// Remainder of `v` (a polynomial up to degree 63) modulo the generator.
    pub fn poly_mod(&self, mut v: u64) -> u64 {
        for i in (self.check_bits..64).rev() {
            if (v >> i) & 1 == 1 {
                v ^= self.generator << (i - self.check_bits);
            }
        }
        v & self.check_mask()
    }

    /// Check bits for the data bits.
    pub fn check(&self, data: u64) -> u64 {
        self.poly_mod((data & self.data_mask()) << self.check_bits)
    }

    pub fn codeword(&self, data: u64, check: u64) -> u64 {
        ((data & self.data_mask()) << self.check_bits) | (check & self.check_mask())
    }

    pub fn data_of(&self, cw: u64) -> u64 {
        (cw >> self.check_bits) & self.data_mask()
    }

    pub fn check_of(&self, cw: u64) -> u64 {
        cw & self.check_mask()
    }

    pub fn syndrome(&self, cw: u64) -> u64 {
        self.poly_mod(cw)
    }

    /// Syndrome -> error pattern for every pattern up to `table_errors` bits.
    fn table(&self) -> &HashMap<u64, u64> {
        self.table.get_or_init(|| {
            let single: Vec<u64> = (0..CODE_BITS).map(|p| self.poly_mod(1u64 << p)).collect();
            let mut t = HashMap::new();
            let n = CODE_BITS as usize;
            for i in 0..n {
                t.insert(single[i], 1u64 << i);
                if self.table_errors < 2 {
                    continue;
                }
                for j in (i + 1)..n {
                    t.insert(single[i] ^ single[j], (1u64 << i) | (1u64 << j));
                    if self.table_errors < 3 {
                        continue;
                    }
                    for k in (j + 1)..n {
                        t.insert(
                            single[i] ^ single[j] ^ single[k],
                            (1u64 << i) | (1u64 << j) | (1u64 << k),
                        );
                    }
                }
            }
            t
        })
    }

    /// Correct up to `max_errors` bit errors (capped by the table). Returns the
    /// corrected codeword and the number of bits flipped, or `None`.
    pub fn correct(&self, cw: u64, max_errors: u8) -> Option<(u64, u8)> {
        let s = self.syndrome(cw);
        if s == 0 {
            return Some((cw, 0));
        }
        if max_errors == 0 {
            return None;
        }
        let pattern = *self.table().get(&s)?;
        let weight = pattern.count_ones() as u8;
        (weight <= max_errors.min(self.table_errors)).then_some((cw ^ pattern, weight))
    }
}

/// EOT: BCH(63,45), d = 7. Corrections are capped at 2: on noise, more admits false frames.
pub static EOT: Bch = Bch::new(GENERATOR as u64, 18, 2);
/// HOT: BCH(63,30), d >= 13. 33 check bits leave room to correct 3 errors safely.
pub static HOT: Bch = Bch::new(HOT_GENERATOR, 33, 3);

/// EOT generator polynomial, degree 18.
pub const GENERATOR: u32 = 0b111_1001_1010_0000_1111;
/// Key XORed onto the 18 EOT check bits before transmission.
pub const CHECK_KEY: u32 = 0b10_1011_0111_0111_0000;
pub const EOT_CHECK_KEY: u64 = CHECK_KEY as u64;
/// HOT generator polynomial, degree 33.
pub const HOT_GENERATOR: u64 = 0b11_1001_1011_0101_1100_0010_1100_1111_1011;
pub const DATA_BITS: u32 = 45;
pub const CHECK_BITS: u32 = 18;

// EOT helpers kept for the EOT frame code.
pub fn check_bits(data: u64) -> u32 {
    EOT.check(data) as u32
}
pub fn codeword(data: u64, check: u32) -> u64 {
    EOT.codeword(data, check as u64)
}
pub fn data_of(cw: u64) -> u64 {
    EOT.data_of(cw)
}
pub fn syndrome(cw: u64) -> u32 {
    EOT.syndrome(cw) as u32
}
pub fn correct(cw: u64, max_errors: u8) -> Option<(u64, u8)> {
    EOT.correct(cw, max_errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A length-63 cyclic code's generator divides x^63 - 1, i.e. x^63 mod g == 1.
    fn divides_x63_minus_1(code: &Bch) -> bool {
        let mut r: u64 = 1;
        for _ in 0..63 {
            r <<= 1;
            if (r >> code.check_bits) & 1 == 1 {
                r ^= code.generator;
            }
        }
        r == 1
    }

    #[test]
    fn generators_are_cyclic_length_63() {
        assert_eq!(64 - EOT.generator.leading_zeros(), 19);
        assert_eq!(64 - HOT.generator.leading_zeros(), 34);
        assert!(divides_x63_minus_1(&EOT), "EOT generator");
        assert!(divides_x63_minus_1(&HOT), "HOT generator");
    }

    #[test]
    fn valid_codewords_have_zero_syndrome() {
        for code in [&EOT, &HOT] {
            for data in [0u64, 1, 0x123_4567_89ab, u64::MAX] {
                let d = data & code.data_mask();
                assert_eq!(code.syndrome(code.codeword(d, code.check(d))), 0);
            }
        }
    }

    #[test]
    fn eot_table_has_no_collisions() {
        assert_eq!(EOT.table().len(), 63 + 63 * 62 / 2);
        assert!(!EOT.table().contains_key(&0));
    }

    #[test]
    fn hot_table_has_no_collisions() {
        assert_eq!(HOT.table().len(), 63 + 1953 + 39711);
    }

    #[test]
    fn eot_corrects_one_and_two_errors() {
        let data = 0xbad_cafe_0123 & EOT.data_mask();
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

    #[test]
    fn hot_corrects_three_errors() {
        let data = 0x2bad_f00d & HOT.data_mask();
        let cw = HOT.codeword(data, HOT.check(data));
        for (i, j, k) in [(0, 1, 2), (5, 40, 62), (30, 31, 33)] {
            let bad = cw ^ (1 << i) ^ (1 << j) ^ (1 << k);
            assert_eq!(HOT.correct(bad, 2), None);
            assert_eq!(HOT.correct(bad, 3), Some((cw, 3)));
        }
    }
}
