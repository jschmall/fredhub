//! DPU decoding by the fredd binary, from synthetic IQ.

use fredhub_core::dpu;
use std::f64::consts::TAU;
use std::process::Command;

const RATE: f64 = 1_024_000.0;

/// FM transmissions of AFSK messages: (start s, offset Hz, amplitude, message) -> cu8 IQ.
fn iq(seconds: f64, tx: &[(f64, f64, f64, &[u8])]) -> Vec<u8> {
    let n = (seconds * RATE) as usize;
    let mut sum = vec![(0.0f64, 0.0f64); n];
    for (start, offset, amp, m) in tx {
        let mut bits = vec![1u8; 15];
        bits.extend(m.iter().flat_map(|&b| dpu::word_bits(b)));
        bits.push(1);
        let (mut tone, mut ph) = (0.0f64, 0.0f64);
        let first = (start * RATE) as usize;
        for i in 0..(bits.len() as f64 / 1200.0 * RATE) as usize {
            let one = bits[(i as f64 / RATE * 1200.0) as usize] == 1;
            tone += TAU * if one { 1300.0 } else { 2100.0 } / RATE;
            ph += TAU * (offset + 3000.0 * tone.sin()) / RATE;
            sum[first + i].0 += amp * ph.cos();
            sum[first + i].1 += amp * ph.sin();
        }
    }
    let q = |v: f64| (v * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8;
    // a little dither, so the silence is noise
    sum.iter()
        .enumerate()
        .flat_map(|(i, s)| {
            let d = ((i * 7919) % 101) as f64 / 5000.0 - 0.01;
            [q(s.0 + d), q(s.1 - d)]
        })
        .collect()
}

#[test]
fn decodes_two_channels_and_drops_the_weaker_copy() {
    let lead = dpu::encode(&[
        0x43, 1, 2, 0x55, 0x25, 0xa0, 0x8e, 0, 0, 0x13, 0, 0, 0x80, 0,
    ]);
    let mut st = vec![
        0xc4, 3, 4, 0x55, 0x25, 9, 0x8e, 0x14, 0x13, 180, 179, 1, 125, 2, 6,
    ];
    st.resize(18, 0);
    let remote = dpu::encode(&st);
    // centre 457.650: 457.925 at +275 kHz, 457.950 at +300 kHz
    let data = iq(
        3.0,
        &[
            (0.5, 275_100.0, 0.4, &lead),
            (0.5, 300_000.0, 0.04, &lead),
            (1.0, 275_000.0, 0.4, &remote),
        ],
    );
    let path = std::env::temp_dir().join(format!("fredd-dpu-{}.cu8", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let run = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
            .args(["--stats-interval", "0", "--sample-rate", "1024000"])
            .args(["--center", "457650000", "--protocols", "eot"])
            .args(["-i", &format!("iqfile:{}", path.display())])
            .args(extra)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{err}");
        let msgs: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        (msgs, err)
    };
    let both = "457925000,457950000";
    // a channel listed as probe too is a DPU channel
    let (got, err) = run(&["--dpu", both, "--probe", both]);
    let (off, _) = run(&[]);
    let _ = std::fs::remove_file(&path);
    assert!(off.is_empty());
    assert!(!err.contains("probe channel"), "{err}");
    assert_eq!(got.len(), 2, "{got:?}");
    for (m, raw) in got.iter().zip([&lead, &remote]) {
        assert_eq!((&m["schema"], &m["type"]), (&1.into(), &"dpu".into()));
        assert_eq!(m["freq_hz"], 457_925_000);
        assert_eq!(m["raw"], dpu::hex(raw));
        assert_eq!(m["dpu"]["train_key"], "55");
        assert!((m["rf_dbfs"].as_f64().unwrap() + 8.0).abs() < 1.0, "{m}");
    }
    assert!(
        (got[0]["freq_offset_hz"].as_f64().unwrap() - 100.0).abs() < 25.0,
        "{}",
        got[0]
    );
    assert_eq!(got[0]["dpu"]["command"]["throttle"], "N4");
    assert_eq!(got[1]["dpu"]["status"]["brake_pipe_psi"], 89.5);
}

#[test]
fn recorded_samples_through_the_binary() {
    let Ok(dir) = std::env::var("FREDHUB_DPU_SAMPLES") else {
        eprintln!("SKIP: FREDHUB_DPU_SAMPLES not set");
        return;
    };
    let dir = std::path::Path::new(&dir);
    // (message, whether the reference decoder had to repair it)
    let expected: Vec<(String, bool)> = std::fs::read_to_string(dir.join("samples-expected.jsonl"))
        .unwrap()
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            (v["hex"].as_str().unwrap().to_owned(), v["fixed"] != 0)
        })
        .collect();
    let mut got = Vec::new();
    let tmp = std::env::temp_dir().join(format!("fredd-dpu-s-{}.cu8", std::process::id()));
    for ch in std::fs::read_dir(dir.join("samples")).unwrap() {
        let ch = ch.unwrap();
        let freq = ch.file_name().into_string().unwrap();
        for f in std::fs::read_dir(ch.path()).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_none_or(|e| e != "sigmf-data") {
                continue;
            }
            let s: Vec<f32> = std::fs::read(f)
                .unwrap()
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32)
                .collect();
            // ci16 -> cu8 at full scale
            let peak = s.iter().fold(1.0f32, |a, b| a.max(b.abs()));
            let b: Vec<u8> = s
                .iter()
                .map(|v| (v / peak * 127.0 + 127.5).round() as u8)
                .collect();
            std::fs::write(&tmp, b).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
                .args(["--stats-interval", "0", "--sample-rate", "48000"])
                .args(["--center", &freq, "--dpu", &freq, "--protocols", ""])
                .args(["-i", &format!("iqfile:{}", tmp.display())])
                .output()
                .unwrap();
            for l in String::from_utf8_lossy(&out.stdout).lines() {
                let v: serde_json::Value = serde_json::from_str(l).unwrap();
                got.push(v["raw"].as_str().unwrap().to_owned());
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    // converting to 8 bits adds noise: messages at the limit may be lost, clean ones not
    let lost: Vec<_> = expected.iter().filter(|m| !got.contains(&m.0)).collect();
    let extra: Vec<_> = got
        .iter()
        .filter(|g| !expected.iter().any(|m| m.0 == **g))
        .collect();
    eprintln!(
        "{} of {} decoded",
        expected.len() - lost.len(),
        expected.len()
    );
    assert!(
        lost.len() <= 1 && lost.iter().all(|m| m.1) && extra.is_empty(),
        "lost {lost:?}, extra {extra:?}"
    );
}

/// rtl_airband with `continuous = false` sends audio only during a transmission. A message must go
/// out then, not with the next transmission.
#[test]
fn one_dpu_channel_does_not_wait_for_the_next_transmission() {
    use std::io::BufRead;
    use std::net::UdpSocket;
    use std::time::Duration;
    let m = dpu::encode(&[
        0x43, 1, 2, 0x55, 0x25, 0xa0, 0x8e, 0, 0, 0x13, 0, 0, 0x80, 0,
    ]);
    let mut bits = vec![1u8; 15];
    bits.extend(m.iter().flat_map(|&b| dpu::word_bits(b)));
    bits.push(1);
    let rate = 16_000.0;
    let mut ph = 0.0f64;
    let mut audio: Vec<f32> = (0..(bits.len() as f64 / 1200.0 * rate) as usize)
        .map(|i| {
            let one = bits[(i as f64 / rate * 1200.0) as usize] == 1;
            ph += TAU * if one { 1300.0 } else { 2100.0 } / rate;
            ph.sin() as f32 * 0.5
        })
        .collect();
    audio.resize(audio.len() + 1_600, 0.0); // 0.1 s until the squelch closes

    let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "--protocols", ""])
        .args(["--dpu", "457925000", "-i", &format!("udp:{addr}")])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = std::io::BufReader::new(child.stdout.take().unwrap());
    std::thread::spawn(move || {
        out.lines()
            .map_while(Result::ok)
            .for_each(|l| drop(tx.send(l)))
    });
    std::thread::sleep(Duration::from_millis(300));
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    for c in audio.chunks(320) {
        let b: Vec<u8> = c.iter().flat_map(|x| x.to_le_bytes()).collect();
        sock.send_to(&b, addr).unwrap();
        std::thread::sleep(Duration::from_micros(300));
    }
    let line = rx.recv_timeout(Duration::from_secs(3));
    let _ = child.kill();
    let _ = child.wait();
    let v: serde_json::Value = serde_json::from_str(&line.expect("no message")).unwrap();
    assert_eq!(v["raw"], dpu::hex(&m));
}
