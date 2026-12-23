//! ITC from a synthetic 2.4 MS/s capture, through the fredd binary. Needs the private test
//! recordings (FREDHUB_ITC_FIXTURES, as for `crates/core/tests/itc_fixtures.rs`); skips without.
//!
//! Each channel's 48 kS/s recordings are upsampled to 2.4 MS/s, mixed to their offset from
//! 221.05625 MHz and placed one after another with 1 s of noise between them; the channels run
//! at the same time. Noise is added and the sum is quantised to 8-bit IQ (cu8), like an RTL-SDR,
//! then streamed through a FIFO into `fredd --protocols itc`. fredd must find the packets that the
//! receiver finds on the 48 kS/s files themselves.
//!
//! FREDHUB_ITC_GATES=true,false runs fredd once per gate setting (default: true). Each run
//! prints fredd's CPU time per second of signal (cores used).

use fredhub_core::iq::C32;
use fredhub_core::itc::link::hex;
use fredhub_core::itc::wideband::{kaiser_lowpass, upsampler, Interp};
use fredhub_core::itc::ItcReceiver;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RATE: f64 = 2_400_000.0;
const CENTER: i64 = 221_056_250;
const UP: usize = 50;
/// Silence before the first burst of each channel (lets the gate learn the floor), 48k samples.
const LEAD: usize = 3 * 48_000;
/// Noise between bursts, 48k samples.
const GAP: usize = 48_000;
/// After a burst, 48k zeros through the upsampler before it counts as idle.
const FLUSH: usize = 64;
/// Wideband noise in each 25 kHz channel, dBFS (cs16). The recordings bring their own noise
/// (floor -48 to -58 dBFS) and many of their packets are close to the decoding threshold: noise
/// added only 10 dB below their floor already loses about 4% of them. So this stays far below,
/// and fills the gaps between bursts for the gate.
const NOISE_DBFS_25K: f64 = -95.0;
/// The same for cu8, where it has to be at least about the 8-bit step.
const NOISE_DBFS_25K_CU8: f64 = -70.0;
/// With FREDHUB_ITC_FORMAT=cu8: an RTL-SDR's wideband noise dithers its 8-bit quantiser. The
/// test adds that dither as noise in a band that holds no ITC channel (+200 to +600 kHz from
/// the centre), about 1.5 steps RMS. (The recordings' own noise is only inside their channel and
/// below one 8-bit step, so 8-bit IQ made from them loses some weak packets that a real capture
/// would keep; the default cs16 avoids that.)
const DITHER_RMS: f32 = 1.5 / 127.5;
const DITHER_HZ: f64 = 400_000.0;
const MATCH_S: f64 = 0.005;
/// The common channel, where every base sends its beacon.
const COMMON: u64 = 220_137_500;
/// After fredd adds a channel: the end of a recording that was already on the air.
const ADD_MARGIN_S: f64 = 5.0;

fn read_ci16(path: &Path) -> Vec<C32> {
    let raw = std::fs::read(path).unwrap();
    let s = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 16384.0;
    raw.chunks_exact(4)
        .map(|b| C32 {
            re: s(&b[..2]),
            im: s(&b[2..]),
        })
        .collect()
}

struct Burst {
    /// 48k index in the channel's stream.
    at: usize,
    iq: Vec<C32>,
}

/// One packet: channel, time in the wideband stream (s), link type, payload hex.
#[derive(Debug, Clone)]
struct Pkt {
    ch: u64,
    t: f64,
    ty: u8,
    payload: String,
}

/// Makes one channel's share of the wideband stream, chunk by chunk.
struct ChanGen {
    offset_hz: f64,
    bursts: std::sync::Arc<Vec<Burst>>,
    next: usize,
    /// 48k index of the next sample to generate.
    pos: usize,
    up: Option<Vec<fredhub_core::itc::wideband::Interp>>,
    idle_after: usize,
    lo: Vec<C32>,
}

