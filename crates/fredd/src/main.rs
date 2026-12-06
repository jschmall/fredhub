//! fredd: decode railroad EOT telemetry and emit JSON lines.

mod input;
mod output;
mod soapy;

use anyhow::{Context, Result};
use clap::Parser;
use fredhub_core::iq::Channel;
use fredhub_core::{Config, Decoded, Decoder, EotFrame};
use input::{Block, Kind, Tuning};
use output::Output;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// JSON schema version of emitted messages.
const SCHEMA: u32 = 1;

#[derive(Parser, Debug)]
#[command(
    name = "fredd",
    version,
    about = "Decode railroad end-of-train (EOT) telemetry to JSON"
)]
struct Args {
    /// wav:PATH | stdin:RATE[:s16|f32] | udp:ADDR | rtltcp:HOST:PORT | rtlsdr[:DEVICE] | soapy:ARGS | iqfile:PATH (cu8)
    #[arg(short, long, env = "FREDD_INPUT", default_value = "rtlsdr:0")]
    input: String,

    /// Output(s): json:stdout | json:udp:HOST:PORT | json:tcp:HOST:PORT. Repeat or comma-separate.
    #[arg(
        short,
        long,
        env = "FREDD_OUTPUT",
        value_delimiter = ',',
        default_value = "json:stdout"
    )]
    output: Vec<String>,

    /// EOT channel frequency in Hz.
    #[arg(long, env = "FREDD_FREQ", default_value_t = 457_937_500)]
    freq: u32,

    /// SDR centre frequency in Hz (IQ inputs). Default: 200 kHz below --freq, away from the DC spike.
    #[arg(long, env = "FREDD_CENTER")]
    center: Option<u32>,

    /// SDR sample rate (IQ inputs).
    #[arg(long, env = "FREDD_SAMPLE_RATE", default_value_t = 960_000)]
    sample_rate: u32,

    /// Tuner gain in dB, or "auto".
    #[arg(long, env = "FREDD_GAIN", default_value = "auto")]
    gain: String,

    /// SoapySDR per-stage gains, e.g. "LNA=10,MIX=8,VGA=9" for an Airspy (set after --gain).
    #[arg(long, env = "FREDD_GAIN_ELEMENTS", default_value = "")]
    gain_elements: String,

    /// Frequency correction, ppm.
    #[arg(
        long,
        env = "FREDD_PPM",
        default_value_t = 0,
        allow_hyphen_values = true
    )]
    ppm: i32,

    /// Sample rate of udp: audio (rtlsdr-airband udp_stream sends 16000).
    #[arg(long, env = "FREDD_UDP_RATE", default_value_t = 16_000.0)]
    udp_rate: f64,

    /// Station name added to every message.
    #[arg(long, env = "FREDD_STATION")]
    station: Option<String>,

    /// Bit errors tolerated in the 17-bit sync word.
    #[arg(long, env = "FREDD_MAX_SYNC_ERRORS", default_value_t = 1)]
    max_sync_errors: u8,

    /// Bit errors the BCH decoder may correct (0-2). Higher finds weaker frames but admits more false ones.
    #[arg(long, env = "FREDD_MAX_BCH_ERRORS", default_value_t = 1, value_parser = clap::value_parser!(u8).range(0..=2))]
    max_bch_errors: u8,

    /// Every N seconds: print decoder statistics to stderr, write the status file and send a
    /// `"type":"stats"` message to the UDP/TCP outputs (shown in fredhub); 0 = off.
    #[arg(long, env = "FREDD_STATS_INTERVAL", default_value_t = 60)]
    stats_interval: u64,

    /// Write a small JSON status file (used by the container healthcheck).
    #[arg(long, env = "FREDD_STATUS_FILE")]
    status_file: Option<String>,
}

