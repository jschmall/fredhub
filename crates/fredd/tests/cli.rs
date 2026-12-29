//! End-to-end tests of the fredd binary.

use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn demo_wav() -> Option<PathBuf> {
    let p = root().join("fixtures/thirdparty/demo3eot.wav");
    if p.exists() {
        Some(p)
    } else {
        eprintln!("SKIP: {} missing, run fixtures/fetch.sh", p.display());
        None
    }
}

fn expected() -> Vec<serde_json::Value> {
    let s = std::fs::read_to_string(root().join("fixtures/demo3eot.expected.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    v["frames"].as_array().unwrap().clone()
}

fn parse_lines(out: &[u8]) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(out)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn assert_matches_expected(got: &[serde_json::Value]) {
    let exp = expected();
    assert_eq!(got.len(), exp.len(), "frame count");
    for (g, e) in got.iter().zip(&exp) {
        assert_eq!(g["schema"], 1);
        assert_eq!(g["type"], "eot");
        assert_eq!(g["raw"], e["raw"]);
        assert_eq!(g["eot"], e["eot"]);
    }
}

#[test]
fn decodes_demo_wav() {
    let Some(wav) = demo_wav() else { return };
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "-i"])
        .arg(format!("wav:{}", wav.display()))
        .output()
        .unwrap();
    assert!(out.status.success());
    let got = parse_lines(&out.stdout);
    assert_matches_expected(&got);
    // timing of the three frames within the file
    let offsets: Vec<f64> = got
        .iter()
        .map(|g| g["stream_offset_s"].as_f64().unwrap())
        .collect();
    assert!(
        (offsets[0] - 0.12).abs() < 0.01 && (offsets[2] - 2.08).abs() < 0.01,
        "{offsets:?}"
    );
}

fn demo_samples() -> Option<(Vec<f32>, u32)> {
    let wav = demo_wav()?;
    let mut r = hound::WavReader::open(wav).unwrap();
    let rate = r.spec().sample_rate;
    let s = r
        .samples::<i32>()
        .map(|v| v.unwrap() as f32 / 128.0)
        .collect();
    Some((s, rate))
}

#[test]
fn decodes_s16_from_stdin() {
    let Some((samples, rate)) = demo_samples() else {
        return;
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "-i", &format!("stdin:{rate}:s16")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|x| ((x * 32767.0) as i16).to_le_bytes())
        .collect();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_matches_expected(&parse_lines(&out.stdout));
}

/// Each message goes to the topic of its type. The broker here only accepts and reads.
#[test]
fn mqtt_out() {
    use std::io::Read;
    let Some(wav) = demo_wav() else { return };
    let broker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = broker.local_addr().unwrap();
    let reader = std::thread::spawn(move || {
        let (mut c, _) = broker.accept().unwrap();
        c.write_all(&[0x20, 2, 0, 0]).unwrap();
        let mut b = Vec::new();
        c.read_to_end(&mut b).unwrap();
        b
    });
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "--mqtt-topic", "rail/"])
        .args(["-o", &format!("mqtt:{addr}"), "-i"])
        .arg(format!("wav:{}", wav.display()))
        .output()
        .unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
    let got = reader.join().unwrap();
    let text = String::from_utf8_lossy(&got);
    let n = text
        .matches("rail/eot{\"schema\":1,\"type\":\"eot\"")
        .count();
    assert_eq!(n, expected().len());
    assert_eq!(got[got.len() - 2..], [0xe0, 0], "no clean end");
}

