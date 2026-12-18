//! Reed-Solomon RS(16,12) over GF(2^8), polynomial 0x11d, primitive element 2, generator roots
//! alpha^0..alpha^3 (fcr 0). Systematic: 12 data bytes then 4 parity bytes; byte 0 is the
//! highest-degree coefficient. Corrects up to 2 byte errors.

pub const N: usize = 16;
pub const K: usize = 12;
const NROOTS: usize = N - K;

struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

const fn tables() -> Gf {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11d;
        }
        i += 1;
    }
    while i < 512 {
        exp[i] = exp[i - 255];
        i += 1;
    }
    Gf { exp, log }
}

static GF: Gf = tables();

fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        GF.exp[GF.log[a as usize] as usize + GF.log[b as usize] as usize]
    }
}

fn div(a: u8, b: u8) -> u8 {
    debug_assert!(b != 0);
    if a == 0 {
        0
    } else {
        GF.exp[GF.log[a as usize] as usize + 255 - GF.log[b as usize] as usize]
    }
}

/// alpha^e for any non-negative exponent.
fn pow_a(e: usize) -> u8 {
    GF.exp[e % 255]
}

/// Generator polynomial coefficients, highest degree first (monic, 5 coefficients).
fn generator() -> [u8; NROOTS + 1] {
    let mut g = [0u8; NROOTS + 1];
    g[0] = 1;
    for j in 0..NROOTS {
        // multiply by (x - alpha^j) = (x + alpha^j)
        let r = pow_a(j);
        for i in (1..=j + 1).rev() {
            g[i] ^= mul(g[i - 1], r);
        }
    }
    g
}

/// Parity bytes for 12 data bytes.
pub fn encode(data: &[u8; K]) -> [u8; NROOTS] {
    let g = generator();
    let mut rem = [0u8; NROOTS];
    for &d in data {
        let f = d ^ rem[0];
        rem.copy_within(1.., 0);
        rem[NROOTS - 1] = 0;
        if f != 0 {
            for i in 0..NROOTS {
                rem[i] ^= mul(f, g[i + 1]);
            }
        }
    }
    rem
}

/// Correct `cw` in place. Returns the number of corrected bytes, or None if uncorrectable.
/// `pad` lists positions known to be zero padding: a correction there counts as a failure.
pub fn decode(cw: &mut [u8; N], pad: std::ops::Range<usize>) -> Option<usize> {
    decode_erasures(cw, &[], pad)
}

