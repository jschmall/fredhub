//! Packet framing after the 64-bit sync: the 24-bit header and the RS-protected body.
//!
//! Header word V (24 bits, first decoded bit = bit 23): length 9 | mode 4 | type 8 | CRC-3.
//! Body: L = header length bytes (payload + CRC-16/ARC, low byte first), cut into
//! B = ceil(L/12) RS(16,12) codewords. Only a partial last codeword is shortened. They are
//! sent byte-interleaved in groups of at most 6 codewords: each group is written row by row
//! into rows of 16 and read column by column, one group after the other.
//! On air: E = L + 4B bytes, bits MSB first, no scrambling.

use super::crc::{crc16_arc, crc3_append, crc3_rem};
use super::rs;

pub const SYNC: u64 = 0xf337_eeb6_3766_0672;
pub const SYNC_BITS: usize = 64;
pub const HEADER_CODED_BITS: usize = 48;
pub const MAX_LEN: usize = 192;
/// Codewords interleaved together. A longer body starts a new group after each 6.
const GROUP: usize = 6;
/// The only mode value seen in valid packets (it does not tell the data rate).
pub const MODE: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub len: u16,
    pub mode: u8,
    pub ty: u8,
}

/// The 24-bit header word for a header (with its CRC-3).
pub fn header_word(h: Header) -> u32 {
    crc3_append((h.len as u32) << 12 | (h.mode as u32 & 0xf) << 8 | h.ty as u32)
}

/// Parse and check a decoded header word: CRC-3, length <= 192, mode 1, type != 0 and a type
/// high nibble of 0, 3, 5 or 7.
pub fn parse_header(v: u32) -> Option<Header> {
    if crc3_rem(v) != 0 {
        return None;
    }
    let h = Header {
        len: (v >> 15 & 0x1ff) as u16,
        mode: (v >> 11 & 0xf) as u8,
        ty: (v >> 3 & 0xff) as u8,
    };
    let ok = h.len as usize <= MAX_LEN
        && h.len >= 2
        && h.mode == MODE
        && h.ty != 0
        && matches!(h.ty >> 4, 0 | 3 | 5 | 7);
    ok.then_some(h)
}

pub fn blocks(len: usize) -> usize {
    len.div_ceil(12)
}

/// Body bytes on air for a header length.
pub fn air_bytes(len: usize) -> usize {
    len + 4 * blocks(len)
}

/// Linear (codeword-stream) position of each air byte, in air order.
fn air_order(len: usize) -> impl Iterator<Item = usize> {
    let e = air_bytes(len);
    let rows = blocks(len);
    (0..rows).step_by(GROUP).flat_map(move |first| {
        let group = first..(first + GROUP).min(rows);
        (0..16).flat_map(move |c| {
            group
                .clone()
                .map(move |r| c + 16 * r)
                .filter(move |&p| p < e)
        })
    })
}

/// Encode L body bytes (payload + CRC) to E air bytes.
pub fn encode_body(data: &[u8]) -> Vec<u8> {
    let len = data.len();
    let mut lin = Vec::with_capacity(air_bytes(len));
    for chunk in (0..blocks(len)).map(|b| &data[(12 * b).min(len)..(12 * b + 12).min(len)]) {
        let mut d = [0u8; rs::K];
        d[..chunk.len()].copy_from_slice(chunk);
        lin.extend_from_slice(chunk);
        lin.extend_from_slice(&rs::encode(&d));
    }
    air_order(len).map(|p| lin[p]).collect()
}

/// Result of decoding a body.
#[derive(Debug, Clone)]
pub struct Body {
    /// L bytes after RS (payload + CRC); kept even when the CRC fails.
    pub data: Vec<u8>,
    /// Corrected bytes per RS block, -1 = uncorrectable.
    pub rs: Vec<i8>,
    pub crc_ok: bool,
}

/// De-interleave, RS-correct and CRC-check E air bytes for header length `len`.
pub fn decode_body(air: &[u8], len: usize) -> Body {
    decode_body_soft(air, None, len)
}