/// Simulates rtlsdr-airband `udp_stream` (f32 mono, 16 kHz) feeding fredd, with JSON out over UDP.
#[test]
fn udp_audio_in_udp_json_out() {
    let Some((samples, rate)) = demo_samples() else {
        return;
    };
    // crude 48k -> 16k decimation (average of 3) is fine for a 1.8 kHz signal
    assert_eq!(rate, 48000);
    let audio: Vec<f32> = samples
        .chunks(3)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();

    let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
    sink.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
    let in_addr = probe.local_addr().unwrap();
    drop(probe);

    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "-i", &format!("udp:{in_addr}")])
        .args([
            "-o",
            &format!("json:udp:{},json:stdout", sink.local_addr().unwrap()),
        ])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    for chunk in audio.chunks(320) {
        let b: Vec<u8> = chunk.iter().flat_map(|x| x.to_le_bytes()).collect();
        tx.send_to(&b, in_addr).unwrap();
        std::thread::sleep(Duration::from_micros(300));
    }
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    while got.len() < 3 {
        let n = sink.recv(&mut buf).expect("no JSON over UDP");
        got.push(serde_json::from_slice::<serde_json::Value>(&buf[..n]).unwrap());
    }
    let _ = child.kill();
    let _ = child.wait();
    assert_matches_expected(&got);
}

/// Demo audio FM-modulated into an 8-bit IQ capture (as rtl_sdr writes it), channel at +200 kHz, 960 kS/s.
fn demo_cu8() -> Option<Vec<u8>> {
    let (samples, rate) = demo_samples()?;
    let fs = 960_000.0f64;
    let ratio = fs / rate as f64;
    let (offset, dev) = (200_000.0f64, 4_000.0f64);
    let mut ph = 0f64;
    let mut bytes = Vec::with_capacity((samples.len() as f64 * ratio) as usize * 2);
    let mut noise = 12345u32;
    for i in 0..(samples.len() as f64 * ratio) as usize {
        let a = samples[((i as f64 / ratio) as usize).min(samples.len() - 1)] as f64;
        ph = (ph + std::f64::consts::TAU * (offset + dev * a) / fs) % std::f64::consts::TAU;
        noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = ((noise >> 24) as f64 - 128.0) / 16.0;
        bytes.push((127.5 + 60.0 * ph.cos() + n).clamp(0.0, 255.0) as u8);
        bytes.push((127.5 + 60.0 * ph.sin() - n).clamp(0.0, 255.0) as u8);
    }
    Some(bytes)
}

#[test]
fn decodes_cu8_iq_file() {
    let Some(bytes) = demo_cu8() else { return };
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("demo3eot.cu8");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "--sample-rate", "960000", "-i"])
        .arg(format!("iqfile:{}", path.display()))
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = parse_lines(&out.stdout);
    assert_matches_expected(&got);
    assert_eq!(got[0]["freq_hz"], 457_937_500);
}

/// Fake rtl_tcp server: checks the tuning commands, streams the IQ, then closes.
/// fredd must decode the frames and then exit non-zero (a live input ended).
#[test]
fn rtl_tcp_protocol() {
    use std::io::Read;
    let Some(bytes) = demo_cu8() else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d").unwrap();
        let mut cmds = Vec::new();
        c.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut b = [0u8; 5];
        while c.read_exact(&mut b).is_ok() {
            cmds.push((b[0], u32::from_be_bytes([b[1], b[2], b[3], b[4]])));
            if cmds.len() == 5 {
                break;
            }
        }
        c.write_all(&bytes).unwrap();
        cmds
    });
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args([
            "--stats-interval",
            "0",
            "--gain",
            "38.6",
            "--ppm",
            "-3",
            "-i",
            &format!("rtltcp:{addr}"),
        ])
        .output()
        .unwrap();
    let cmds = server.join().unwrap();
    assert_eq!(
        cmds,
        vec![
            (0x02, 960_000),
            (0x01, 457_737_500),
            (0x05, (-3i32) as u32),
            (0x03, 1),
            (0x04, 386)
        ],
        "rtl_tcp commands"
    );
    assert!(
        !out.status.success(),
        "fredd should report the ended live input"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("ended"));
    assert_matches_expected(&parse_lines(&out.stdout));
}

