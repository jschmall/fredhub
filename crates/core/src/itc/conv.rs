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
///
/// Each of the 64 start states has its own trellis, which must end where it started. They all take
/// the same step at the same time, so that the compiler can use SIMD. Of two equal paths into a
/// state, the one from the lower state wins; of two equal results, the one of the lower start.
pub fn viterbi_tailbiting(soft: &[f32]) -> (u32, u32) {
    let n = soft.len() / 2;
    assert!((6..=32).contains(&n));
    // [state][start]
    let (mut m0, mut m1) = ([[f32::NEG_INFINITY; 64]; 64], [[0f32; 64]; 64]);
    let (mut p0, mut p1) = ([[0u32; 64]; 64], [[0u32; 64]; 64]);
    let (mut metric, mut next) = (&mut m0, &mut m1);
    let (mut paths, mut npaths) = (&mut p0, &mut p1);
    for (start, m) in metric.iter_mut().enumerate() {
        m[start] = 0.0;
    }
    for s in soft.chunks_exact(2) {
        for ns in 0..64 {
            // the bit that was shifted out makes the two states before `ns`
            let (lo, hi) = (ns >> 1, ns >> 1 | 32);
            let bit = ns as u32 & 1;
            let gain = |st: usize| {
                let (a, b) = outputs((st as u32) << 1 | bit);
                (if a == 0 { s[0] } else { -s[0] }) + if b == 0 { s[1] } else { -s[1] }
            };
            let (gl, gh) = (gain(lo), gain(hi));
            let (ml, mh) = (&metric[lo], &metric[hi]);
            let (pl, ph) = (&paths[lo], &paths[hi]);
            let (m, p) = (&mut next[ns], &mut npaths[ns]);
            for i in 0..64 {
                let (l, h) = (ml[i] + gl, mh[i] + gh);
                m[i] = if h > l { h } else { l };
                // a mask, because the compiler does not make SIMD of two choices
                let take = ((h > l) as u32).wrapping_neg();
                p[i] = (pl[i] ^ ((pl[i] ^ ph[i]) & take)) << 1 | bit;
            }
        }
        std::mem::swap(&mut metric, &mut next);
        std::mem::swap(&mut paths, &mut npaths);
    }
    let mut best = (f32::NEG_INFINITY, 0u32);
    for start in 0..64 {
        if metric[start][start] > best.0 {
            best = (metric[start][start], paths[start][start]);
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

    /// The decoder before the start states ran side by side.
    fn plain(soft: &[f32]) -> u32 {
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
        best.1
    }

    #[test]
    fn same_result_as_the_plain_decoder() {
        let mut x: u32 = 2_463_534_242;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for round in 0..1_500 {
            let n = if round % 4 == 0 { 6 + rnd() % 27 } else { 24 } as usize;
            let word = rnd() & (u32::MAX >> (32 - n));
            let input: Vec<f32> = soft(&encode_tailbiting(word, n))
                .iter()
                .map(|s| {
                    let noise = rnd() as f32 / u32::MAX as f32 * 2.0 - 1.0;
                    match round % 6 {
                        // a header in noise, and noise alone
                        0 => s + 1.5 * noise,
                        1 => noise,
                        // few different values, so that many paths are equal
                        2 => (rnd() % 3) as f32 - 1.0,
                        3 => (rnd() % 2) as f32 * 2.0 - 1.0,
                        4 => s * (rnd() % 2) as f32,
                        _ => s * if rnd() % 5 == 0 { -0.5 } else { 0.5 },
                    }
                })
                .collect();
            assert_eq!(viterbi_tailbiting(&input).0, plain(&input), "{input:?}");
        }
        for all in [0.0, 1.0, -1.0, f32::NAN] {
            assert_eq!(viterbi_tailbiting(&[all; 48]).0, plain(&[all; 48]), "{all}");
        }
    }
}
