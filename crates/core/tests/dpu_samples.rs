//! DPU decoding of real recordings, which are not in the repository: set FREDHUB_DPU_SAMPLES to
//! a directory with `samples/<freq>/*.sigmf-data` (ci16, 48 kS/s) and `samples-expected.jsonl`.

use fredhub_core::dpu::hex;
use fredhub_core::iq::{Back, C32};
use fredhub_core::DpuDecoder;
use std::path::Path;

fn decode(path: &Path) -> Vec<(String, u8)> {
    let raw = std::fs::read(path).unwrap();
    let iq: Vec<C32> = raw
        .chunks_exact(4)
        .map(|b| C32 {
            re: i16::from_le_bytes([b[0], b[1]]) as f32 / 16384.0,
            im: i16::from_le_bytes([b[2], b[3]]) as f32 / 16384.0,
        })
        .collect();
    let mut back = Back::new(48_000.0, 0.0, 48_000.0);
    let mut dec = DpuDecoder::new(back.audio_rate);
    let mut out = Vec::new();
    for c in iq.chunks(3000) {
        let (mut a, mut p) = (Vec::new(), Vec::new());
        back.process_power(c, &mut a, &mut p);
        dec.process(&a, Some(&p), &mut out);
    }
    dec.finish(&mut out);
    out.iter().map(|d| (hex(&d.bytes), d.corrected)).collect()
}

#[test]
fn decodes_the_recorded_samples() {
    let Ok(dir) = std::env::var("FREDHUB_DPU_SAMPLES") else {
        eprintln!("SKIP: FREDHUB_DPU_SAMPLES not set");
        return;
    };
    let dir = Path::new(&dir);
    let mut expected: Vec<String> = std::fs::read_to_string(dir.join("samples-expected.jsonl"))
        .unwrap()
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            v["hex"].as_str().unwrap().to_string()
        })
        .collect();
    let mut got: Vec<String> = Vec::new();
    for ch in std::fs::read_dir(dir.join("samples")).unwrap() {
        for f in std::fs::read_dir(ch.unwrap().path()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "sigmf-data") {
                got.extend(decode(&f).into_iter().map(|m| m.0));
            }
        }
    }
    expected.sort();
    got.sort();
    let missing: Vec<_> = expected.iter().filter(|m| !got.contains(m)).collect();
    let extra: Vec<_> = got.iter().filter(|m| !expected.contains(m)).collect();
    eprintln!("{} decoded, {} expected", got.len(), expected.len());
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?}\nextra {extra:?}"
    );
}