/// One 2.4 MS/s capture holding an EOT carrier (+600 kHz) and a HOT carrier (-600 kHz):
/// `--protocols eot,hot` must decode both, each tagged with its own type and frequency.
#[test]
fn eot_and_hot_from_one_iq_capture() {
    use fredhub_core::{eot, ffsk, hot, EotFrame, HotFrame};
    let (fs, ar, center) = (2_400_000.0f64, 48_000.0f64, 455_000_000u32);
    let audio_of = |bits: Vec<u8>| {
        let mut a = vec![0f32; 4800];
        a.extend(ffsk::modulate(&bits, ar, 0.5));
        a.extend(vec![0f32; 4800]);
        a
    };
    let e = EotFrame::from_data((40 << 24) | (54321 << 7) | 0b100);
    let h = HotFrame::from_data((54321 << 5) | (0x55 << 22), true);
    let ea = audio_of(eot::air_bits(&e, 48));
    let ha = audio_of(hot::air_bits(&h, 48));
    let n = (ea.len().max(ha.len()) as f64 * fs / ar) as usize;
    let at = |a: &[f32], i: usize| *a.get((i as f64 * ar / fs) as usize).unwrap_or(&0.0) as f64;
    let (mut p1, mut p2) = (0f64, 0f64);
    let mut bytes = Vec::with_capacity(n * 2);
    for i in 0..n {
        p1 = (p1 + std::f64::consts::TAU * (600_000.0 + 4_000.0 * at(&ea, i)) / fs)
            % std::f64::consts::TAU;
        p2 = (p2 + std::f64::consts::TAU * (-600_000.0 + 4_000.0 * at(&ha, i)) / fs)
            % std::f64::consts::TAU;
        bytes.push((127.5 + 30.0 * (p1.cos() + p2.cos())) as u8);
        bytes.push((127.5 + 30.0 * (p1.sin() + p2.sin())) as u8);
    }
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("eot-hot.cu8");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args([
            "--stats-interval",
            "0",
            "--sample-rate",
            "2400000",
            "--protocols",
            "eot,hot",
        ])
        .args(["--center", &center.to_string()])
        .args([
            "--freq",
            &(center + 600_000).to_string(),
            "--hot-freq",
            &(center - 600_000).to_string(),
        ])
        .arg("-i")
        .arg(format!("iqfile:{}", path.display()))
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = parse_lines(&out.stdout);
    assert_eq!(got.len(), 2, "{got:?}");
    let eot_msg = got.iter().find(|m| m["type"] == "eot").expect("eot frame");
    let hot_msg = got.iter().find(|m| m["type"] == "hot").expect("hot frame");
    assert_eq!(eot_msg["eot"]["unit_addr"], 54321);
    assert_eq!(eot_msg["freq_hz"], center + 600_000);
    assert_eq!(eot_msg["repeater"], false);
    assert!(hot_msg.get("repeater").is_none());
    assert_eq!(hot_msg["hot"]["unit_addr"], 54321);
    assert_eq!(hot_msg["hot"]["command"], "status_request");
    assert_eq!(hot_msg["freq_hz"], center - 600_000);
    assert!(hot_msg.get("eot").is_none());
}