#[derive(Serialize)]
struct Message<'a> {
    schema: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    time: String,
    /// Seconds from the start of the input stream to the end of the frame.
    stream_offset_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<&'a str>,
    freq_hz: Option<u32>,
    level_dbfs: f32,
    bch_corrected: u8,
    sync_errors: u8,
    /// 63-bit codeword (data << 18 | check, check bits un-keyed), hex.
    raw: String,
    eot: EotFrame,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let outputs: Vec<Output> = args
        .output
        .iter()
        .map(|s| Output::parse(s.trim()))
        .collect::<Result<_>>()?;
    let tuning = Tuning {
        center_hz: args.center.unwrap_or(args.freq - 200_000),
        sample_rate: args.sample_rate,
        gain_db: match args.gain.as_str() {
            "auto" | "" => None,
            g => Some(
                g.parse()
                    .context("--gain must be a number in dB or 'auto'")?,
            ),
        },
        ppm: args.ppm,
        gain_elements: parse_gain_elements(&args.gain_elements)?,
    };
    let cfg = Config {
        max_sync_errors: args.max_sync_errors,
        max_bch_errors: args.max_bch_errors,
    };

    // SIGINT/SIGTERM end the loop, so sources (SDR streams, child processes) are closed cleanly.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let stop = stop.clone();
        ctrlc::set_handler(move || stop.store(true, Ordering::Relaxed))
            .context("signal handler")?;
    }
    let overflows = Arc::new(AtomicU64::new(0));
    let mut src = input::open(&args.input, &tuning, args.udp_rate, overflows.clone())?;
    eprintln!(
        "fredd {}: input {}",
        env!("CARGO_PKG_VERSION"),
        src.describe()
    );

    let (mut channel, audio_rate, freq_hz) = match src.kind() {
        Kind::Audio { rate } => (None, rate, None),
        Kind::Iq { rate } => {
            let offset = args.freq as f64 - tuning.center_hz as f64;
            anyhow::ensure!(
                offset.abs() < rate / 2.0 - 10_000.0,
                "channel {} Hz is outside the capture",
                args.freq
            );
            let ch = Channel::new(rate, offset, 48_000.0);
            let ar = ch.audio_rate;
            eprintln!(
                "fredd: centre {} Hz, channel {} Hz (offset {:+} Hz), audio {:.0} Hz",
                tuning.center_hz, args.freq, offset, ar
            );
            (Some(ch), ar, Some(args.freq))
        }
    };
    let mut decoder = Decoder::new(audio_rate, cfg);
    let mut audio = Vec::new();
    let mut found: Vec<Decoded> = Vec::new();
    let started = Instant::now();
    let mut reporter = Reporter {
        station: args.station.clone(),
        input: src.describe(),
        freq_hz,
        center_hz: freq_hz.map(|_| tuning.center_hz),
        audio_rate,
        started,
        last: Instant::now(),
        last_samples: 0,
        overflows,
        status_file: args.status_file.clone(),
    };
    let mut next_stats = Instant::now() + Duration::from_secs(args.stats_interval.max(1));

    while let Some(block) = src.next_block()? {
        if stop.load(Ordering::Relaxed) {
            eprintln!("fredd: stopping");
            reporter.report(&decoder, None, false);
            return Ok(());
        }
        let samples: &[f32] = match block {
            Block::Audio(a) => {
                audio = a;
                &audio
            }
            Block::Iq(iq) => {
                audio.clear();
                channel
                    .as_mut()
                    .expect("IQ source has a channel")
                    .process(&iq, &mut audio);
                &audio
            }
        };
        decoder.process(samples, &mut found);
        for d in found.drain(..) {
            let msg = Message {
                schema: SCHEMA,
                kind: "eot",
                time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                stream_offset_s: (d.end_sample as f64 / audio_rate * 1000.0).round() / 1000.0,
                station: args.station.as_deref(),
                freq_hz,
                level_dbfs: (d.level_dbfs * 10.0).round() / 10.0,
                bch_corrected: d.bch_corrected,
                sync_errors: d.sync_errors,
                raw: format!("{:016x}", d.codeword),
                eot: d.frame,
            };
            let line = serde_json::to_string(&msg)?;
            for o in &outputs {
                o.send(&line);
            }
        }
        if args.stats_interval > 0 && Instant::now() >= next_stats {
            next_stats += Duration::from_secs(args.stats_interval);
            let power = channel.as_mut().and_then(|c| c.take_power());
            let line = reporter.report(&decoder, power, true);
            for o in outputs.iter().filter(|o| o.is_network()) {
                o.send(&line);
            }
        }
    }
    reporter.report(&decoder, None, false);
    anyhow::ensure!(!src.is_live(), "input {} ended", src.describe());
    Ok(())
}

fn parse_gain_elements(spec: &str) -> Result<Vec<(String, f64)>> {
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv
                .split_once('=')
                .with_context(|| format!("gain element '{kv}' must be NAME=dB"))?;
            Ok((
                k.trim().to_string(),
                v.trim()
                    .parse()
                    .with_context(|| format!("gain element '{kv}'"))?,
            ))
        })
        .collect()
}

struct Reporter {
    station: Option<String>,
    input: String,
    freq_hz: Option<u32>,
    center_hz: Option<u32>,
    audio_rate: f64,
    started: Instant,
    last: Instant,
    last_samples: u64,
    overflows: Arc<AtomicU64>,
    status_file: Option<String>,
}

impl Reporter {
    /// Log stats to stderr, optionally refresh the status file; returns the JSON stats message.
    fn report(
        &mut self,
        dec: &Decoder,
        power: Option<fredhub_core::iq::PowerStats>,
        write_status: bool,
    ) -> String {
        let s = dec.stats();
        let now = Instant::now();
        let interval = now.duration_since(self.last).as_secs_f64().max(1e-3);
        // Seconds of signal per wall-clock second in this interval: ~1.0 for a healthy live SDR.
        let realtime = (s.samples - self.last_samples) as f64 / self.audio_rate / interval;
        self.last = now;
        self.last_samples = s.samples;
        let r1 = |v: f32| (v as f64 * 10.0).round() / 10.0;
        let msg = serde_json::json!({
            "schema": SCHEMA,
            "type": "stats",
            "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "station": self.station,
            "input": self.input,
            "freq_hz": self.freq_hz,
            "center_hz": self.center_hz,
            "uptime_s": self.started.elapsed().as_secs(),
            "interval_s": (interval * 10.0).round() / 10.0,
            "audio_s": (s.samples as f64 / self.audio_rate).round(),
            "realtime": (realtime * 1000.0).round() / 1000.0,
            "bits": s.bits, "syncs": s.syncs, "frames": s.frames,
            "bch_corrected": s.bch_corrected, "bch_failed": s.bch_failed,
            "overflows": self.overflows.load(Ordering::Relaxed),
            "power_mean_dbfs": power.map(|p| r1(p.mean_dbfs)),
            "power_peak_dbfs": power.map(|p| r1(p.peak_dbfs)),
        });
        let line = msg.to_string();
        eprintln!("fredd stats: {line}");
        if let (true, Some(path)) = (write_status, &self.status_file) {
            let tmp = format!("{path}.tmp");
            if std::fs::write(&tmp, &line)
                .and_then(|_| std::fs::rename(&tmp, path))
                .is_err()
            {
                eprintln!("fredd: cannot write status file {path}");
            }
        }
        line
    }
}