/// As [`decode_body`], with a reliability per air byte (higher = more reliable). A block that
/// fails errors-only decoding is retried with its 2 least reliable bytes as erasures (which
/// still corrects 1 more error); the CRC-16 is the final check.
pub fn decode_body_soft(air: &[u8], reliability: Option<&[f32]>, len: usize) -> Body {
    let e = air_bytes(len);
    assert_eq!(air.len(), e);
    let mut lin = vec![0u8; e];
    let mut rel = vec![0f32; e];
    for (i, (&b, p)) in air.iter().zip(air_order(len)).enumerate() {
        lin[p] = b;
        rel[p] = reliability.map_or(0.0, |r| r[i]);
    }
    let nb = blocks(len);
    let mut data = Vec::with_capacity(12 * nb);
    let mut fixes = Vec::with_capacity(nb);
    let mut all_ok = true;
    for b in 0..nb {
        let start = 16 * b;
        let nd = if b + 1 < nb { 12 } else { len - 12 * (nb - 1) };
        let mut cw = [0u8; rs::N];
        cw[..nd].copy_from_slice(&lin[start..start + nd]);
        cw[rs::K..].copy_from_slice(&lin[start + nd..start + nd + 4]);
        let mut res = rs::decode(&mut cw, nd..rs::K);
        if res.is_none() && reliability.is_some() {
            // codeword index -> linear position (padding is not sent)
            let lin_pos = |i: usize| {
                if i < nd {
                    Some(start + i)
                } else if i >= rs::K {
                    Some(start + nd + i - rs::K)
                } else {
                    None
                }
            };
            let mut idx: Vec<usize> = (0..rs::N).filter(|&i| lin_pos(i).is_some()).collect();
            idx.sort_by(|&a, &b| rel[lin_pos(a).unwrap()].total_cmp(&rel[lin_pos(b).unwrap()]));
            // 2 erasures keep one byte of redundancy beyond the CRC; 4 would accept any block.
            let mut try_cw = cw;
            if let Some(n) = rs::decode_erasures(&mut try_cw, &idx[..2], nd..rs::K) {
                cw = try_cw;
                res = Some(n);
            }
        }
        match res {
            Some(n) => fixes.push(n as i8),
            None => {
                fixes.push(-1);
                all_ok = false;
            }
        }
        data.extend_from_slice(&cw[..nd]);
    }
    let crc_ok = all_ok && crc16_arc(&data) == 0;
    Body {
        data,
        rs: fixes,
        crc_ok,
    }
}