impl ChanGen {
    fn new(offset_hz: f64, bursts: std::sync::Arc<Vec<Burst>>) -> Self {
        let w = std::f64::consts::TAU * offset_hz / RATE;
        // offsets on the 6.25 kHz grid repeat every 384 samples at 2.4 MS/s
        let lo = (0..384)
            .map(|n| C32 {
                re: (w * n as f64).cos() as f32,
                im: (w * n as f64).sin() as f32,
            })
            .collect();
        ChanGen {
            offset_hz,
            bursts,
            next: 0,
            pos: 0,
            up: None,
            idle_after: 0,
            lo,
        }
    }

    /// Add the next `n48 * UP` wideband samples of this channel to `out`.
    fn add(&mut self, n48: usize, out: &mut [C32]) {
        assert_eq!((self.offset_hz as i64).rem_euclid(6250), 0);
        let start = self.pos;
        let mut x = vec![C32::default(); n48];
        let mut active = false;
        for (i, s) in x.iter_mut().enumerate() {
            let k = start + i;
            while self.next < self.bursts.len()
                && k >= self.bursts[self.next].at + self.bursts[self.next].iq.len()
            {
                self.next += 1;
            }
            if let Some(b) = self.bursts.get(self.next) {
                if k >= b.at {
                    *s = b.iq[k - b.at];
                    self.idle_after = k + FLUSH;
                }
                if k + FLUSH >= b.at {
                    active = true;
                }
            }
            if k < self.idle_after {
                active = true;
            }
        }
        self.pos += n48;
        if !active {
            self.up = None; // a fresh upsampler is all zeros, like a flushed one
            return;
        }
        let mut cur = x;
        for st in self.up.get_or_insert_with(|| upsampler(RATE)).iter_mut() {
            let mut o = Vec::with_capacity(cur.len() * 10);
            st.process(&cur, &mut o);
            cur = o;
        }
        let base = start * UP;
        for (i, (o, s)) in out.iter_mut().zip(&cur).enumerate() {
            let c = self.lo[(base + i) % 384];
            o.re += s.re * c.re - s.im * c.im;
            o.im += s.re * c.im + s.im * c.re;
        }
    }
}

/// Band-limited noise around `DITHER_HZ`: white noise at 480 kS/s, upsampled by 5, shifted.
struct Dither {
    up: Interp,
    rng: u64,
    pos: usize,
}

impl Dither {
    fn new() -> Self {
        Dither {
            up: Interp::new(&kaiser_lowpass(150_000.0, 240_000.0, RATE, 70.0), 5),
            rng: 0x2545_f491_4f6c_dd1d,
            pos: 0,
        }
    }

    fn add(&mut self, out: &mut [C32]) {
        let mut u = || {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            (self.rng >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        // uniform noise of variance 1/12 per component; the band keeps 1/5 of it after upsampling
        let k = DITHER_RMS * (12.0f32 * 5.0 / 2.0).sqrt();
        let x: Vec<C32> = (0..out.len() / 5)
            .map(|_| C32 {
                re: k * u(),
                im: k * u(),
            })
            .collect();
        let mut y = Vec::with_capacity(out.len());
        self.up.process(&x, &mut y);
        let w = std::f64::consts::TAU * DITHER_HZ / RATE;
        for (i, (o, s)) in out.iter_mut().zip(&y).enumerate() {
            let ph = w * ((self.pos + i) % 6) as f64; // 400 kHz repeats every 6 samples
            let (sn, cs) = (ph.sin() as f32, ph.cos() as f32);
            o.re += s.re * cs - s.im * sn;
            o.im += s.re * sn + s.im * cs;
        }
        self.pos += out.len();
    }
}

/// Upsampler delay in wideband samples (from an impulse).
fn upsampler_delay() -> f64 {
    let mut x = vec![C32::default(); 400];
    x[100].re = 1.0;
    let mut cur = x;
    for mut st in upsampler(RATE) {
        let mut o = Vec::new();
        st.process(&cur, &mut o);
        cur = o;
    }
    let (mut a, mut w) = (0.0, 0.0);
    for (i, z) in cur.iter().enumerate() {
        let p = (z.re * z.re + z.im * z.im) as f64;
        a += p * i as f64;
        w += p;
    }
    a / w - 100.0 * UP as f64
}

fn cpu_children_s() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = s.rsplit_once(')').unwrap().1.split_whitespace().collect();
    // fields after the name: state is index 0, so cutime = 14, cstime = 15 (stat fields 16, 17)
    let tick = 100.0;
    (f[13].parse::<f64>().unwrap() + f[14].parse::<f64>().unwrap()) / tick
}

/// The capture to make, and what the receiver finds in it.
struct Capture {
    gens: Vec<ChanGen>,
    chans: Vec<u64>,
    reference: Vec<Pkt>,
    total48: usize,
}

impl Capture {
    fn stream_s(&self) -> f64 {
        self.total48 as f64 / 48_000.0
    }

