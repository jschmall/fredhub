//! CPU cost of the ITC channel bank alone on noise (gates closed: the channelizer): nine
//! channels at 2.4 MS/s. Usage: `cargo run --release -p fredhub-core --example itc_bank_bench [seconds]`.
use fredhub_core::iq::C32;
use fredhub_core::itc::wideband::{GateConfig, ItcBank};

fn main() {
    let secs: f64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(30.0);
    let rate = 2_400_000.0;
    let chans = [
        220_112_500u64,
        220_137_500,
        220_412_500,
        220_437_500,
        220_712_500,
        220_737_500,
        220_762_500,
        221_112_500,
        221_762_500,
    ];
    let mut bank = ItcBank::new(rate, 221_056_250.0, &chans, Some(GateConfig::default())).unwrap();
    let mut x: u32 = 1;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32 - 0.5) * 0.01
    };
    let block: Vec<C32> = (0..65_536)
        .map(|_| C32 {
            re: rnd(),
            im: rnd(),
        })
        .collect();
    let n = (secs * rate / block.len() as f64) as usize;
    let mut out = Vec::new();
    let t = std::time::Instant::now();
    for _ in 0..n {
        bank.process(&block, &mut out);
    }
    let s = t.elapsed().as_secs_f64();
    let signal = (n * block.len()) as f64 / rate;
    println!(
        "{signal:.0} s of signal in {s:.2} s = {:.1}% of one core ({} packets)",
        s / signal * 100.0,
        out.len()
    );
}