#[test]
fn probe_channel_next_to_eot() {
    use fredhub_core::{eot, ffsk, EotFrame};
    let (fs, ar, center) = (2_400_000.0f64, 48_000.0f64, 455_000_000u32);
    let audio_of = |bits: Vec<u8>, sign: f32| {
        let mut a = vec![0f32; 4800];
        a.extend(ffsk::modulate(&bits, ar, 0.5).into_iter().map(|x| x * sign));
        a.extend(vec![0f32; 4800]);
        a
    };
    let e = EotFrame::from_data((40 << 24) | (54321 << 7) | 0b100);
    let d = EotFrame::from_data((10 << 24) | (11111 << 7) | 0b100);
    // EOT 200 Hz above its channel; an EOT-framed signal with mark/space swapped
    // (complemented bits) 12.5 kHz below it
    let ea = audio_of(eot::air_bits(&e, 48), 1.0);
    let da = audio_of(
        eot::air_bits(&d, 48).into_iter().map(|b| b ^ 1).collect(),
        1.0,
    );
    let n = (ea.len().max(da.len()) as f64 * fs / ar) as usize;
    let at = |a: &[f32], i: usize| *a.get((i as f64 * ar / fs) as usize).unwrap_or(&0.0) as f64;
    let (mut p1, mut p2) = (0f64, 0f64);
    let mut bytes = Vec::with_capacity(n * 2);
    for i in 0..n {
        p1 = (p1 + std::f64::consts::TAU * (600_200.0 + 3_500.0 * at(&ea, i)) / fs)
            % std::f64::consts::TAU;
        p2 = (p2 + std::f64::consts::TAU * (587_500.0 + 3_500.0 * at(&da, i)) / fs)
            % std::f64::consts::TAU;
        bytes.push((127.5 + 30.0 * (p1.cos() + p2.cos())) as u8);
        bytes.push((127.5 + 30.0 * (p1.sin() + p2.sin())) as u8);
    }
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("eot-probe.cu8");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0", "--sample-rate", "2400000"])
        .args(["--center", &center.to_string()])
        .args(["--freq", &(center + 600_000).to_string()])
        .args(["--probe", &(center + 587_500).to_string()])
        .arg("-i")
        .arg(format!("iqfile:{}", path.display()))
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("shared first stage"), "{stderr}");
    let got = parse_lines(&out.stdout);
    assert_eq!(got.len(), 2, "{got:?}");
    let eot_msg = got.iter().find(|m| m["type"] == "eot").expect("eot frame");
    let probe = got
        .iter()
        .find(|m| m["type"] == "probe")
        .expect("probe frame");
    assert_eq!(eot_msg["eot"]["unit_addr"], 54321);
    let off = eot_msg["freq_offset_hz"].as_f64().unwrap();
    assert!((off - 200.0).abs() < 15.0, "{off}");
    // carrier amplitude 30/127.5 of full scale -> about -12.6 dBFS
    let rf = eot_msg["rf_dbfs"].as_f64().unwrap();
    assert!((-16.0..-9.0).contains(&rf), "{rf}");
    assert!(eot_msg.get("probe_as").is_none());
    assert_eq!(probe["probe_as"], "eot");
    assert_eq!(probe["inverted"], true);
    assert_eq!(probe["repeater"], false);
    assert_eq!(probe["freq_hz"], center + 587_500);
    assert_eq!(probe["eot"]["unit_addr"], 11111);
    assert!(
        probe["freq_offset_hz"].as_f64().unwrap().abs() < 15.0,
        "{probe}"
    );
}

#[test]
fn empty_probe_list_means_no_probes() {
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_PROBE", "")
        .args(["--stats-interval", "0", "-i", "wav:/nonexistent.wav"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("--probe"), "{stderr}");
    assert!(stderr.contains("nonexistent"), "{stderr}");
}

#[test]
fn enabled_option_accepts_a_value() {
    // the input does not exist: an enabled fredd stops with an error, a disabled one says so first
    for (value, disabled) in [("false", true), ("off", true), ("true", false)] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
            .env_remove("FREDD_ENABLED")
            .args(["--enabled", value, "-i", "wav:/nonexistent.wav"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let _ = child.kill();
        child.wait().unwrap();
        assert_eq!(line.contains("disabled"), disabled, "{value}: {line}");
        assert!(line.contains("nonexistent"), "{value}: {line}");
    }
}

#[test]
fn disabled_reports_stats_without_opening_input() {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let status = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("disabled-status.json");
    let _ = std::fs::remove_file(&status);
    let child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_ENABLED", "false")
        .env("FREDD_NAME", "itc")
        .env("FREDD_PROTOCOLS", "itc") // not validated while disabled
        .args(["--stats-interval", "1", "--station", "s1"])
        .args(["-i", "rtlsdr:99"])
        .arg("-o")
        .arg(format!("json:udp:{}", sock.local_addr().unwrap()))
        .arg("--status-file")
        .arg(&status)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut buf = [0u8; 4096];
    let n = sock.recv(&mut buf).expect("stats message");
    let v: serde_json::Value = serde_json::from_slice(&buf[..n]).unwrap();
    assert_eq!(v["type"], "stats");
    assert_eq!(v["enabled"], false);
    assert_eq!(v["name"], "itc");
    assert_eq!(v["station"], "s1");
    assert!(v["uptime_s"].is_u64());
    // the status file follows shortly after the UDP send
    std::thread::sleep(Duration::from_millis(300));
    let st: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&status).unwrap()).unwrap();
    assert_eq!(st["enabled"], false);
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("disabled"), "{stderr}");
    assert!(!stderr.to_lowercase().contains("device"), "{stderr}");
    let _ = std::fs::remove_file(&status);
}