/// Bytes of the link payload as the reference decoder defines it: L-2 (CRC removed) for types
/// up to 0x05 and 0x70; L-6 for every other type, whose 4 bytes before the CRC are kept apart
/// (for the wayside types they are the HMAC, per the docs; otherwise of unknown meaning).
/// Type 0x07 (base timing) of length 10 has no tail: its payload is L-2 = 8 bytes.
pub fn payload_len(ty: u8, len: usize) -> usize {
    if ty <= 0x05 || ty == 0x70 || (ty == super::link::BASE_TIMING && len == 10) {
        len.saturating_sub(2)
    } else {
        len.saturating_sub(6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip_and_checks() {
        let h = Header {
            len: 27,
            mode: 1,
            ty: 2,
        };
        assert_eq!(parse_header(header_word(h)), Some(h));
        assert_eq!(parse_header(header_word(h) ^ 1 << 10), None);
        let bad_mode = Header { mode: 2, ..h };
        assert_eq!(parse_header(header_word(bad_mode)), None);
        let bad_type = Header { ty: 0x21, ..h };
        assert_eq!(parse_header(header_word(bad_type)), None);
    }

    #[test]
    fn body_roundtrip_all_lengths() {
        for len in 2..=MAX_LEN {
            let mut d: Vec<u8> = (0..len - 2).map(|i| (i * 7 + len) as u8).collect();
            let c = crc16_arc(&d);
            d.extend(c.to_le_bytes());
            let mut air = encode_body(&d);
            assert_eq!(air.len(), air_bytes(len));
            // two errors in each block's worth of air bytes still decode
            air[0] ^= 0xff;
            if air.len() > 40 {
                air[39] ^= 0x10;
            }
            let b = decode_body(&air, len);
            assert!(b.crc_ok, "len {len}");
            assert_eq!(b.data, d);
        }
    }

    /// The codeword stream in air order, written out by hand: columns of 16-byte rows, at most
    /// 6 rows in a group, the next group after the last byte of the one before it.
    const ONE_GROUP: [usize; 96] = [
        0, 16, 32, 48, 64, 80, 1, 17, 33, 49, 65, 81, 2, 18, 34, 50, 66, 82, 3, 19, 35, 51, 67, 83,
        4, 20, 36, 52, 68, 84, 5, 21, 37, 53, 69, 85, 6, 22, 38, 54, 70, 86, 7, 23, 39, 55, 71, 87,
        8, 24, 40, 56, 72, 88, 9, 25, 41, 57, 73, 89, 10, 26, 42, 58, 74, 90, 11, 27, 43, 59, 75,
        91, 12, 28, 44, 60, 76, 92, 13, 29, 45, 61, 77, 93, 14, 30, 46, 62, 78, 94, 15, 31, 47, 63,
        79, 95,
    ];

    /// Encode and decode a made-up body of `len` bytes against a byte order given from outside.
    fn check_air_order(len: usize, order: &[usize]) {
        let mut data: Vec<u8> = (0..len - 2).map(|i| (i * 7 + len) as u8).collect();
        data.extend(crc16_arc(&data).to_le_bytes());
        // the codeword stream: 12 data bytes and 4 parity bytes each, the last one shortened
        let mut stream = Vec::new();
        for chunk in data.chunks(12) {
            let mut d = [0u8; rs::K];
            d[..chunk.len()].copy_from_slice(chunk);
            stream.extend_from_slice(chunk);
            stream.extend_from_slice(&rs::encode(&d));
        }
        assert_eq!(stream.len(), order.len(), "len {len}");
        let air: Vec<u8> = order.iter().map(|&p| stream[p]).collect();
        assert_eq!(encode_body(&data), air, "encoded, len {len}");
        let b = decode_body(&air, len);
        assert!(b.crc_ok, "decoded, len {len}: {:?}", b.rs);
        assert_eq!(b.data, data);
        assert!(b.rs.iter().all(|&n| n == 0));
    }

    #[test]
    fn six_codewords_are_one_group() {
        // L = 71: 5 full codewords and one with 11 data bytes, so position 95 does not exist
        check_air_order(71, &ONE_GROUP[..95]);
        // L = 72: 6 full codewords and no seventh
        check_air_order(72, &ONE_GROUP);
    }

    #[test]
    fn the_seventh_codeword_starts_a_new_group() {
        // L = 80: 6 full codewords, then 8 data bytes and 4 parity bytes alone in their group
        let mut order = ONE_GROUP.to_vec();
        order.extend([96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107]);
        check_air_order(80, &order);
    }

    #[test]
    fn a_short_last_group_is_interleaved_by_its_own_rows() {
        // L = 95: 6 full codewords, then a group of one full codeword and one of 11 + 4 bytes
        let mut order = ONE_GROUP.to_vec();
        order.extend([
            96, 112, 97, 113, 98, 114, 99, 115, 100, 116, 101, 117, 102, 118, 103, 119, 104, 120,
            105, 121, 106, 122, 107, 123, 108, 124, 109, 125, 110, 126, 111,
        ]);
        check_air_order(95, &order);
    }

    #[test]
    fn twelve_codewords_are_two_groups_and_the_thirteenth_starts_a_third() {
        // L = 143: 12 codewords, the last one with 11 data bytes. L = 150: 12 full ones and 6 + 4 bytes
        let mut order = ONE_GROUP.to_vec();
        order.extend(ONE_GROUP.map(|p| p + 96));
        check_air_order(143, &order[..191]);
        // L = 144: 12 full codewords and no thirteenth
        check_air_order(144, &order);
        order.extend([192, 193, 194, 195, 196, 197, 198, 199, 200, 201]);
        check_air_order(150, &order);
    }

    #[test]
    fn body_size_at_codeword_boundaries() {
        for (len, size) in [(23, 31), (24, 32), (25, 37), (59, 79), (60, 80), (61, 85)] {
            assert_eq!(air_bytes(len), size, "len {len}");
        }
    }

    #[test]
    fn decode_five_full_codewords() {
        // Independent fixture: bytes 0..58 plus CRC-16/ARC, encoded as five
        // RS(16,12) rows and read column by column. Do not use encode_body here.
        let air = [
            0, 12, 24, 36, 48, 1, 13, 25, 37, 49, 2, 14, 26, 38, 50, 3, 15, 27, 39, 51, 4, 16, 28,
            40, 52, 5, 17, 29, 41, 53, 6, 18, 30, 42, 54, 7, 19, 31, 43, 55, 8, 20, 32, 44, 56, 9,
            21, 33, 45, 57, 10, 22, 34, 46, 98, 11, 23, 35, 47, 225, 210, 55, 27, 178, 127, 220,
            191, 144, 252, 42, 190, 146, 41, 134, 158, 176, 26, 162, 200, 73,
        ];
        let body = decode_body(&air, 60);
        assert!(body.crc_ok);
        assert_eq!(body.rs, [0; 5]);
        assert_eq!(body.data, (0..58).chain([98, 225]).collect::<Vec<u8>>());
    }
}
