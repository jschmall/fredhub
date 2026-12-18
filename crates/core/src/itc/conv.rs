//! The header's K=7 rate-1/2 convolutional code, tail-biting.
//!
//! Register bit 0 is the current input, bit k the input k steps earlier. Outputs: parity of
//! (register & 0x6d) first, then parity of (register & 0x4f) (octal 133 and 171 with the current
//! input as MSB). The state is the register's low 6 bits after the shift. Tail-biting: the
//! encoder starts in the state of the last 6 input bits, so it also ends there.

const G0: u32 = 0x6d;
const G1: u32 = 0x4f;

fn outputs(reg: u32) -> (u8, u8) {
    (
        ((reg & G0).count_ones() & 1) as u8,
        ((reg & G1).count_ones() & 1) as u8,
    )
}

/// Encode `n` bits of `word` (MSB first, bit n-1 is sent first), tail-biting. Returns 2n bits.
pub fn encode_tailbiting(word: u32, n: usize) -> Vec<u8> {
    let mut state = word & 0x3f;
    let mut out = Vec::with_capacity(2 * n);
    for i in (0..n).rev() {
        let bit = word >> i & 1;
        let reg = (state << 1) | bit;
        let (a, b) = outputs(reg);
        out.push(a);
        out.push(b);
        state = reg & 0x3f;
    }
    out
}

/// Maximum-likelihood tail-biting decode of `soft.len() / 2` info bits.
/// `soft[i]` > 0 means coded bit 0, < 0 means 1 (magnitude = confidence).
/// Returns the info word (first decoded bit = MSB) and the number of hard coded-bit
/// disagreements when the result is re-encoded.
pub fn viterbi_tailbiting(soft: &[f32]) -> (u32, u32) {
    let n = soft.len() / 2;
    assert!((6..=32).contains(&n));
    let mut best = (f32::NEG_INFINITY, 0u32);
    let mut metric = [0f32; 64];
    let mut next = [0f32; 64];
    let mut paths = [0u32; 64];
    let mut npaths = [0u32; 64];
    for start in 0..64u32 {
        metric.fill(f32::NEG_INFINITY);
        metric[start as usize] = 0.0;
        paths.fill(0);
        for step in 0..n {
            next.fill(f32::NEG_INFINITY);
            let (s0, s1) = (soft[2 * step], soft[2 * step + 1]);
            for st in 0..64u32 {
                let m = metric[st as usize];
                if m == f32::NEG_INFINITY {
                    continue;
                }
                for bit in 0..2u32 {
                    let reg = (st << 1) | bit;
                    let (a, b) = outputs(reg);
                    let bm = if a == 0 { s0 } else { -s0 } + if b == 0 { s1 } else { -s1 };
                    let ns = (reg & 0x3f) as usize;
                    if m + bm > next[ns] {
                        next[ns] = m + bm;
                        npaths[ns] = (paths[st as usize] << 1) | bit;
                    }
                }
            }
            std::mem::swap(&mut metric, &mut next);
            std::mem::swap(&mut paths, &mut npaths);
        }
        let m = metric[start as usize];
        if m > best.0 {
            best = (m, paths[start as usize]);
        }
    }
    let word = best.1;
    let enc = encode_tailbiting(word, n);
    let errs = enc
        .iter()
        .zip(soft)
        .filter(|(&b, &s)| (b == 1) != (s < 0.0))
        .count() as u32;
    (word, errs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soft(bits: &[u8]) -> Vec<f32> {
        bits.iter()
            .map(|&b| if b == 0 { 1.0 } else { -1.0 })
            .collect()
    }

    #[test]
    fn tailbiting_start_equals_end() {
        let w = 0xa5c3e1;
        let enc = encode_tailbiting(w, 24);
        assert_eq!(enc.len(), 48);
        assert_eq!(viterbi_tailbiting(&soft(&enc)), (w, 0));
    }

    #[test]
    fn corrects_scattered_errors() {
        for w in [0x000001u32, 0x123456, 0xfedcba, 0x0c0ffe] {
            let mut enc = encode_tailbiting(w, 24);
            enc[3] ^= 1;
            enc[20] ^= 1;
            enc[41] ^= 1;
            let (got, errs) = viterbi_tailbiting(&soft(&enc));
            assert_eq!(got, w);
            assert_eq!(errs, 3);
        }
    }
}