#[test]
fn itc_stands_alone_and_needs_iq() {
    let run = |protocols: &str, input: &str, extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
            .env("FREDD_PROTOCOLS", protocols)
            .args(["--stats-interval", "0", "--watchdog-s", "0", "-i", input])
            .args(extra)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    let (ok, err) = run("itc,eot", "iqfile:/dev/null", &[]);
    assert!(!ok && err.contains("fredd of its own"), "{err}");
    let (ok, err) = run("itc", "iqfile:/dev/null", &["--dpu", "452925000"]);
    assert!(!ok && err.contains("fredd of its own"), "{err}");
    // 1.024 MS/s is not a multiple of 48 kS/s
    let (ok, err) = run("itc", "iqfile:/dev/null", &["--sample-rate", "1024000"]);
    assert!(!ok && err.contains("multiple of 48000"), "{err}");
    // an explicit center is never moved; the automatic one follows the channels
    let far = ["--itc-channels", "219000000", "--center", "221056250"];
    let (ok, err) = run("itc", "iqfile:/dev/null", &far);
    assert!(!ok && err.contains("outside the capture"), "{err}");
    let (ok, err) = run("itc", "iqfile:/dev/null", &far[..2]);
    assert!(ok, "{err}");
}

#[test]
fn channels_too_far_apart_for_one_sdr() {
    let run = |extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
            .env("FREDD_PROTOCOLS", "eot,hot")
            .args(["--stats-interval", "0", "-i", "iqfile:/dev/null"])
            .args(extra)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), err)
    };
    let (ok, err) = run(&[]);
    assert!(
        !ok && err.contains("one dongle and one fredd service per band"),
        "{err}"
    );
    // with a center of your own: the error about that center
    let (ok, err) = run(&["--center", "457737500"]);
    assert!(!ok && err.contains("outside the capture"), "{err}");
    let (ok, err) = run(&["--sample-rate", "6000000"]);
    assert!(ok && err.contains("centre 455437500 Hz"), "{err}");
}

#[test]
fn itc_runs_on_a_cs16_file() {
    // 0.5 s of quiet 16-bit IQ at 2.4 MS/s: no packets, one final stats line
    let path = std::env::temp_dir().join(format!("fredd-itc-cli-{}.cs16", std::process::id()));
    let mut x: u32 = 7;
    let bytes: Vec<u8> = (0..2_400_000)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            ((x >> 24) as i16 - 128).to_le_bytes()
        })
        .collect();
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_PROTOCOLS", "itc")
        .env("FREDD_ITC_GATE", "false")
        .args(["--stats-interval", "0", "--watchdog-s", "0"])
        .args(["-i", &format!("iqfile:{}:cs16", path.display())])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("9 channels"), "{stderr}");
    let stats = stderr
        .lines()
        .find_map(|l| l.strip_prefix("fredd stats: "))
        .expect("stats line");
    let v: serde_json::Value = serde_json::from_str(stats).unwrap();
    assert_eq!(v["channel"], "itc");
    assert_eq!(v["itc_packets"], 0);
    assert_eq!(v["itc_gate_duty"], 1.0);
    assert_eq!(v["itc_channels"].as_array().unwrap().len(), 9);
    assert!(v["itc_offset_hz"].is_null());
    assert_eq!(v["audio_s"], 1.0); // 1.2 M samples = 0.5 s, rounded
    assert!(String::from_utf8_lossy(&out.stdout).trim().is_empty());
}

