//! The carrier of a decoded frame: its frequency and how even it was.
//!
//! The mean of the discriminator audio over a frame is only roughly the carrier offset: a space bit
//! holds 1.5 cycles of its tone, so the mean moves by several Hz with the message. Here the known
//! bits give the tones, these are taken out of the phase of the signal, and what is left is the
//! carrier alone. The strongest line of its spectrum is the offset.
//!
//! Reflections from hills, buildings and cars make the carrier of a moving train jump by tens of
//! Hz. Then the power is not in one line, which [`Carrier::quality`] shows.

use crate::ffsk::{BAUD, MARK_HZ, SPACE_HZ};
use crate::iq::HZ_PER_UNIT;
use std::f64::consts::TAU;

/// Search for the strongest line this far from the mean of the frame, Hz.
const REACH_HZ: f64 = 150.0;
/// The demodulator gives the last bit up to this many bits after its end on the air.
const LATEST_BITS: f64 = 2.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carrier {
    /// Offset from the channel frequency, Hz.
    pub offset_hz: f64,
    /// Share of the carrier in one spectral line, 0 to 1: near 1 for a steady carrier, lower with
    /// reflections or noise.
    pub quality: f64,
}

/// The carrier of the frame `bits` (first sent first), of which the last bit ends at or shortly
/// before the end of `audio` (discriminator audio, 1.0 = [`HZ_PER_UNIT`]). `None` when the audio
/// is too short or silent.
pub fn measure(audio: &[f32], sample_rate: f64, bits: &[u8]) -> Option<Carrier> {
    let tones = tones(bits, sample_rate);
    let n = tones.len();
    let late = (LATEST_BITS / BAUD * sample_rate) as usize;
    if n == 0 || audio.len() < n {
        return None;
    }
    // where the frame ends: the tones fit best there
    let step = ((sample_rate / BAUD / 10.0) as usize).max(1);
    let fit = |back: usize| {
        let y = &audio[audio.len() - back - n..][..n];
        let mean = y.iter().map(|&v| v as f64).sum::<f64>() / n as f64;
        let mut c = [0.0; 4];
        for (&v, &(mark, sin, cos)) in y.iter().zip(&tones) {
            let v = v as f64 - mean;
            let k = if mark { 0 } else { 2 };
            c[k] += v * sin;
            c[k + 1] += v * cos;
        }
        c[0].hypot(c[1]) + c[2].hypot(c[3])
    };
    let (back, _) = (0..=late.min(audio.len() - n))
        .step_by(step)
        .map(|b| (b, fit(b)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let y = &audio[audio.len() - back - n..][..n];

    // least squares: two tones with their phases, and a constant
    let row = |&(mark, sin, cos): &(bool, f64, f64)| {
        if mark {
            [sin, cos, 0.0, 0.0, 1.0]
        } else {
            [0.0, 0.0, sin, cos, 1.0]
        }
    };
    let mut m = [[0.0; 6]; 5];
    for (&v, t) in y.iter().zip(&tones) {
        let r = row(t);
        for (i, line) in m.iter_mut().enumerate() {
            for j in 0..5 {
                line[j] += r[i] * r[j];
            }
            line[5] += r[i] * v as f64;
        }
    }
    let c = solve(m)?;

    // the phase without the tones, a few samples together: about 6 points for each bit
    let group = ((sample_rate / BAUD / 6.0) as usize).max(1);
    let mut phase = 0.0;
    let mut points: Vec<(f64, f64)> = Vec::with_capacity(n / group + 1);
    let k = TAU * HZ_PER_UNIT / sample_rate;
    let rest: Vec<(f64, f64)> = y
        .iter()
        .zip(&tones)
        .map(|(&v, t)| {
            let r = row(t);
            let tone: f64 = (0..4).map(|i| r[i] * c[i]).sum();
            // around the constant, so that a group does not turn far
            phase += k * (v as f64 - tone - c[4]);
            phase.sin_cos()
        })
        .collect();
    for g in rest.chunks_exact(group) {
        let (s, c) = g.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        points.push((c / group as f64, s / group as f64));
    }
    if points.is_empty() {
        return None;
    }
    let dt = group as f64 / sample_rate;
    let line = |hz: f64| {
        let (ds, dc) = (-TAU * hz * dt).sin_cos();
        let (mut re, mut im, mut a, mut b) = (0.0, 0.0, 1.0, 0.0);
        for &(x, y) in &points {
            re += x * a - y * b;
            im += x * b + y * a;
            (a, b) = (a * dc - b * ds, a * ds + b * dc);
        }
        re.hypot(im) / points.len() as f64
    };
    let peak = |from: f64, to: f64, step: f64| {
        (0..=((to - from) / step).round() as usize)
            .map(|i| from + i as f64 * step)
            .map(|hz| (hz, line(hz)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0.0, 0.0))
    };
    let (coarse, _) = peak(-REACH_HZ, REACH_HZ, 3.0);
    let (hz, quality) = peak(coarse - 3.0, coarse + 3.0, 0.1);
    Some(Carrier {
        offset_hz: c[4] * HZ_PER_UNIT + hz,
        quality,
    })
}

/// For each sample of `bits`: whether it is a mark, and sine and cosine of its tone.
fn tones(bits: &[u8], sample_rate: f64) -> Vec<(bool, f64, f64)> {
    let n = (bits.len() as f64 / BAUD * sample_rate) as usize;
    let mut phase = 0.0f64;
    (0..n)
        .map(|i| {
            let bit = ((i as f64 + 0.5) / sample_rate * BAUD) as usize;
            let mark = bits[bit.min(bits.len() - 1)] != 0;
            let f = if mark { MARK_HZ } else { SPACE_HZ };
            phase = (phase + TAU * f / sample_rate) % TAU;
            let (s, c) = phase.sin_cos();
            (mark, s, c)
        })
        .collect()
}

/// Gauss elimination of 5 equations; the last column is the right side.
fn solve(mut m: [[f64; 6]; 5]) -> Option<[f64; 5]> {
    for i in 0..5 {
        let p = (i..5).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
        m.swap(i, p);
        if m[i][i].abs() < 1e-9 {
            return None;
        }
        let top = m[i];
        for (r, line) in m.iter_mut().enumerate() {
            if r != i {
                let f = line[i] / top[i];
                for (v, t) in line.iter_mut().zip(top) {
                    *v -= f * t;
                }
            }
        }
    }
    Some(std::array::from_fn(|i| m[i][5] / m[i][i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eot::{air_bits, EotFrame};
    use crate::ffsk::modulate;

    fn frame(data: u64, offset: f64, rate: f64) -> (Vec<u8>, Vec<f32>) {
        let bits = air_bits(&EotFrame::from_data(data), 30);
        let mut audio = modulate(&bits, rate, 0.6);
        audio
            .iter_mut()
            .for_each(|v| *v += (offset / HZ_PER_UNIT) as f32);
        (bits, audio)
    }

    /// The message does not change the result, with an odd or an even number of space bits.
    #[test]
    fn does_not_depend_on_the_message() {
        for rate in [16_000.0, 48_000.0] {
            for data in [0x1_2345_6789, 0x1_2345_6788, 0x0fff_0000_1234, 0x7] {
                for offset in [-640.0, 0.0, 37.0, 410.0] {
                    let (bits, audio) = frame(data, offset, rate);
                    let end = bits.len() - 1;
                    // the audio goes on for one bit after the 80 bits of the frame
                    let c = measure(&audio, rate, &bits[end - 80..end]).unwrap();
                    assert!(
                        (c.offset_hz - offset).abs() < 1.0,
                        "{offset} {data:x}: {c:?}"
                    );
                    // 13.3 samples for a bit at 16 kHz: the tones fit less well
                    assert!(
                        c.quality > if rate == 48_000.0 { 0.95 } else { 0.88 },
                        "{c:?}"
                    );
                }
            }
        }
    }

    /// A reflection with another Doppler shift: the main path still gives the frequency, and the
    /// quality falls.
    #[test]
    fn a_reflection_lowers_the_quality() {
        let rate = 48_000.0;
        let (bits, audio) = frame(0x1_2345_6789, 100.0, rate);
        let end = bits.len() - 1;
        let k = TAU * HZ_PER_UNIT / rate;
        let mut phase = 0.0;
        let mut last = (1.0, 0.0);
        let mixed: Vec<f32> = audio
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                phase += k * v as f64;
                let (s, c) = phase.sin_cos();
                // 0.8 of the level, 45 Hz lower
                let (rs, rc) = (phase - TAU * 45.0 * i as f64 / rate).sin_cos();
                let z = (c + 0.8 * rc, s + 0.8 * rs);
                let turn = (z.1 * last.0 - z.0 * last.1).atan2(z.0 * last.0 + z.1 * last.1);
                last = z;
                (turn / k) as f32
            })
            .collect();
        let c = measure(&mixed, rate, &bits[end - 80..end]).unwrap();
        assert!((c.offset_hz - 100.0).abs() < 8.0, "{c:?}");
        assert!(c.quality < 0.85, "{c:?}");
    }

    #[test]
    fn too_little_audio() {
        assert_eq!(measure(&[0.0; 100], 48_000.0, &[1; 80]), None);
        assert_eq!(measure(&[], 48_000.0, &[]), None);
    }
}