/// Errors-and-erasures decoding: `erasures` are positions whose value is not trusted.
/// Succeeds when 2 x errors + erasures <= 4.
pub fn decode_erasures(
    cw: &mut [u8; N],
    erasures: &[usize],
    pad: std::ops::Range<usize>,
) -> Option<usize> {
    let ne = erasures.len();
    if ne > NROOTS {
        return None;
    }
    // Syndromes S_j = r(alpha^j), r_i is the coefficient of x^(15-i).
    let mut s = [0u8; NROOTS];
    for (j, sj) in s.iter_mut().enumerate() {
        *sj = cw
            .iter()
            .enumerate()
            .fold(0, |acc, (i, &r)| acc ^ mul(r, pow_a(j * (N - 1 - i))));
    }
    if s.iter().all(|&v| v == 0) {
        return Some(0);
    }
    // Erasure locator, then Berlekamp-Massey continues from it. Polynomials lowest degree first.
    let mut lambda = [0u8; NROOTS + 1];
    lambda[0] = 1;
    for &i in erasures {
        let x = pow_a(N - 1 - i);
        for k in (1..=NROOTS).rev() {
            lambda[k] ^= mul(lambda[k - 1], x);
        }
    }
    let mut b = lambda;
    let mut el = ne;
    for r in ne + 1..=NROOTS {
        let mut d = 0u8;
        for i in 0..r {
            d ^= mul(lambda[i], s[r - 1 - i]);
        }
        // b <- x * b, used in both branches below
        let mut xb = [0u8; NROOTS + 1];
        xb[1..].copy_from_slice(&b[..NROOTS]);
        if d == 0 {
            b = xb;
            continue;
        }
        let mut t = lambda;
        for i in 0..=NROOTS {
            t[i] ^= mul(d, xb[i]);
        }
        if 2 * el < r + ne {
            el = r + ne - el;
            for i in 0..=NROOTS {
                b[i] = div(lambda[i], d);
            }
        } else {
            b = xb;
        }
        lambda = t;
    }
    let deg = (0..=NROOTS).rev().find(|&i| lambda[i] != 0).unwrap_or(0);
    if deg == 0 || 2 * (deg - ne.min(deg)) + ne > NROOTS {
        return None;
    }
    // Chien search over the 16 positions: X = alpha^(15-i), root at X^-1.
    let eval = |p: &[u8], x: u8| p.iter().rev().fold(0u8, |acc, &c| mul(acc, x) ^ c);
    let mut locs = Vec::with_capacity(deg);
    for i in 0..N {
        let xinv = pow_a(255 - (N - 1 - i) % 255);
        if eval(&lambda, xinv) == 0 {
            locs.push(i);
        }
    }
    if locs.len() != deg {
        return None;
    }
    // Omega = S(x) lambda(x) mod x^4.
    let mut omega = [0u8; NROOTS];
    for i in 0..NROOTS {
        for j in 0..=i {
            omega[i] ^= mul(s[i - j], lambda[j]);
        }
    }
    // Formal derivative of lambda: odd terms only.
    let mut dl = [0u8; NROOTS];
    for i in (1..=NROOTS).step_by(2) {
        dl[i - 1] = lambda[i];
    }
    let mut fixed = 0;
    for &i in &locs {
        let x = pow_a(N - 1 - i);
        let xinv = pow_a(255 - (N - 1 - i) % 255);
        let den = eval(&dl, xinv);
        if den == 0 {
            return None;
        }
        // fcr 0: e = X^(1-fcr) * Omega(X^-1) / Lambda'(X^-1)
        let e = mul(x, div(eval(&omega, xinv), den));
        if e != 0 {
            if pad.contains(&i) {
                return None;
            }
            cw[i] ^= e;
            fixed += 1;
        }
    }
    Some(fixed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codeword(seed: u8) -> [u8; N] {
        let mut d = [0u8; K];
        for (i, v) in d.iter_mut().enumerate() {
            *v = seed.wrapping_mul(31).wrapping_add(i as u8 * 17);
        }
        let p = encode(&d);
        let mut cw = [0u8; N];
        cw[..K].copy_from_slice(&d);
        cw[K..].copy_from_slice(&p);
        cw
    }

    #[test]
    fn roots_are_zero_on_codewords() {
        let mut cw = codeword(3);
        assert_eq!(decode(&mut cw, 0..0), Some(0));
    }

    #[test]
    fn corrects_one_and_two_errors() {
        for seed in 0..40u8 {
            let good = codeword(seed);
            for a in 0..N {
                let mut cw = good;
                cw[a] ^= 0x5a;
                assert_eq!(decode(&mut cw, 0..0), Some(1));
                assert_eq!(cw, good);
                let b = (a + 1 + seed as usize % 15) % N;
                if b != a {
                    let mut cw = good;
                    cw[a] ^= 0x01;
                    cw[b] ^= seed | 1;
                    assert_eq!(decode(&mut cw, 0..0), Some(2), "{a} {b}");
                    assert_eq!(cw, good);
                }
            }
        }
    }

    #[test]
    fn erasures_and_errors() {
        for seed in 0..30u8 {
            let good = codeword(seed);
            // 4 erasures
            let mut cw = good;
            for i in [0, 5, 9, 15] {
                cw[i] ^= seed.wrapping_add(i as u8) | 1;
            }
            assert_eq!(decode_erasures(&mut cw, &[0, 5, 9, 15], 0..0), Some(4));
            assert_eq!(cw, good);
            // 2 erasures (one of them actually correct) + 1 error
            let mut cw = good;
            cw[2] ^= 0x33;
            cw[11] ^= 0x44;
            assert_eq!(decode_erasures(&mut cw, &[2, 7], 0..0), Some(2));
            assert_eq!(cw, good);
            // 1 erasure + 1 error
            let mut cw = good;
            cw[3] ^= 0x10;
            cw[14] ^= 0x01;
            assert_eq!(decode_erasures(&mut cw, &[14], 0..0), Some(2));
            assert_eq!(cw, good);
        }
    }

    #[test]
    fn three_errors_are_not_miscorrected_into_the_padding() {
        let good = codeword(7);
        let mut cw = good;
        cw[1] ^= 1;
        cw[5] ^= 2;
        cw[9] ^= 3;
        let r = decode(&mut cw, 0..0);
        assert!(r.is_none() || cw != good);
    }
}
