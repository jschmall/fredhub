//! Signal sources. Each yields blocks of audio or IQ samples.

use anyhow::{bail, Context, Result};
use fredhub_core::iq::{cu8_to_c32, C32};
use std::io::{BufReader, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub enum Block {
    Audio(Vec<f32>),
    Iq(Vec<C32>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Audio { rate: f64 },
    Iq { rate: f64 },
}

pub trait Source: Send {
    fn kind(&self) -> Kind;
    /// Next block, or `None` at end of input.
    fn next_block(&mut self) -> Result<Option<Block>>;
    fn describe(&self) -> String;
    /// Live sources should never end; if they do, the device or connection is gone.
    fn is_live(&self) -> bool {
        false
    }
    /// Wall-clock time at which the last block's final sample arrived, when the source knows
    /// it better than "now" (a reader thread stamps blocks as they come off the device).
    fn block_time(&self) -> Option<std::time::SystemTime> {
        None
    }
}

/// Tuning used by IQ sources.
#[derive(Debug, Clone)]
pub struct Tuning {
    pub center_hz: u32,
    pub sample_rate: u32,
    /// Tuner gain in dB; `None` = automatic.
    pub gain_db: Option<f32>,
    pub ppm: i32,
    /// Per-stage gains for SoapySDR devices, e.g. Airspy LNA/MIX/VGA (applied after `gain_db`).
    pub gain_elements: Vec<(String, f64)>,
}

/// A float sample as read from outside, 0 when it is not a number. One NaN or infinity would stay in
/// the filters of a decoder and stop it until the next start.
pub fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// What the inputs of this fredd lost since its start (an input that is opened again goes on).
#[derive(Default)]
pub struct Losses {
    /// Times that samples were lost.
    pub overflows: AtomicU64,
    /// All the lost time, ms, plus 1. 0: this input cannot tell it.
    lost_ms: AtomicU64,
}

impl Losses {
    fn add_ms(&self, before: u64, ms: f64) -> u64 {
        let now = before + ms.round() as u64;
        self.lost_ms.store(now + 1, Ordering::Relaxed);
        now
    }

    /// All the lost time in seconds, also of losses that are too short for `overflows`.
    pub fn lost_s(&self) -> Option<f64> {
        let ms = self.lost_ms.load(Ordering::Relaxed).checked_sub(1)?;
        Some(ms as f64 / 1000.0)
    }
}

/// Parse an `--input` spec.
pub fn open(
    spec: &str,
    tuning: &Tuning,
    udp_rate: f64,
    losses: std::sync::Arc<Losses>,
) -> Result<Box<dyn Source>> {
    let (kind, arg) = spec.split_once(':').unwrap_or((spec, ""));
    Ok(match kind {
        "wav" => Box::new(WavSource::open(arg)?),
        "stdin" => {
            // stdin:RATE[:s16|f32]
            let mut it = arg.split(':');
            let rate: f64 = it.next().filter(|s| !s.is_empty()).unwrap_or("16000").parse().context("stdin rate")?;
            let fmt = SampleFormat::parse(it.next().unwrap_or("s16"))?;
            Box::new(RawAudio { reader: Box::new(std::io::stdin()), rate, fmt, name: "stdin".into() })
        }
        "udp" => Box::new(UdpAudio::bind(if arg.is_empty() { "0.0.0.0:5555" } else { arg }, udp_rate)?),
        "iqfile" => {
            // iqfile:PATH[:cu8|cs16]  (rate from --sample-rate)
            let (path, fmt) = match arg.rsplit_once(':') {
                Some((p, "cs16")) => (p, IqFormat::Cs16),
                Some((p, "cu8")) => (p, IqFormat::Cu8),
                _ => (arg, IqFormat::Cu8),
            };
            let f = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
            Box::new(Cu8Reader { reader: Box::new(BufReader::new(f)), rate: tuning.sample_rate as f64, name: format!("iqfile {arg}"), live: false, _child: None, fmt })
        }
        "rtltcp" => Box::new(Threaded::new(rtltcp(if arg.is_empty() { "127.0.0.1:1234" } else { arg }, tuning)?, losses)),
        "rtlsdr" => Box::new(Threaded::new(rtl_sdr(arg, tuning)?, losses)),
        "soapy" => Box::new(crate::soapy::SoapySource::open(arg, tuning, losses)?),
        _ => bail!("unknown input '{spec}' (wav:PATH, stdin:RATE[:s16|f32], udp:ADDR, rtltcp:HOST:PORT, rtlsdr[:SERIAL|:index=N], soapy:ARGS, iqfile:PATH)"),
    })
}

struct WavSource {
    samples: Option<Vec<f32>>,
    rate: f64,
    name: String,
}

impl WavSource {
    fn open(path: &str) -> Result<Self> {
        let mut r = hound::WavReader::open(path).with_context(|| format!("open {path}"))?;
        let spec = r.spec();
        let ch = spec.channels.max(1) as usize;
        let all: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => r
                .samples::<f32>()
                .map(|s| s.map(finite))
                .collect::<Result<_, _>>()?,
            hound::SampleFormat::Int => {
                let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
                r.samples::<i32>()
                    .map(|s| s.map(|v| v as f32 * scale))
                    .collect::<Result<_, _>>()?
            }
        };
        let samples = all.into_iter().step_by(ch).collect();
        Ok(WavSource {
            samples: Some(samples),
            rate: spec.sample_rate as f64,
            name: format!("wav {path}"),
        })
    }
}

impl Source for WavSource {
    fn kind(&self) -> Kind {
        Kind::Audio { rate: self.rate }
    }
    fn next_block(&mut self) -> Result<Option<Block>> {
        Ok(self.samples.take().map(Block::Audio))
    }
    fn describe(&self) -> String {
        self.name.clone()
    }
}

#[derive(Clone, Copy)]
enum SampleFormat {
    S16,
    F32,
}

impl SampleFormat {
    fn parse(s: &str) -> Result<Self> {
        match s {
            "s16" | "s16le" => Ok(Self::S16),
            "f32" | "f32le" => Ok(Self::F32),
            _ => bail!("sample format must be s16 or f32, got '{s}'"),
        }
    }
    fn width(self) -> usize {
        match self {
            Self::S16 => 2,
            Self::F32 => 4,
        }
    }
    fn decode(self, bytes: &[u8], out: &mut Vec<f32>) {
        match self {
            Self::S16 => out.extend(
                bytes
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0),
            ),
            Self::F32 => out.extend(
                bytes
                    .chunks_exact(4)
                    .map(|b| finite(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
            ),
        }
    }
}

struct RawAudio {
    reader: Box<dyn Read + Send>,
    rate: f64,
    fmt: SampleFormat,
    name: String,
}

impl Source for RawAudio {
    fn kind(&self) -> Kind {
        Kind::Audio { rate: self.rate }
    }
    fn next_block(&mut self) -> Result<Option<Block>> {
        let w = self.fmt.width();
        let mut buf = vec![0u8; 4096 * w];
        let n = read_full(&mut self.reader, &mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(n / w);
        self.fmt.decode(&buf[..n - n % w], &mut out);
        Ok(Some(Block::Audio(out)))
    }
    fn describe(&self) -> String {
        format!("{} ({} Hz)", self.name, self.rate)
    }
}

/// Read until `buf` is full or EOF; returns bytes read.
fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(n)
}

/// Mono float32 little-endian audio datagrams, as sent by rtlsdr-airband `udp_stream`.
struct UdpAudio {
    sock: UdpSocket,
    rate: f64,
    addr: String,
}

impl UdpAudio {
    fn bind(addr: &str, rate: f64) -> Result<Self> {
        let sock = UdpSocket::bind(addr).with_context(|| format!("bind udp {addr}"))?;
        // Wake up regularly during radio silence so stats and the status file stay current.
        sock.set_read_timeout(Some(Duration::from_secs(1)))?;
        Ok(UdpAudio {
            sock,
            rate,
            addr: addr.into(),
        })
    }
}

impl Source for UdpAudio {
    fn kind(&self) -> Kind {
        Kind::Audio { rate: self.rate }
    }
    fn next_block(&mut self) -> Result<Option<Block>> {
        let mut buf = vec![0u8; 65536];
        let n = match self.sock.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                0
            }
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::with_capacity(n / 4);
        SampleFormat::F32.decode(&buf[..n], &mut out);
        Ok(Some(Block::Audio(out)))
    }
    fn describe(&self) -> String {
        format!("udp f32 audio on {} ({} Hz)", self.addr, self.rate)
    }
    fn is_live(&self) -> bool {
        true
    }
}

/// Unsigned 8-bit IQ from a reader (file, rtl_tcp socket, rtl_sdr stdout).
/// Sample format of an IQ file: unsigned 8-bit (RTL-SDR) or signed 16-bit little-endian.
#[derive(Clone, Copy, PartialEq)]
enum IqFormat {
    Cu8,
    Cs16,
}

struct Cu8Reader {
    fmt: IqFormat,
    reader: Box<dyn Read + Send>,
    rate: f64,
    name: String,
    live: bool,
    _child: Option<ChildGuard>,
}

impl Source for Cu8Reader {
    fn kind(&self) -> Kind {
        Kind::Iq { rate: self.rate }
    }
    fn next_block(&mut self) -> Result<Option<Block>> {
        let mut buf = vec![0u8; 1 << 17];
        let n = read_full(&mut self.reader, &mut buf)?;
        if n < 2 {
            return Ok(None);
        }
        let mut out = Vec::with_capacity(n / 2);
        match self.fmt {
            IqFormat::Cu8 => cu8_to_c32(&buf[..n], &mut out),
            IqFormat::Cs16 => {
                let n = n - n % 4;
                let s = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
                out.extend(buf[..n].chunks_exact(4).map(|b| C32 {
                    re: s(&b[..2]),
                    im: s(&b[2..]),
                }));
            }
        }
        Ok(Some(Block::Iq(out)))
    }
    fn describe(&self) -> String {
        format!("{} ({} S/s)", self.name, self.rate)
    }
    fn is_live(&self) -> bool {
        self.live
    }
}

fn rtltcp(addr: &str, t: &Tuning) -> Result<Cu8Reader> {
    let mut s = TcpStream::connect(addr).with_context(|| format!("connect rtl_tcp {addr}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut hdr = [0u8; 12];
    s.read_exact(&mut hdr).context("rtl_tcp header")?;
    if &hdr[0..4] != b"RTL0" {
        bail!("{addr} is not an rtl_tcp server");
    }
    let mut cmd = |c: u8, v: u32| -> Result<()> {
        let mut b = [c, 0, 0, 0, 0];
        b[1..].copy_from_slice(&v.to_be_bytes());
        s.write_all(&b).map_err(Into::into)
    };
    cmd(0x02, t.sample_rate)?;
    cmd(0x01, t.center_hz)?;
    cmd(0x05, t.ppm as u32)?;
    match t.gain_db {
        None => cmd(0x03, 0)?,
        Some(g) => {
            cmd(0x03, 1)?;
            cmd(0x04, (g * 10.0).round() as u32)?;
        }
    }
    Ok(Cu8Reader {
        reader: Box::new(BufReader::with_capacity(1 << 18, s)),
        rate: t.sample_rate as f64,
        name: format!("rtl_tcp {addr}"),
        live: true,
        _child: None,
        fmt: IqFormat::Cu8,
    })
}

/// Kills the child process when the source is dropped.
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The gain for `rtl_sdr -g`. It takes 0 as automatic gain, so 0 dB must be another number: it uses the
/// gain of the tuner that is nearest.
fn rtl_sdr_gain(db: f32) -> String {
    // (it calculates in whole tenths of a dB)
    if db.abs() < 0.1 { 0.1 } else { db }.to_string()
}

fn rtl_sdr(device: &str, t: &Tuning) -> Result<Cu8Reader> {
    use crate::rtl_device;
    let sel = rtl_device::Select::parse(device)?;
    let devs = rtl_device::list()?;
    let index = rtl_device::resolve(&sel, &devs)?;
    eprintln!("fredd: rtlsdr: {}", rtl_device::describe(&devs, index));
    let serial = devs
        .iter()
        .find(|d| d.index == index)
        .and_then(|d| d.serial.clone())
        .unwrap_or_else(|| "?".into());
    let mut cmd = Command::new("rtl_sdr");
    cmd.args(["-d", &index.to_string()]).args([
        "-f",
        &t.center_hz.to_string(),
        "-s",
        &t.sample_rate.to_string(),
        "-p",
        &t.ppm.to_string(),
    ]);
    if let Some(g) = t.gain_db {
        cmd.args(["-g", &rtl_sdr_gain(g)]);
    }
    cmd.arg("-").stdout(Stdio::piped()).stdin(Stdio::null());
    let mut child = cmd.spawn().context("start rtl_sdr (is it installed?)")?;
    let out: ChildStdout = child.stdout.take().expect("piped stdout");
    Ok(Cu8Reader {
        reader: Box::new(BufReader::with_capacity(1 << 18, out)),
        rate: t.sample_rate as f64,
        name: format!("rtl_sdr index {index} (serial {serial})"),
        live: true,
        _child: Some(ChildGuard(child)),
        fmt: IqFormat::Cu8,
    })
}

/// Detects samples lost before they reached fredd (USB buffer overruns: librtlsdr drops data
/// when its reader falls behind, and rtl_sdr does not report it). Over each second it takes the
/// smallest lag of the sample clock behind the wall clock; jitter and backlogs come and go, but
/// lost samples leave the lag higher for good.
pub struct GapDetector {
    rate: f64,
    start: Option<std::time::Instant>,
    samples: u64,
    window_end: Option<std::time::Instant>,
    window_min: f64,
    base: Option<f64>,
    windows: u32,
    /// The smallest lags of the last seconds, for `lost_s`.
    recent: std::collections::VecDeque<f64>,
    /// All the lost time, s: also losses under [`GAP_S`], such as one USB buffer (55 ms at
    /// 2.4 MS/s), which are not an overflow for `on_block`.
    pub lost_s: f64,
}

/// A lasting rise of the lag above this counts as one overflow.
const GAP_S: f64 = 0.1;
/// Lag the baseline may follow upwards per window without an overflow (clock drift).
const DRIFT_S: f64 = 1e-4;
/// Windows to see before trusting the baseline (start-up bursts).
const GAP_WARMUP: u32 = 2;
/// For `lost_s`: a change of the lag from one three-second span to the next that is not jitter.
const STEP_S: f64 = 0.02;
const STEP_WINDOWS: usize = 3;

impl GapDetector {
    pub fn new(rate: f64) -> Self {
        GapDetector {
            rate,
            start: None,
            samples: 0,
            window_end: None,
            window_min: f64::MAX,
            base: None,
            windows: 0,
            recent: Default::default(),
            lost_s: 0.0,
        }
    }

    /// Note `n` samples that arrived at `now`; returns the seconds lost if a gap was found.
    pub fn on_block(&mut self, n: usize, now: std::time::Instant) -> Option<f64> {
        let start = *self.start.get_or_insert(now);
        self.samples += n as u64;
        let lag = now.duration_since(start).as_secs_f64() - self.samples as f64 / self.rate;
        self.window_min = self.window_min.min(lag);
        let end = *self
            .window_end
            .get_or_insert(now + std::time::Duration::from_secs(1));
        if now < end {
            return None;
        }
        let m = std::mem::replace(&mut self.window_min, f64::MAX);
        self.window_end = Some(now + std::time::Duration::from_secs(1));
        self.windows += 1;
        if self.windows <= GAP_WARMUP {
            self.base = Some(self.base.map_or(m, |b: f64| b.min(m)));
            return None;
        }
        self.measure(m);
        let b = self.base.unwrap_or(m);
        if m > b + GAP_S {
            self.base = Some(m);
            return Some(m - b);
        }
        self.base = Some(if m < b { m } else { b + (m - b).min(DRIFT_S) });
        None
    }

    /// The lag of one more second, for `lost_s`. A lag that falls again was a backlog and no loss.
    fn measure(&mut self, m: f64) {
        self.recent.push_back(m);
        if self.recent.len() < 2 * STEP_WINDOWS {
            return;
        }
        let least = |v: &mut dyn Iterator<Item = &f64>| v.fold(f64::MAX, |a, b| a.min(*b));
        let before = least(&mut self.recent.iter().take(STEP_WINDOWS));
        let after = least(&mut self.recent.iter().skip(STEP_WINDOWS));
        let step = after - before;
        if step.abs() > STEP_S {
            self.lost_s = (self.lost_s + step).max(0.0);
            // the seconds after the step are the ones before the next
            self.recent.drain(..STEP_WINDOWS);
        } else {
            self.recent.pop_front();
        }
    }
}

/// Reads a live cu8 source in its own thread, so the device is drained while fredd decodes,
/// stamps each block with its arrival time and counts lost samples as overflows.
struct Threaded {
    rx: std::sync::mpsc::Receiver<Result<(Vec<C32>, std::time::SystemTime)>>,
    rate: f64,
    name: String,
    last_time: Option<std::time::SystemTime>,
    _guard: Option<ChildGuard>,
}

/// Blocks waiting in the queue: about 1.8 s at 2.4 MS/s with 64 Ki-sample blocks.
const QUEUE_BLOCKS: usize = 64;

impl Threaded {
    fn new(mut src: Cu8Reader, losses: std::sync::Arc<Losses>) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE_BLOCKS);
        let rate = src.rate;
        let name = src.name.clone();
        let guard = src._child.take();
        let mut reader = src.reader;
        std::thread::Builder::new()
            .name("fredd-reader".into())
            .spawn(move || {
                let mut gaps = GapDetector::new(rate);
                let before = (losses.lost_s().unwrap_or(0.0) * 1000.0).round() as u64;
                losses.add_ms(before, 0.0);
                let mut buf = vec![0u8; 1 << 17];
                // log the first loss, then at most one line a minute
                let (mut quiet_until, mut held, mut held_s) = (None::<std::time::Instant>, 0u32, 0.0f64);
                loop {
                    let r = read_full(&mut reader, &mut buf);
                    let (now, wall) = (std::time::Instant::now(), std::time::SystemTime::now());
                    let msg = match r {
                        Ok(n) if n >= 2 => {
                            let mut out = Vec::with_capacity(n / 2);
                            cu8_to_c32(&buf[..n], &mut out);
                            if let Some(lost) = gaps.on_block(out.len(), now) {
                                losses.overflows.fetch_add(1, Ordering::Relaxed);
                                held += 1;
                                held_s += lost;
                            }
                            losses.add_ms(before, gaps.lost_s * 1000.0);
                            if held > 0 && quiet_until.map_or(true, |t| now >= t) {
                                eprintln!("fredd: samples lost before fredd read them (USB overflow): {held} time(s), about {held_s:.2} s");
                                (held, held_s) = (0, 0.0);
                                quiet_until = Some(now + std::time::Duration::from_secs(60));
                            }
                            Ok((out, wall))
                        }
                        Ok(_) => break,
                        Err(e) => Err(e),
                    };
                    let stop = msg.is_err();
                    if tx.send(msg).is_err() || stop {
                        break;
                    }
                }
            })
            .expect("spawn reader thread");
        Threaded {
            rx,
            rate,
            name,
            last_time: None,
            _guard: guard,
        }
    }
}

impl Source for Threaded {
    fn kind(&self) -> Kind {
        Kind::Iq { rate: self.rate }
    }
    fn next_block(&mut self) -> Result<Option<Block>> {
        match self.rx.recv() {
            Ok(Ok((v, t))) => {
                self.last_time = Some(t);
                Ok(Some(Block::Iq(v)))
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Ok(None),
        }
    }
    fn describe(&self) -> String {
        format!("{} ({} S/s)", self.name, self.rate)
    }
    fn is_live(&self) -> bool {
        true
    }
    fn block_time(&self) -> Option<std::time::SystemTime> {
        self.last_time
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;

    #[test]
    fn invalid_floats_read_as_zero() {
        let v = [0.5f32, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0];
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        let mut out = Vec::new();
        SampleFormat::F32.decode(&bytes, &mut out);
        assert_eq!(out, [0.5, 0.0, 0.0, 0.0, -1.0]);
    }
}

#[cfg(test)]
mod gap_tests {
    use super::GapDetector;
    use std::time::{Duration, Instant};

    fn run(drop_at: &[usize], stall_at: Option<usize>) -> (usize, f64) {
        let (n, lost, _) = run_all(drop_at, stall_at);
        (n, lost)
    }

    /// Blocks of 65536 samples at 2.4 MS/s with jitter; `drop_at` loses blocks there. Gives the
    /// overflows, their seconds, and all lost seconds.
    fn run_all(drop_at: &[usize], stall_at: Option<usize>) -> (usize, f64, f64) {
        let rate = 2_400_000.0;
        let mut g = GapDetector::new(rate);
        let t0 = Instant::now();
        let (mut found, mut lost) = (0, 0.0);
        let per = 65_536.0 / rate;
        let mut delivered = 0usize;
        for i in 0..2000usize {
            // the block's arrival: on time plus up to 15 ms jitter
            let mut at = (i + 1) as f64 * per + ((i * 7919) % 15) as f64 * 1e-3;
            // a 0.5 s stall: blocks queue up and arrive together, none lost
            if let Some(s) = stall_at {
                if (s..s + 18).contains(&i) {
                    at = (s + 18) as f64 * per;
                }
            }
            if drop_at.contains(&i) {
                continue;
            }
            delivered += 1;
            if let Some(l) = g.on_block(65_536, t0 + Duration::from_secs_f64(at)) {
                found += 1;
                lost += l;
            }
        }
        let _ = delivered;
        (found, lost, g.lost_s)
    }

    #[test]
    fn short_losses_count_in_the_lost_time() {
        let per = 65_536.0 / 2.4e6;
        // three single blocks (82 ms together): no overflow, but time is lost
        let one: Vec<usize> = (300..1_500).step_by(400).collect();
        let (n, _, all) = run_all(&one, None);
        assert_eq!(n, 0);
        assert!((all - 3.0 * per).abs() < 0.02, "{all}");
        // a long and a short one
        let mut v: Vec<usize> = (600..610).collect();
        v.push(1_200);
        let (n, lost, all) = run_all(&v, None);
        assert_eq!(n, 1);
        assert!((all - 11.0 * per).abs() < 0.02 && all > lost, "{all}");
        // nothing lost
        assert_eq!(run_all(&[], None).2, 0.0);
        assert_eq!(run_all(&[], Some(500)).2, 0.0);
    }

    #[test]
    fn lost_time_goes_on_after_the_input_opens_again() {
        let l = super::Losses::default();
        assert_eq!(l.lost_s(), None);
        let n = l.add_ms(0, 0.0);
        assert_eq!((n, l.lost_s()), (0, Some(0.0)));
        l.add_ms(0, 54.6);
        l.add_ms(55, 27.4);
        assert_eq!(l.lost_s(), Some(0.082));
    }

    #[test]
    fn steady_stream_and_stalls_are_not_overflows() {
        assert_eq!(run(&[], None).0, 0);
        assert_eq!(run(&[], Some(500)).0, 0);
    }

    #[test]
    fn lost_blocks_are_counted_once_per_gap() {
        let (n, lost) = run(&(600..610).collect::<Vec<_>>(), None);
        assert_eq!(n, 1);
        assert!((lost - 10.0 * 65_536.0 / 2.4e6).abs() < 0.03, "{lost}");
        let (n, _) = run(&[100, 101, 102, 103, 900, 901, 902, 903, 904], None);
        assert_eq!(n, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gain_of_zero_is_not_automatic() {
        assert_eq!(rtl_sdr_gain(0.0), "0.1");
        assert_eq!(rtl_sdr_gain(0.05), "0.1");
        assert_eq!(rtl_sdr_gain(40.2), "40.2");
        assert_eq!(rtl_sdr_gain(-1.0), "-1");
    }
}
