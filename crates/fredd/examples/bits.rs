//! Print the demodulated bit stream of a WAV file and mark EOT/HOT sync words.
//! For inspecting recordings (`fredd --record-dir`) that did not decode.
//!
//!     cargo run --release --example bits -- FILE.wav [MAX_ERRORS]

use fredhub_core::eot;
use fredhub_core::ffsk::Demodulator;
use fredhub_core::hot;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: bits FILE.wav [MAX_ERRORS]");
    let max_err: u32 = args.next().map(|s| s.parse().unwrap()).unwrap_or(4);
    let mut r = hound::WavReader::open(&path).expect("open wav");
    let spec = r.spec();
    let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
    let audio: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => r
            .samples::<i32>()
            .map(|s| s.unwrap() as f32 * scale)
            .collect(),
    };
    let mut d = Demodulator::new(spec.sample_rate as f64);
    let bits: Vec<u8> = audio.iter().filter_map(|&x| d.push(x)).collect();
    let s: String = bits
        .iter()
        .map(|b| if *b == 1 { '1' } else { '0' })
        .collect();
    println!("{} bits ({:.2} s)", bits.len(), bits.len() as f64 / 1200.0);
    for chunk in s.as_bytes().chunks(100) {
        println!("{}", std::str::from_utf8(chunk).unwrap());
    }
    let words = [
        ("EOT", eot::SYNC_WORD, eot::SYNC_BITS),
        ("HOT", hot::SYNC_WORD, hot::SYNC_BITS),
    ];
    for (name, word, n) in words {
        let mut sh = 0u32;
        for (i, &b) in bits.iter().enumerate() {
            sh = ((sh << 1) | b as u32) & ((1u64 << n) - 1) as u32;
            if i + 1 >= n as usize {
                let e = (sh ^ word).count_ones();
                let ei = (sh ^ !word & ((1u64 << n) - 1) as u32).count_ones();
                if e <= max_err || ei <= max_err {
                    println!(
                        "{name} sync ends at bit {} with {} errors{}",
                        i,
                        e.min(ei),
                        if ei < e { " (INVERTED)" } else { "" }
                    );
                }
            }
        }
    }
}
