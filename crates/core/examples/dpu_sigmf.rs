//! Decode DPU messages from SigMF recordings (ci16_le, 48 kS/s, centred on the channel):
//! `find DIR -name '*.sigmf-data' | dpu_sigmf` prints `path hex corrected` per message.

use fredhub_core::dpu::hex;
use fredhub_core::iq::{Back, C32};
use fredhub_core::DpuDecoder;

fn main() {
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
        let (mut audio, mut out) = (Vec::new(), Vec::new());
        Back::new(48_000.0, 0.0, 48_000.0).process(&iq, &mut audio);
        let mut dec = DpuDecoder::new(48_000.0);
        dec.process(&audio, None, &mut out);
        dec.finish(&mut out);
        for d in out {
            println!("{path} {} {}", hex(&d.bytes), d.corrected);
        }
    }
}
