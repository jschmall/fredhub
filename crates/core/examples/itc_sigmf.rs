//! Decode ITC packets from SigMF recordings (ci16_le, centred on one channel, 48 kS/s):
//! `find DIR -name '*.sigmf-data' | itc_sigmf [--all]` prints one JSON line per packet
//! (good packets only, unless `--all`).

use fredhub_core::iq::C32;
use fredhub_core::itc::{link::hex, ItcReceiver};

fn main() {
    let all = std::env::args().any(|a| a == "--all");
    for path in std::io::stdin().lines() {
        let path = path.unwrap();
        let raw = std::fs::read(&path).unwrap();
        let s = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 16384.0;
        let iq: Vec<C32> = raw
            .chunks_exact(4)
            .map(|b| C32 {
                re: s(&b[..2]),
                im: s(&b[2..]),
            })
            .collect();
        let mut rx = ItcReceiver::new(48_000.0);
        let mut out = Vec::new();
        rx.process(&iq, &mut out);
        rx.finish(&mut out);
        for p in out.iter().filter(|p| all || p.ok) {
            let mut v = serde_json::to_value(p).unwrap();
            v["file"] = path.clone().into();
            v["t_s"] = (p.sample as f64 / 48_000.0).into();
            v["payload"] = hex(p.payload()).into();
            v["tail"] = hex(p.tail()).into();
            v["message"] = serde_json::to_value(p.message()).unwrap();
            println!("{v}");
        }
    }
}