#[test]
fn empty_protocols_need_probes() {
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_PROTOCOLS", "")
        .env("FREDD_PROBE", "")
        .args(["--stats-interval", "0", "-i", "wav:/nonexistent.wav"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("no protocol selected"), "{stderr}");
}

#[test]
fn probe_only_fredd_with_name() {
    use fredhub_core::{eot, ffsk, EotFrame};
    // DPU-style dongle: no EOT/HOT channel, one probe; default centre = 200 kHz below it
    let (fs, ar, probe) = (960_000.0f64, 48_000.0f64, 457_950_000u32);
    let d = EotFrame::from_data((10 << 24) | (22222 << 7) | 0b100);
    let mut a = vec![0f32; 4800];
    a.extend(ffsk::modulate(&eot::air_bits(&d, 48), ar, 0.5));
    a.extend(vec![0f32; 4800]);
    let n = (a.len() as f64 * fs / ar) as usize;
    let mut p = 0f64;
    let mut bytes = Vec::with_capacity(n * 2);
    for i in 0..n {
        let x = *a.get((i as f64 * ar / fs) as usize).unwrap_or(&0.0) as f64;
        p = (p + std::f64::consts::TAU * (200_000.0 + 3_500.0 * x) / fs) % std::f64::consts::TAU;
        bytes.push((127.5 + 40.0 * p.cos()) as u8);
        bytes.push((127.5 + 40.0 * p.sin()) as u8);
    }
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("probe-only.cu8");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_PROTOCOLS", "")
        .env("FREDD_NAME", "hot-dpu")
        .args(["--stats-interval", "0", "--sample-rate", "960000"])
        .args(["--probe", &probe.to_string()])
        .arg("-i")
        .arg(format!("iqfile:{}", path.display()))
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("probe channel {probe} Hz (offset +200000 Hz")),
        "{stderr}"
    );
    let got = parse_lines(&out.stdout);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["type"], "probe");
    assert_eq!(got[0]["name"], "hot-dpu");
    assert_eq!(got[0]["eot"]["unit_addr"], 22222);
}

/// `n` EOT frames, one a second, as 16 kHz audio. The unit addresses are 1, 2, 3 ...
fn eot_seconds(n: u32) -> Vec<f32> {
    use fredhub_core::{eot, ffsk, EotFrame};
    let mut a = Vec::new();
    for i in 1..=n {
        let f = EotFrame::from_data((40 << 24) | ((i as u64) << 7) | 0b100);
        let mut s = vec![0f32; 1600];
        s.extend(ffsk::modulate(&eot::air_bits(&f, 48), 16_000.0, 0.5));
        s.resize(16_000, 0.0);
        a.extend(s);
    }
    a
}

fn f32_bytes(a: &[f32]) -> Vec<u8> {
    a.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Run fredd on `input` with stdin; returns what it wrote to stdout.
fn run_stdin(args: &[&str], stdin: &[u8]) -> Vec<serde_json::Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "0"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    parse_lines(&child.wait_with_output().unwrap().stdout)
}

fn eot_units(msgs: &[serde_json::Value]) -> Vec<u64> {
    let unit = |m: &serde_json::Value| m["eot"]["unit_addr"].as_u64().unwrap();
    msgs.iter().map(unit).collect()
}

/// One bad float sample must not stop the decoder: only silence takes its place.
#[test]
fn invalid_float_samples_do_not_stop_decoding() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut a = eot_seconds(4);
        a[17_000 - 1_200] = bad; // between the first and the second frame
        let got = run_stdin(&["-i", "stdin:16000:f32"], &f32_bytes(&a));
        assert_eq!(eot_units(&got), [1, 2, 3, 4], "stdin, {bad}");

        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bad-{bad}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        a.iter().for_each(|&s| w.write_sample(s).unwrap());
        w.finalize().unwrap();
        let got = run_stdin(&["-i", &format!("wav:{}", path.display())], &[]);
        let _ = std::fs::remove_file(&path);
        assert_eq!(eot_units(&got), [1, 2, 3, 4], "wav, {bad}");
    }
}

