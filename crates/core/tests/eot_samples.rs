//! The repeater bit of EOT frames on real recordings, which are not in the repository: set
//! FREDHUB_EOT_SAMPLES to a directory with `*.sigmf-data` files (ci16, 48 kS/s, centred on the
//! EOT channel; searched in subdirectories too). FREDHUB_EOT_OUT writes the frames as JSON lines.

use fredhub_core::iq::{Back, C32};
use fredhub_core::{Config, Decoder};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|e| e == "sigmf-data") {
            out.push(p);
        }
    }
}

#[test]
fn repeater_bit_on_recordings() {
    let Ok(dir) = std::env::var("FREDHUB_EOT_SAMPLES") else {
        eprintln!("SKIP: FREDHUB_EOT_SAMPLES not set");
        return;
    };
    let mut paths = Vec::new();
    files(Path::new(&dir), &mut paths);
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    let mut sink = std::env::var("FREDHUB_EOT_OUT")
        .ok()
        .map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
    // (repeater, needed a correction) -> frames
    let mut n: BTreeMap<(Option<bool>, bool), usize> = BTreeMap::new();
    let mut rf: BTreeMap<Option<bool>, Vec<f32>> = BTreeMap::new();
    for p in &paths {
        let raw = std::fs::read(p).unwrap();
        let iq: Vec<C32> = raw
            .chunks_exact(4)
            .map(|b| C32 {
                re: i16::from_le_bytes([b[0], b[1]]) as f32 / 16384.0,
                im: i16::from_le_bytes([b[2], b[3]]) as f32 / 16384.0,
            })
            .collect();
        let mut back = Back::new(48_000.0, 0.0, 48_000.0);
        let mut dec = Decoder::new(back.audio_rate, Config::default());
        let mut audio = Vec::new();
        for c in iq.chunks(480) {
            audio.clear();
            back.process_power(c, &mut audio, &mut Vec::new());
            let mut got = Vec::new();
            dec.process(&audio, &mut got);
            for d in got {
                *n.entry((d.repeater, d.bch_corrected > 0)).or_default() += 1;
                rf.entry(d.repeater)
                    .or_default()
                    .push(back.power_frame_dbfs());
                if let Some(w) = &mut sink {
                    let line = serde_json::json!({
                        "file": p.file_name().unwrap().to_string_lossy(),
                        "at_s": d.end_sample as f64 / back.audio_rate,
                        "msg": {"type": "eot", "level_dbfs": d.level_dbfs,
                            "rf_dbfs": back.power_frame_dbfs(),
                            "freq_offset_hz": d.offset_hz, "freq_quality": d.carrier_quality,
                            "bch_corrected": d.bch_corrected, "raw": format!("{:016x}", d.codeword),
                            "repeater": d.repeater, "eot": d.eot()}});
                    writeln!(w, "{line}").unwrap();
                }
            }
        }
        let mut last = Vec::new();
        dec.finish(&mut last);
        for d in last {
            *n.entry((d.repeater, d.bch_corrected > 0)).or_default() += 1;
        }
    }
    let count = |r| n.get(&(r, false)).copied().unwrap_or(0);
    eprintln!(
        "{} recordings, frames (repeater, corrected): {n:?}",
        paths.len()
    );
    let (direct, copies) = (count(Some(false)), count(Some(true)));
    assert!(direct > 0 && copies > 0);
}