    fn gens(&self) -> Vec<ChanGen> {
        self.gens
            .iter()
            .map(|g| ChanGen::new(g.offset_hz, g.bursts.clone()))
            .collect()
    }
}

#[test]
fn fredd_decodes_itc_from_a_wideband_capture() {
    let Some(cap) = capture() else { return };
    let gates = std::env::var("FREDHUB_ITC_GATES").unwrap_or_else(|_| "true".into());
    for gate in gates.split(',').map(str::trim) {
        run_fredd(gate, &cap, None);
    }
}

/// fredd starts with the common channel alone and finds the others from the beacons.
#[test]
fn fredd_adds_the_channels_that_beacons_name() {
    let Some(cap) = capture() else { return };
    run_fredd("true", &cap, Some(COMMON));
}

fn capture() -> Option<Capture> {
    let Ok(dir) = std::env::var("FREDHUB_ITC_FIXTURES") else {
        eprintln!("SKIP: FREDHUB_ITC_FIXTURES not set");
        return None;
    };
    let dir = PathBuf::from(dir);
    let mut files: HashMap<u64, Vec<String>> = HashMap::new();
    for l in std::fs::read_to_string(dir.join("index.tsv"))
        .unwrap()
        .lines()
        .skip(1)
    {
        let f: Vec<&str> = l.split('\t').collect();
        files
            .entry(f[0].parse().unwrap())
            .or_default()
            .push(f[1].to_string());
    }
    let mut chans: Vec<u64> = files.keys().copied().collect();
    chans.sort();
    // FREDHUB_ITC_ONLY=220112500,...: a subset of the channels (for experiments)
    if let Ok(only) = std::env::var("FREDHUB_ITC_ONLY") {
        let keep: Vec<u64> = only
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        chans.retain(|c| keep.contains(c));
    }

    // load, place, and decode each file at 48 kS/s (the reference)
    let delay = upsampler_delay();
    let mut gens = Vec::new();
    let mut reference: Vec<Pkt> = Vec::new();
    let mut total48 = 0usize;
    for &ch in &chans {
        let mut names = files[&ch].clone();
        names.sort();
        names.dedup();
        let mut at = LEAD;
        let mut bursts = Vec::new();
        for n in names {
            let base = dir.join("iq").join(ch.to_string());
            let iq = read_ci16(&base.join(format!("{n}.sigmf-data")));
            bursts.push(Burst { at, iq });
            at += bursts.last().unwrap().iq.len() + GAP;
        }
        total48 = total48.max(at + GAP);
        gens.push(ChanGen::new(
            (ch as i64 - CENTER) as f64,
            std::sync::Arc::new(bursts),
        ));
    }
    std::thread::scope(|s| {
        let hs: Vec<_> = gens
            .iter()
            .zip(&chans)
            .map(|(g, &ch)| {
                s.spawn(move || {
                    let mut v = Vec::new();
                    for b in g.bursts.iter() {
                        let mut rx = ItcReceiver::new(48_000.0);
                        let mut out = Vec::new();
                        for c in b.iq.chunks(4800) {
                            rx.process(c, &mut out);
                        }
                        rx.finish(&mut out);
                        for p in out.into_iter().filter(|p| p.ok) {
                            v.push(Pkt {
                                ch,
                                t: ((b.at as u64 + p.sample) as f64 * UP as f64 + delay) / RATE,
                                ty: p.ty,
                                payload: hex(p.payload()),
                            });
                        }
                    }
                    v
                })
            })
            .collect();
        for h in hs {
            reference.extend(h.join().unwrap());
        }
    });
    let stream_s = total48 as f64 / 48_000.0;
    eprintln!(
        "synthetic capture: {} channels, {:.0} s at 2.4 MS/s, reference: {} good packets",
        chans.len(),
        stream_s,
        reference.len()
    );

    Some(Capture {
        gens,
        chans,
        reference,
        total48,
    })
}

/// The channels that fredd can find from `start`: named by two beacons on channels it decodes.
/// (The recordings of the common channel do not have a beacon of every base.)
fn reachable(start: u64, reference: &[Pkt]) -> Vec<u64> {
    let mut have = vec![start];
    loop {
        let mut named: HashMap<u64, u32> = HashMap::new();
        for r in reference {
            if r.ty != 2 || !r.payload.starts_with("88") || !have.contains(&r.ch) {
                continue;
            }
            let b: Vec<u64> = (0..r.payload.len() / 2)
                .map(|i| u64::from_str_radix(&r.payload[2 * i..2 * i + 2], 16).unwrap())
                .collect();
            let mut n = b[16..16 + (b[15] >> 3) as usize].to_vec();
            n.push(b[12]);
            n.sort();
            n.dedup();
            for c in n {
                *named.entry(217_587_500 + 25_000 * c).or_default() += 1;
            }
        }
        let before = have.len();
        for (c, n) in named {
            if n >= 2 && !have.contains(&c) {
                have.push(c);
            }
        }
        if have.len() == before {
            have.sort();
            return have;
        }
    }
}

/// `only`: start fredd with this channel alone and `--itc-add-channels true`; every other channel
/// is then compared from the time that fredd says it added it.
fn run_fredd(gate: &str, cap: &Capture, only: Option<u64>) {
    // one fredd at a time: the CPU time below is that of all child processes
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut gens, total48, stream_s) = (cap.gens(), cap.total48, cap.stream_s());
    let chans = only.map_or(cap.chans.clone(), |c| vec![c]);
    let fifo = std::env::temp_dir().join(format!(
        "fredd-itc-{}-{gate}-{}.cu8",
        std::process::id(),
        chans.len()
    ));
    let _ = std::fs::remove_file(&fifo);
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let list: Vec<String> = chans.iter().map(|c| c.to_string()).collect();
    let fmt = if std::env::var("FREDHUB_ITC_FORMAT").is_ok_and(|f| f == "cu8") {
        "cu8"
    } else {
        "cs16"
    };
    let cpu0 = cpu_children_s();
    let wall0 = std::time::Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fredd"))
        .args(["--input", &format!("iqfile:{}:{fmt}", fifo.display())])
        .args(["--protocols", "itc", "--sample-rate", "2400000"])
        .args(["--center", &CENTER.to_string()])
        .args(["--itc-channels", &list.join(",")])
        .args(["--itc-add-channels", &only.is_some().to_string()])
        .args([
            "--itc-gate",
            gate,
            "--stats-interval",
            "0",
            "--watchdog-s",
            "0",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        BufReader::new(stdout)
            .lines()
            .map(|l| l.unwrap())
            .collect::<Vec<_>>()
    });
    let err_reader = std::thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map(|l| l.unwrap())
            .collect::<Vec<_>>()
    });

    // generate and stream, 1 s at a time
    // open the FIFO once fredd has opened it for reading (a plain open would block for ever
    // if fredd exits first)
    let file = loop {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NONBLOCK: i32 = 0o4000;
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(&fifo)
        {
            // a reader is there: open again without O_NONBLOCK and drop the probe
            Ok(_probe) => break std::fs::OpenOptions::new().write(true).open(&fifo).unwrap(),
            Err(_) => {
                if let Some(st) = child.try_wait().unwrap() {
                    let errs = err_reader.join().unwrap();
                    panic!("fredd exited ({st}) before reading: {errs:?}");
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    };
    let mut w = std::io::BufWriter::with_capacity(1 << 20, file);
    let noise_db: f64 = std::env::var("FREDHUB_ITC_NOISE_DBFS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(
            if std::env::var("FREDHUB_ITC_FORMAT").is_ok_and(|f| f == "cu8") {
                NOISE_DBFS_25K_CU8
            } else {
                NOISE_DBFS_25K
            },
        );
    // cs16 (default): 16-bit samples, so the test measures fredd and not 8-bit quantisation;
    // the sum of nine channels at half level never clips
    let cu8 = std::env::var("FREDHUB_ITC_FORMAT").is_ok_and(|f| f == "cu8");
    let scale: f32 = std::env::var("FREDHUB_ITC_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(if cu8 { 1.0 } else { 0.5 });
    let sigma =
        (10f64.powf((noise_db + 10.0 * (RATE / 25_000.0).log10()) / 10.0) / 2.0).sqrt() as f32;
    let mut rng: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut gauss = move || {
        // sum of 4 uniforms: close enough to Gaussian for a noise floor
        let mut acc = 0.0f32;
        for _ in 0..4 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            acc += (rng >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
        }
        acc * 1.732
    };
    let (mut clipped, mut written) = (0u64, 0u64);
    let chunk48 = 48_000;
    let mut done48 = 0;
    let mut bytes = Vec::new();
    let mut dither = Dither::new();
    while done48 < total48 {
        let n48 = chunk48.min(total48 - done48);
        let parts: Vec<Vec<C32>> = std::thread::scope(|s| {
            let d = &mut dither;
            let mut hs: Vec<_> = vec![s.spawn(move || {
                let mut v = vec![C32::default(); n48 * UP];
                d.add(&mut v);
                v
            })];
            hs.extend(gens.iter_mut().map(|g| {
                s.spawn(move || {
                    let mut v = vec![C32::default(); n48 * UP];
                    g.add(n48, &mut v);
                    v
                })
            }));
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        bytes.clear();
        for i in 0..n48 * UP {
            let (mut re, mut im) = (sigma * gauss(), sigma * gauss());
            if cu8 {
                re += parts[0][i].re;
                im += parts[0][i].im;
            }
            for p in &parts[1..] {
                re += scale * p[i].re;
                im += scale * p[i].im;
            }
            for v in [re, im] {
                if cu8 {
                    let q = (v * 127.5 + 127.5).round();
                    if !(0.0..=255.0).contains(&q) {
                        clipped += 1;
                    }
                    bytes.push(q.clamp(0.0, 255.0) as u8);
                } else {
                    let q = (v * 32768.0).round();
                    if q.abs() > 32767.0 {
                        clipped += 1;
                    }
                    bytes.extend((q.clamp(-32768.0, 32767.0) as i16).to_le_bytes());
                }
            }
        }
        written += bytes.len() as u64;
        w.write_all(&bytes).unwrap();
        done48 += n48;
    }
    drop(w);
    let status = child.wait().unwrap();
    let cpu = cpu_children_s() - cpu0;
    let wall = wall0.elapsed().as_secs_f64();
    let _ = std::fs::remove_file(&fifo);
    let lines = reader.join().unwrap();
    let errs = err_reader.join().unwrap();
    assert!(status.success(), "fredd failed: {:?}", errs);

    // when each channel was added: "... name channel 221.7625 MHz, decoded from now on (12.3 s)"
    let mut from: HashMap<u64, f64> = chans.iter().map(|&c| (c, 0.0)).collect();
    for l in errs.iter().filter(|l| l.contains("decoded from now on")) {
        eprintln!("  {l}");
        let word = |w: &str| {
            let rest = &l[l.find(w).unwrap() + w.len()..];
            rest.split(' ').next().unwrap().parse::<f64>().unwrap()
        };
        let hz = (word("name channel ") * 1e6).round() as u64;
        from.insert(hz, word("now on (") + ADD_MARGIN_S);
    }
    let mut found: Vec<u64> = from.keys().copied().collect();
    found.sort();
    let want = match only {
        Some(c) => reachable(c, &cap.reference),
        None => cap.chans.clone(),
    };
    eprintln!("{} of {} channels decoded", found.len(), cap.chans.len());
    assert_eq!(found, want, "channels decoded at the end");
    // a base's own channel that no list holds, and channels known only from the lists
    assert!(found.contains(&221_762_500) && found.contains(&220_762_500));
    let reference: Vec<Pkt> = cap
        .reference
        .iter()
        .filter(|r| from.get(&r.ch).is_some_and(|&t| r.t >= t))
        .cloned()
        .collect();
    assert!(reference.len() * 2 > cap.reference.len());

    let mut got: Vec<Pkt> = Vec::new();
    let mut beacons_old = 0;
    let mut offsets = Vec::new();
    for l in &lines {
        let v: serde_json::Value = serde_json::from_str(l).unwrap();
        match v["type"].as_str() {
            Some("itc_packet") => {
                assert!(v["fields"]["kind"].is_string(), "{l}");
                got.push(Pkt {
                    ch: v["channel_hz"].as_u64().unwrap(),
                    t: v["stream_offset_s"].as_f64().unwrap(),
                    ty: v["link_type"].as_u64().unwrap() as u8,
                    payload: v["payload"].as_str().unwrap().to_string(),
                });
                if v["link_type"] == 2 && v["fields"]["kind"] == "beacon" {
                    offsets.push(v["freq_offset_hz"].as_f64().unwrap());
                }
            }
            Some("itc") => beacons_old += 1,
            _ => {}
        }
    }
    got.retain(|g| g.t >= from[&g.ch]);
    let matches = |a: &Pkt, b: &Pkt| {
        a.ch == b.ch && a.ty == b.ty && a.payload == b.payload && (a.t - b.t).abs() <= MATCH_S
    };
    let mut used = vec![false; got.len()];
    let mut missed = Vec::new();
    let mut dts = Vec::new();
    for r in &reference {
        match got
            .iter()
            .enumerate()
            .find(|(i, g)| !used[*i] && matches(r, g))
        {
            Some((i, g)) => {
                used[i] = true;
                dts.push(g.t - r.t);
            }
            None => missed.push(r.clone()),
        }
    }
    let extra: Vec<&Pkt> = got
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(g, _)| g)
        .collect();
    dts.sort_by(f64::total_cmp);
    let stats = errs
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("fredd stats: "))
        .unwrap_or("{}");
    let st: serde_json::Value = serde_json::from_str(stats).unwrap();
    eprintln!("--- gate {gate}, {fmt} ---");
    eprintln!(
        "streamed {:.0} MB, {} of {} values clipped",
        written as f64 / 1e6,
        clipped,
        written
    );
    eprintln!(
        "fredd: {} good packets ({} old-style beacon messages); reference {}: {} found, {} missed, {} extra",
        got.len(),
        beacons_old,
        reference.len(),
        reference.len() - missed.len(),
        missed.len(),
        extra.len()
    );
    if !dts.is_empty() {
        eprintln!(
            "time vs reference, ms: min {:.2} median {:.2} max {:.2}",
            dts[0] * 1e3,
            dts[dts.len() / 2] * 1e3,
            dts[dts.len() - 1] * 1e3
        );
    }
    eprintln!(
        "CPU: {:.1} s for {:.0} s of 2.4 MS/s = {:.1}% of one core (wall {:.0} s, gate duty {}, itc_offset_hz {})",
        cpu,
        stream_s,
        cpu / stream_s * 100.0,
        wall,
        st["itc_gate_duty"],
        st["itc_offset_hz"]
    );
    for c in st["itc_channels"].as_array().into_iter().flatten() {
        eprintln!("  {c}");
    }
    for m in missed.iter().take(20) {
        eprintln!("  missed {} {:.3}s {:#04x} {}", m.ch, m.t, m.ty, m.payload);
    }
    for m in extra.iter().take(20) {
        eprintln!("  extra  {} {:.3}s {:#04x} {}", m.ch, m.t, m.ty, m.payload);
    }
    assert!(
        missed.len() * 1000 <= reference.len() * 5,
        "fredd missed {} of {} packets",
        missed.len(),
        reference.len()
    );
    assert!(
        extra.len() * 1000 <= reference.len() * 5,
        "{} packets beyond the reference",
        extra.len()
    );
    assert!(dts.iter().all(|d| d.abs() <= MATCH_S));
    assert!(beacons_old > 0 && !offsets.is_empty());
}