/// A file is read much faster than the messages go out: all of them must arrive before fredd ends.
#[test]
fn a_file_sends_every_message_over_udp_before_the_end() {
    let sink = UdpSocket::bind("127.0.0.1:0").unwrap();
    sink.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let out = format!("json:udp:{}", sink.local_addr().unwrap());
    run_stdin(
        &["-i", "stdin:16000:f32", "-o", &out],
        &f32_bytes(&eot_seconds(120)),
    );
    // fredd has ended: what did not arrive is lost
    let mut buf = [0u8; 4096];
    let mut got = Vec::new();
    while let Ok(n) = sink.recv(&mut buf) {
        got.push(serde_json::from_slice(&buf[..n]).unwrap());
    }
    assert_eq!(eot_units(&got), (1..=120).collect::<Vec<u64>>());
}

/// GET from the web port of a running fredd: the status line and the body.
fn get(addr: &str, path: &str) -> (String, String) {
    use std::io::Read;
    let mut c = std::net::TcpStream::connect(addr).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(c, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    let (head, body) = s.split_once("\r\n\r\n").unwrap();
    (
        head.lines().next().unwrap().to_string(),
        body.trim_end().to_string(),
    )
}

/// The address in the log line "fredd: web port ADDR" of a fredd started with port 0. The rest of
/// the log is read too, so that fredd never waits for this test.
fn web_addr(child: &mut std::process::Child) -> String {
    use std::io::{BufRead, BufReader};
    let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
    let addr = log
        .by_ref()
        .map(|l| l.unwrap())
        .find_map(|l| l.strip_prefix("fredd: web port ").map(str::to_string))
        .expect("the web port");
    std::thread::spawn(move || log.for_each(drop));
    addr
}

#[test]
fn web_port_has_the_messages_without_another_output() {
    let Some((samples, rate)) = demo_samples() else {
        return;
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--stats-interval", "1", "--name", "eot", "-o", ""])
        .args(["--http", "127.0.0.1:0", "-i", &format!("stdin:{rate}:s16")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let addr = web_addr(&mut child);
    let mut stdin = child.stdin.take().unwrap();
    let pcm: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
        .collect();
    stdin.write_all(&pcm).unwrap();
    // stdin stays open: fredd goes on, with silence so that the last frame and the report come
    let mut got = Vec::new();
    for _ in 0..100 {
        stdin.write_all(&vec![0; rate as usize / 5]).unwrap();
        let (status, body) = get(&addr, "/api/messages?type=eot,hot");
        assert_eq!(status, "HTTP/1.1 200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        got = v["messages"].as_array().unwrap().clone();
        if got.len() == 3 && get(&addr, "/metrics").1.contains("fredd_realtime_ratio") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_matches_expected(&got);
    let (_, m) = get(&addr, "/metrics");
    for line in [
        "fredd_messages_total{type=\"eot\"} 3",
        "fredd_frames_total{channel=\"eot\"} 3",
        "fredd_enabled 1",
    ] {
        assert!(m.lines().any(|l| l == line), "{line} not in {m}");
    }
    assert_eq!(
        get(&addr, "/healthz"),
        ("HTTP/1.1 200 OK".into(), "ok".into())
    );
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stdout.is_empty(), "no other output");
}

#[test]
fn web_port_of_a_disabled_fredd_is_healthy() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_ENABLED", "false")
        .args(["--http", "127.0.0.1:0"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let addr = web_addr(&mut child);
    let mut health = get(&addr, "/healthz");
    // the port is open a moment before the state is known
    for _ in 0..50 {
        if health.1 == "disabled" {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        health = get(&addr, "/healthz");
    }
    let m = get(&addr, "/metrics").1;
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(health, ("HTTP/1.1 200 OK".into(), "disabled".into()));
    assert!(m.contains("\nfredd_enabled 0\n"), "{m}");
}

#[test]
fn a_web_port_in_use_is_an_error() {
    let used = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = used.local_addr().unwrap().to_string();
    let out = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .env("FREDD_ENABLED", "false")
        .args(["--http", &addr])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("FREDD_HTTP: cannot open"), "{log}");
}
