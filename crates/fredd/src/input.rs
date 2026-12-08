//! Signal sources. Each yields blocks of audio or IQ samples.

use anyhow::{bail, Context, Result};
use fredhub_core::iq::{cu8_to_c32, C32};
use std::io::{BufReader, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::process::{Child, ChildStdout, Command, Stdio};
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

/// Parse an `--input` spec.
pub fn open(
    spec: &str,
    tuning: &Tuning,
    udp_rate: f64,
    overflows: std::sync::Arc<std::sync::atomic::AtomicU64>,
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
            // iqfile:PATH  (cu8, rate from --sample-rate)
            let f = std::fs::File::open(arg).with_context(|| format!("open {arg}"))?;
            Box::new(Cu8Reader { reader: Box::new(BufReader::new(f)), rate: tuning.sample_rate as f64, name: format!("iqfile {arg}"), live: false, _child: None })
        }
        "rtltcp" => Box::new(rtltcp(if arg.is_empty() { "127.0.0.1:1234" } else { arg }, tuning)?),
        "rtlsdr" => Box::new(rtl_sdr(arg, tuning)?),
        "soapy" => Box::new(crate::soapy::SoapySource::open(arg, tuning, overflows)?),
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
            hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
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
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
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
struct Cu8Reader {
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
        cu8_to_c32(&buf[..n], &mut out);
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
        cmd.args(["-g", &g.to_string()]);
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
    })
}
