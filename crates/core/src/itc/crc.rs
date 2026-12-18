//! Checks used by ITC: CRC-16/ARC over the packet body, CRC-3 over the header word.

/// CRC-16/ARC: polynomial 0x8005 reflected (0xA001), init 0, no final XOR.
/// The CRC sits at the end of the body, low byte first, so a good body gives 0.
pub fn crc16_arc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |crc, &b| {
        (0..8).fold(crc ^ b as u16, |c, _| {
            if c & 1 != 0 {
                (c >> 1) ^ 0xa001
            } else {
                c >> 1
            }
        })
    })
}

/// Remainder of the 24-bit header word divided by x^3 + x + 1 (0b1011). 0 means valid.
pub fn crc3_rem(word: u32) -> u32 {
    let mut v = word & 0xff_ffff;
    for i in (3..24).rev() {
        if v >> i & 1 != 0 {
            v ^= 0b1011 << (i - 3);
        }
    }
    v & 7
}

/// Append the 3 check bits to a 21-bit value (length, mode, type): the result has remainder 0.
pub fn crc3_append(top21: u32) -> u32 {
    let v = (top21 & 0x1f_ffff) << 3;
    v | crc3_rem(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_check_value() {
        assert_eq!(crc16_arc(b"123456789"), 0xbb3d);
        let mut m = b"123456789".to_vec();
        m.extend(0xbb3du16.to_le_bytes());
        assert_eq!(crc16_arc(&m), 0);
    }

    #[test]
    fn crc3_roundtrip() {
        for v in [0u32, 1, 0x1234, 0x1f_ffff, 0xabcde] {
            let w = crc3_append(v);
            assert_eq!(crc3_rem(w), 0);
            assert_eq!(w >> 3, v);
            assert_ne!(crc3_rem(w ^ 8), 0);
        }
    }
}
