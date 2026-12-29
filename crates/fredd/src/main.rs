//! fredd: decode railroad EOT/HOT/DPU telemetry and emit JSON lines.

mod announced;
mod center;
mod dedupe;
mod input;
mod itc;
mod output;
mod record;
mod rtl_device;
mod soapy;
mod watchdog;
mod web;

use anyhow::{Context, Result};
use clap::Parser;
use fredhub_core::iq::{Back, Front, C32, HZ_PER_UNIT};
use fredhub_core::{
    Config, Decoded, Decoder, DpuDecoded, DpuDecoder, DpuFrame, EotFrame, Frame, HotFrame,
    Protocol, Stats,
};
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
    about = "Decode railroad end-of-train (EOT), head-of-train (HOT) and distributed power (DPU) telemetry to JSON"
)]
struct Args {
    /// wav:PATH | stdin:RATE[:s16|f32] | udp:ADDR | rtltcp:HOST:PORT | rtlsdr[:SERIAL|:serial=S|:index=N]
    /// | soapy:ARGS | iqfile:PATH[:cu8|cs16] (default cu8). rtlsdr:VALUE matches the serial number exactly (never an index).
    #[arg(short, long, env = "FREDD_INPUT", default_value = "rtlsdr:index=0")]
    input: String,

    /// Output(s): json:stdout | json:udp:HOST:PORT | json:tcp:HOST:PORT | mqtt:HOST[:PORT].
    /// Repeat or comma-separate.
    #[arg(
        short,
        long,
        env = "FREDD_OUTPUT",
        value_delimiter = ',',
        default_value = "json:stdout"
    )]
    output: Vec<String>,

    #[command(flatten)]
    mqtt: output::MqttOptions,

    /// Address of a small web port, for example 0.0.0.0:8081: /metrics (Prometheus), /healthz and
    /// /api/messages (the latest messages as JSON). No login. Empty = off. With it, --output may be empty.
    #[arg(long, env = "FREDD_HTTP", default_value = "")]
    http: String,

    /// Protocols to decode: eot, hot, or both ("eot,hot"). May be empty when --dpu or
    /// --probe is set (a dongle that only listens to those channels). "itc" (220 MHz PTC radio)
    /// stands alone: one wideband IQ input, the channels of --itc-channels.
    #[arg(
        long,
        env = "FREDD_PROTOCOLS",
        value_delimiter = ',',
        default_value = "eot"
    )]
    protocols: Vec<String>,

    /// Distributed power (DPU) channels to decode (Hz, comma-separated): 452925000, 452950000,
    /// 457925000, 457950000. For an audio input give the one channel it carries. Empty = no DPU.
    #[arg(long, env = "FREDD_DPU", value_delimiter = ',')]
    dpu: Vec<String>,

    /// Extra channels to survey for unknown traffic (Hz, comma-separated).
    /// Frames found there with EOT or HOT framing (also with mark/space swapped) are sent as
    /// `"type":"probe"`; with --record-dir their transmissions are recorded. IQ inputs only.
    /// Empty = no probes. A channel also in --dpu is decoded as DPU instead.
    #[arg(long, env = "FREDD_PROBE", value_delimiter = ',')]
    probe: Vec<String>,

    /// ITC channels to decode (Hz, comma-separated). All must lie in the capture.
    #[arg(
        long,
        env = "FREDD_ITC_CHANNELS",
        value_delimiter = ',',
        default_value = itc::DEFAULT_CHANNELS
    )]
    itc_channels: Vec<String>,

    /// ITC: decode a channel only while its power is over the noise floor (10 dB to open, with
    /// 0.3 s preroll and 0.5 s hang). Saves CPU on quiet channels; false decodes every sample.
    #[arg(long, env = "FREDD_ITC_GATE", default_value = "true", value_parser = parse_bool, action = clap::ArgAction::Set)]
    itc_gate: bool,

    /// ITC: also decode the channels that base stations name in their beacons, when they are
    /// inside the capture (the SDR is not tuned again). At most 16 channels are added.
    #[arg(long, env = "FREDD_ITC_ADD_CHANNELS", default_value = "false", value_parser = parse_bool, action = clap::ArgAction::Set)]
    itc_add_channels: bool,

    /// EOT channel frequency in Hz.
    #[arg(long, env = "FREDD_FREQ", default_value_t = 457_937_500)]
    freq: u32,

    /// HOT channel frequency in Hz (IQ inputs).
    #[arg(long, env = "FREDD_HOT_FREQ", default_value_t = 452_937_500)]
    hot_freq: u32,

    /// SDR center frequency in Hz (IQ inputs). Automatic by default, chosen so that every enabled
    /// channel is received; set it only if you know what you are doing. The automatic value is
    /// 200 kHz below the channel, midway between EOT and HOT with both (needs ~6 MS/s), and
    /// 221056250 for ITC; another one if a channel would be missed there.
    #[arg(long, env = "FREDD_CENTER")]
    center: Option<u32>,

    /// SDR sample rate (IQ inputs). Default 960000; for ITC 2400000 (a multiple of 48000).
    #[arg(long, env = "FREDD_SAMPLE_RATE")]
    sample_rate: Option<u32>,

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

    /// Bit errors the EOT BCH decoder may correct (0-2). Higher finds weaker frames but admits more false ones.
    #[arg(long, env = "FREDD_MAX_BCH_ERRORS", default_value_t = 1, value_parser = clap::value_parser!(u8).range(0..=2))]
    max_bch_errors: u8,

    /// Bit errors the HOT BCH(63,30) decoder may correct (0-3).
    #[arg(long, env = "FREDD_HOT_MAX_BCH_ERRORS", default_value_t = 3, value_parser = clap::value_parser!(u8).range(0..=3))]
    hot_max_bch_errors: u8,

    /// Every N seconds: print decoder statistics to stderr, write the status file and send a
    /// `"type":"stats"` message to all outputs but stdout (shown in fredhub); 0 = off.
    #[arg(long, env = "FREDD_STATS_INTERVAL", default_value_t = 60)]
    stats_interval: u64,

    /// IQ inputs: save each transmission heard on a channel as a WAV file (demodulated audio) in this directory.
    #[arg(long, env = "FREDD_RECORD_DIR")]
    record_dir: Option<std::path::PathBuf>,

    /// Record only these channels (comma-separated names or prefixes: eot, hot, dpu,
    /// probe, probe-457925000); empty = all channels.
    #[arg(long, env = "FREDD_RECORD_CHANNELS", value_delimiter = ',')]
    record_channels: Vec<String>,

    /// Carrier level over the noise floor that starts a recording, dB.
    #[arg(long, env = "FREDD_RECORD_THRESHOLD", default_value_t = 10.0)]
    record_threshold: f32,

    /// Keep this many recordings per channel; older ones are deleted (also those of earlier runs).
    #[arg(long, env = "FREDD_RECORD_MAX", default_value_t = 200)]
    record_max: u32,

    /// Write a small JSON status file (used by the container healthcheck).
    #[arg(long, env = "FREDD_STATUS_FILE")]
    status_file: Option<String>,

    /// false: don't open the input; only send `"enabled":false` stats and keep the status file
    /// fresh (a dongle switched off in compose stays healthy and shows as disabled in fredhub).
    #[arg(long, env = "FREDD_ENABLED", default_value = "true", value_parser = parse_bool, action = clap::ArgAction::Set)]
    enabled: bool,

    /// Name of this fredd (dongle role, e.g. eot, hot-dpu), added to every message. Tells
    /// several fredd of one station apart in fredhub.
    #[arg(long, env = "FREDD_NAME")]
    name: Option<String>,

    /// Exit (code 3) when the decode loop makes no progress for this many seconds, e.g. a
    /// SoapySDR call that never returns; the start script of the container then starts fredd
    /// again. 0 = off. Live inputs only.
    #[arg(long, env = "FREDD_WATCHDOG_S", default_value_t = 30)]
    watchdog_s: u64,
}

/// Reopen attempts without samples in between before fredd gives up and exits.
const MAX_RECONNECT_ATTEMPTS: u32 = 10;

/// Wait before reconnect attempt `n` (1-based): 5, 10, 20, 40, 60, 60 ... s.
fn reconnect_backoff_s(n: u32) -> u64 {
    (5u64 << n.saturating_sub(1).min(4)).min(60)
}

fn parse_bool(s: &str) -> std::result::Result<bool, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Ok(true),
        "false" | "0" | "off" | "no" => Ok(false),
        _ => Err(format!(
            "'{s}' is not a boolean (true/false, 1/0, on/off, yes/no)"
        )),
    }
}

#[derive(Serialize)]
struct DpuMessage {
    schema: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    time: String,
    /// Seconds from the start of the input stream to the end of the message.
    stream_offset_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    freq_hz: Option<u32>,
    level_dbfs: f32,
    /// As in [`Message`], measured over the message itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    rf_dbfs: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    freq_offset_hz: Option<f32>,
    /// Words repaired to make the checksums pass (0 = received clean).
    corrected: u8,
    /// The whole message, hex.
    raw: String,
    dpu: DpuFrame,
}

fn round1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

impl DpuMessage {
    fn new(d: &DpuDecoded, args: &Args, freq_hz: Option<u32>, rate: f64, iq: bool) -> Self {
        DpuMessage {
            schema: SCHEMA,
            kind: "dpu",
            time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            stream_offset_s: (d.end_sample as f64 / rate * 1000.0).round() / 1000.0,
            station: args.station.clone(),
            name: args.name.clone(),
            freq_hz,
            level_dbfs: round1(d.level_dbfs),
            rf_dbfs: d.rf_dbfs.map(round1),
            freq_offset_hz: iq.then(|| round1(d.audio_mean * HZ_PER_UNIT as f32)),
            corrected: d.corrected,
            raw: fredhub_core::dpu::hex(&d.bytes),
            dpu: d.frame.clone(),
        }
    }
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
    /// FREDD_NAME, when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    freq_hz: Option<u32>,
    level_dbfs: f32,
    /// RF channel power over the frame, dBFS (IQ inputs only). Falls with distance, unlike
    /// `level_dbfs` (the demodulated audio level), which is nearly constant for FM.
    #[serde(skip_serializing_if = "Option::is_none")]
    rf_dbfs: Option<f32>,
    /// Carrier frequency minus the channel frequency, Hz (IQ inputs only): SDR and
    /// transmitter frequency error plus Doppler shift.
    #[serde(skip_serializing_if = "Option::is_none")]
    freq_offset_hz: Option<f32>,
    /// EOT (IQ inputs only): how even the carrier was, 0 to 1. Low when reflections disturbed the
    /// frame; `freq_offset_hz` is then not reliable.
    #[serde(skip_serializing_if = "Option::is_none")]
    freq_quality: Option<f32>,
    bch_corrected: u8,
    sync_errors: u8,
    /// Probe channels: the framing that matched ("eot" or "hot").
    #[serde(skip_serializing_if = "Option::is_none")]
    probe_as: Option<&'static str>,
    /// Probe channels: the frame was found with complemented bits (mark/space tones swapped).
    #[serde(skip_serializing_if = "Option::is_none")]
    inverted: Option<bool>,
    /// 63-bit codeword (data << check_bits | check; EOT check bits un-keyed), hex.
    raw: String,
    /// EOT: a repeater sent this copy (true) or the train itself (false); absent when not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    repeater: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    eot: Option<EotFrame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hot: Option<HotFrame>,
}

/// A frame decoder of a channel.
struct FrameDecoder {
    dec: Decoder,
    /// It complements the bits (mark/space swapped).
    inverted: bool,
    /// RF level of the frame that waits for the bit after it, taken when the frame ended.
    pending_rf: Option<f32>,
}

/// A decoded frame with what the channel knows about it.
struct Found {
    d: Decoded,
    inverted: bool,
    rf_dbfs: Option<f32>,
}

impl FrameDecoder {
    fn new(dec: Decoder, inverted: bool) -> Self {
        FrameDecoder {
            dec: dec.invert_bits(inverted),
            inverted,
            pending_rf: None,
        }
    }

    /// Decode `samples` (`None`: the end of the input). `rf_dbfs`: the RF level now.
    fn decode(&mut self, samples: Option<&[f32]>, rf_dbfs: Option<f32>, found: &mut Vec<Found>) {
        let mut out = Vec::new();
        let mut waited = self.dec.has_pending();
        match samples {
            Some(s) => self.dec.process(s, &mut out),
            None => self.dec.finish(&mut out),
        }
        for d in out {
            // the frame that waited comes first
            let waited = std::mem::take(&mut waited);
            found.push(Found {
                d,
                inverted: self.inverted,
                rf_dbfs: if waited { self.pending_rf } else { rf_dbfs },
            });
        }
        // `waited` still set: too few samples for one bit, the same frame waits on
        if self.dec.has_pending() && !waited {
            self.pending_rf = rf_dbfs;
        }
    }
}

/// One demodulated channel (or the whole audio input) and its decoders.
struct Chan {
    /// IQ inputs: index of the shared first stage in `fronts`, and this channel's second stage.
    back: Option<(usize, Back)>,
    decoders: Vec<FrameDecoder>,
    dpu: Option<DpuDecoder>,
    probe: bool,
    audio_rate: f64,
    freq_hz: Option<u32>,
    reporter: Reporter,
    recorder: Option<record::Recorder>,
}

fn add_stats(a: Stats, b: Stats) -> Stats {
    Stats {
        samples: a.samples.max(b.samples),
        bits: a.bits + b.bits,
        syncs: a.syncs + b.syncs,
        frames: a.frames + b.frames,
        hot_frames: a.hot_frames + b.hot_frames,
        bch_corrected: a.bch_corrected + b.bch_corrected,
        bch_failed: a.bch_failed + b.bch_failed,
    }
}

impl Chan {
    fn stats(&self) -> Stats {
        self.decoders
            .iter()
            .map(|d| d.dec.stats())
            .chain(self.dpu.as_ref().map(|d| d.stats()))
            .reduce(add_stats)
            .unwrap_or_default()
    }

    /// Decode `samples` (`None`: the end of the input) and send the EOT and HOT frames.
    fn send_frames(
        &mut self,
        samples: Option<&[f32]>,
        args: &Args,
        outputs: &[Output],
    ) -> Result<()> {
        let rf_dbfs = self.back.as_ref().map(|(_, b)| b.power_frame_dbfs());
        let mut found = Vec::new();
        for dec in &mut self.decoders {
            dec.decode(samples, rf_dbfs, &mut found);
        }
        for Found {
            d,
            inverted,
            rf_dbfs,
        } in found
        {
            let proto = proto_name(d.frame.protocol());
            let (eot, hot) = match d.frame {
                Frame::Eot(f) => (Some(f), None),
                Frame::Hot(f) => (None, Some(f)),
            };
            let msg = Message {
                schema: SCHEMA,
                kind: if self.probe { "probe" } else { proto },
                time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                stream_offset_s: (d.end_sample as f64 / self.audio_rate * 1000.0).round() / 1000.0,
                station: args.station.as_deref(),
                name: args.name.as_deref(),
                freq_hz: self.freq_hz,
                level_dbfs: round1(d.level_dbfs),
                rf_dbfs: rf_dbfs.map(round1),
                freq_offset_hz: self.back.is_some().then(|| round1(d.offset_hz)),
                freq_quality: d
                    .carrier_quality
                    .filter(|_| self.back.is_some())
                    .map(|q| (q * 100.0).round() / 100.0),
                bch_corrected: d.bch_corrected,
                sync_errors: d.sync_errors,
                probe_as: self.probe.then_some(proto),
                inverted: self.probe.then_some(inverted),
                raw: format!("{:016x}", d.codeword),
                repeater: d.repeater,
                eot,
                hot,
            };
            let line = serde_json::to_string(&msg)?;
            for o in outputs {
                o.send(&line);
            }
        }
        Ok(())
    }

    /// Seconds of signal processed.
    fn stream_s(&self) -> f64 {
        self.stats().samples as f64 / self.audio_rate
    }
}

/// Move the messages a DPU channel just decoded to the dedupe stage.
fn hold_dpu(
    held: &mut dedupe::Dedupe<DpuMessage>,
    found: &mut Vec<DpuDecoded>,
    channel: usize,
    c: &Chan,
    args: &Args,
    dpu_freqs: &[u32],
) {
    for d in found.drain(..) {
        // an audio input carries the one channel given in --dpu
        let freq = c.freq_hz.or(dpu_freqs.first().copied());
        held.push(dedupe::Held {
            at_s: d.end_sample as f64 / c.audio_rate,
            channel,
            strength: d.rf_dbfs.unwrap_or(d.level_dbfs),
            item: DpuMessage::new(&d, args, freq, c.audio_rate, c.back.is_some()),
            bytes: d.bytes,
        });
    }
}

fn send_dpu(outputs: &[Output], messages: Vec<DpuMessage>) -> Result<()> {
    for m in messages {
        let line = serde_json::to_string(&m)?;
        for o in outputs {
            o.send(&line);
        }
    }
    Ok(())
}

/// Comma-separated frequencies in Hz, without repeats.
fn parse_freqs(what: &str, list: &[String]) -> Result<Vec<u32>> {
    let mut out = Vec::new();
    for s in list.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let f = s
            .parse()
            .with_context(|| format!("{what} '{s}' must be a frequency in Hz"))?;
        if !out.contains(&f) {
            out.push(f);
        }
    }
    Ok(out)
}

/// True when the protocol list asks for ITC, which must stand alone.
fn wants_itc(list: &[String], has_others: bool) -> Result<bool> {
    let names: Vec<String> = list
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if !names.iter().any(|p| p == "itc") {
        return Ok(false);
    }
    anyhow::ensure!(
        names.iter().all(|p| p == "itc") && !has_others,
        "itc is decoded by a fredd of its own (one wideband RTL): no eot, hot, --dpu or --probe with it"
    );
    Ok(true)
}

/// Protocols to decode; an empty list is allowed only for a fredd with DPU or probe channels.
fn parse_protocols(list: &[String], has_others: bool) -> Result<Vec<Protocol>> {
    let mut out = Vec::new();
    for p in list
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        let p = match p.as_str() {
            "eot" => Protocol::Eot,
            "hot" => Protocol::Hot,
            _ => anyhow::bail!("unknown protocol '{p}' (eot, hot, itc)"),
        };
        if !out.contains(&p) {
            out.push(p);
        }
    }
    anyhow::ensure!(
        !out.is_empty() || has_others,
        "no protocol selected (set FREDD_PROTOCOLS, FREDD_DPU or FREDD_PROBE)"
    );
    Ok(out)
}

/// SDR sample rate when FREDD_SAMPLE_RATE is not set.
fn default_rate(itc: bool) -> u32 {
    if itc {
        itc::DEFAULT_RATE
    } else {
        960_000
    }
}

fn proto_name(p: Protocol) -> &'static str {
    match p {
        Protocol::Eot => "eot",
        Protocol::Hot => "hot",
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let http = args.http.trim();
    let http_on = !http.is_empty();
    let mut outputs: Vec<Output> = args
        .output
        .iter()
        .map(|s| s.trim())
        // the web port alone is enough
        .filter(|s| !(s.is_empty() && http_on))
        .map(|s| Output::parse(s, &args.mqtt))
        .collect::<Result<_>>()?;
    // SIGINT/SIGTERM end the loop, so sources (SDR streams, child processes) are closed cleanly.
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let stop = stop.clone();
        ctrlc::set_handler(move || stop.store(true, Ordering::Relaxed))
            .context("signal handler")?;
    }
    let hb = watchdog::Heartbeat::new();
    // files and stdin have no SDR call that can hang (stdin may legitimately wait)
    let may_wait = args.input.starts_with("wav:") || args.input.starts_with("stdin:");
    let web = if http_on {
        let web = web::Web::new(
            hb.clone(),
            may_wait,
            args.station.clone(),
            args.name.clone(),
        );
        eprintln!("fredd: web port {}", web.listen(http)?);
        outputs.push(Output::Web(web.clone()));
        Some(web)
    } else {
        None
    };
    let set_state = |s: web::State| {
        if let Some(w) = &web {
            w.set_state(s);
        }
    };
    // A disabled fredd checks nothing else: its compose entry may name a protocol (itc)
    // that this version cannot decode yet.
    if !args.enabled {
        set_state(web::State::Disabled);
        return run_disabled(&args, &outputs, &stop);
    }
    let dpu = parse_freqs("--dpu", &args.dpu)?;
    let mut probes = parse_freqs("--probe", &args.probe)?;
    probes.retain(|f| !dpu.contains(f));
    let has_others = !(probes.is_empty() && dpu.is_empty());
    let itc_on = wants_itc(&args.protocols, has_others)?;
    let itc_channels = parse_freqs("--itc-channels", &args.itc_channels)?;
    anyhow::ensure!(
        !itc_on || !itc_channels.is_empty(),
        "no ITC channel (set FREDD_ITC_CHANNELS)"
    );
    let protocols = if itc_on {
        Vec::new()
    } else {
        parse_protocols(&args.protocols, has_others)?
    };
    let freq_of = |p: Protocol| match p {
        Protocol::Eot => args.freq,
        Protocol::Hot => args.hot_freq,
    };
    let enabled = |p: Protocol| protocols.contains(&p).then(|| freq_of(p));
    let channels = center::Channels {
        eot: enabled(Protocol::Eot),
        hot: enabled(Protocol::Hot),
        extra: dpu.iter().chain(&probes).copied().collect(),
        itc: if itc_on {
            itc_channels.clone()
        } else {
            Vec::new()
        },
    };
    let sample_rate = args.sample_rate.unwrap_or(default_rate(itc_on));
    let tuning = Tuning {
        center_hz: args
            .center
            .unwrap_or_else(|| channels.auto_center(sample_rate as f64)),
        sample_rate,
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
        hot_max_bch_errors: args.hot_max_bch_errors,
        ..Config::default()
    };

    let losses = Arc::new(input::Losses::default());
    let reconnects = Arc::new(AtomicU64::new(0));
    if !may_wait {
        watchdog::spawn(
            hb.clone(),
            Duration::from_secs(args.watchdog_s),
            stop.clone(),
        );
    }
    if let Some(d) = &args.record_dir {
        std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
    }
    let mut src = input::open(&args.input, &tuning, args.udp_rate, losses.clone())?;
    eprintln!(
        "fredd {}: input {}",
        env!("CARGO_PKG_VERSION"),
        src.describe()
    );

    if let (None, Kind::Iq { rate }) = (args.center, src.kind()) {
        channels
            .check(tuning.center_hz, rate)
            .map_err(anyhow::Error::msg)?;
    }

    let started = Instant::now();
    let input_name = src.describe();
    let mk_reporter = |name: &str, freq_hz: Option<u32>, audio_rate: f64, first: bool| Reporter {
        station: args.station.clone(),
        name: args.name.clone(),
        channel: name.to_string(),
        input: input_name.clone(),
        freq_hz,
        center_hz: freq_hz.map(|_| tuning.center_hz),
        // the SDR settings, for the hub's Decoders page (IQ inputs only)
        radio: freq_hz.map(|_| {
            serde_json::json!({
                "sample_rate": tuning.sample_rate, "gain_db": tuning.gain_db, "ppm": tuning.ppm,
            })
        }),
        cpu: CpuMeter::new(),
        audio_rate,
        started,
        last: Instant::now(),
        last_samples: 0,
        losses: losses.clone(),
        reconnects: reconnects.clone(),
        // one status file per process: written by the first channel
        status_file: if first {
            args.status_file.clone()
        } else {
            None
        },
    };
    let mut fronts: Vec<(Front, Vec<C32>)> = Vec::new();
    let mut itc_run: Option<(itc::ItcRun, Reporter)> = None;
    let mut chans: Vec<Chan> = match src.kind() {
        Kind::Audio { .. } if itc_on => {
            anyhow::bail!("ITC needs an IQ input (rtlsdr, rtltcp, soapy, iqfile)")
        }
        Kind::Iq { rate } if itc_on => {
            let run = itc::ItcRun::new(
                rate,
                tuning.center_hz,
                &itc_channels,
                args.itc_gate,
                args.itc_add_channels,
                args.station.clone(),
                args.name.clone(),
                SCHEMA,
            )?;
            eprintln!(
                "fredd: ITC: centre {} Hz, {} S/s, {} channels ({}), gate {}",
                tuning.center_hz,
                rate,
                itc_channels.len(),
                itc_channels
                    .iter()
                    .map(|f| format!("{:.4}", *f as f64 / 1e6))
                    .collect::<Vec<_>>()
                    .join(" "),
                if args.itc_gate { "on" } else { "off" }
            );
            // realtime and audio_s count input samples
            let mut rep = mk_reporter("itc", None, rate, true);
            rep.center_hz = Some(tuning.center_hz);
            itc_run = Some((run, rep));
            Vec::new()
        }
        Kind::Audio { rate } => {
            anyhow::ensure!(
                !(protocols.is_empty() && dpu.is_empty()),
                "a probe-only fredd needs an IQ input (--probe works on IQ inputs only)"
            );
            if !probes.is_empty() {
                eprintln!("fredd: --probe needs an IQ input; ignored");
            }
            let name = protocols
                .iter()
                .map(|&p| proto_name(p))
                .chain((!dpu.is_empty()).then_some("dpu"))
                .collect::<Vec<_>>()
                .join("+");
            vec![Chan {
                reporter: mk_reporter(&name, None, rate, true),
                back: None,
                decoders: if protocols.is_empty() {
                    Vec::new()
                } else {
                    vec![FrameDecoder::new(
                        Decoder::with_protocols(rate, cfg, &protocols),
                        false,
                    )]
                },
                dpu: (!dpu.is_empty()).then(|| DpuDecoder::new(rate)),
                probe: false,
                audio_rate: rate,
                freq_hz: None,
                recorder: None,
            }]
        }
        Kind::Iq { rate } => {
            let in_capture = |what: &str, freq: u32| -> Result<f64> {
                let offset = freq as f64 - tuning.center_hz as f64;
                anyhow::ensure!(
                    offset.abs() < rate / 2.0 - 10_000.0,
                    "{what} channel {freq} Hz is outside the capture ({} Hz +- {:.0} Hz); raise --sample-rate or set --center",
                    tuning.center_hz,
                    rate / 2.0
                );
                Ok(offset)
            };
            let wanted = |name: &str| {
                let list: Vec<&str> = args
                    .record_channels
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                list.is_empty() || list.iter().any(|p| name.starts_with(p))
            };
            let recorder = |name: String, ar: f64| {
                args.record_dir.as_ref().filter(|_| wanted(&name)).map(|d| {
                    record::Recorder::new(
                        d.clone(),
                        name,
                        ar,
                        args.record_threshold,
                        args.record_max,
                    )
                })
            };
            let mut v = Vec::new();
            for (i, &p) in protocols.iter().enumerate() {
                let freq = freq_of(p);
                let offset = in_capture(proto_name(p), freq)?;
                let front = Front::new(rate, offset);
                let back = Back::new(front.mid_rate, 0.0, 48_000.0);
                fronts.push((front, Vec::new()));
                let ar = back.audio_rate;
                eprintln!(
                    "fredd: centre {} Hz, {} channel {} Hz (offset {:+} Hz), audio {:.0} Hz",
                    tuning.center_hz,
                    proto_name(p),
                    freq,
                    offset,
                    ar
                );
                v.push(Chan {
                    reporter: mk_reporter(proto_name(p), Some(freq), ar, i == 0),
                    back: Some((fronts.len() - 1, back)),
                    decoders: vec![FrameDecoder::new(
                        Decoder::with_protocols(ar, cfg, &[p]),
                        false,
                    )],
                    dpu: None,
                    probe: false,
                    audio_rate: ar,
                    freq_hz: Some(freq),
                    recorder: recorder(format!("{}-{}", proto_name(p), freq), ar),
                });
            }
            let extra = dpu.iter().map(|&f| ("dpu", f));
            for (what, freq) in extra.chain(probes.iter().map(|&f| ("probe", f))) {
                let offset = in_capture(what, freq)?;
                // take it from a nearby channel's first stage if possible (cheap), else add one
                let near = fronts
                    .iter()
                    .enumerate()
                    .filter(|(_, (f, _))| (offset - f.offset_hz).abs() <= f.reach_hz())
                    .min_by(|a, b| {
                        let da = (offset - a.1 .0.offset_hz).abs();
                        let db = (offset - b.1 .0.offset_hz).abs();
                        da.total_cmp(&db)
                    })
                    .map(|(i, _)| i);
                let fi = match near {
                    Some(i) => i,
                    None => {
                        fronts.push((Front::new(rate, offset), Vec::new()));
                        fronts.len() - 1
                    }
                };
                let front = &fronts[fi].0;
                let back = Back::new(front.mid_rate, offset - front.offset_hz, 48_000.0);
                let ar = back.audio_rate;
                eprintln!(
                    "fredd: {what} channel {} Hz (offset {:+} Hz, {}), audio {:.0} Hz",
                    freq,
                    offset,
                    if near.is_some() {
                        "shared first stage"
                    } else {
                        "own first stage"
                    },
                    ar
                );
                let both = [Protocol::Eot, Protocol::Hot];
                let is_dpu = what == "dpu";
                let name = format!("{what}-{freq}");
                v.push(Chan {
                    reporter: mk_reporter(&name, Some(freq), ar, v.is_empty()),
                    back: Some((fi, back)),
                    dpu: is_dpu.then(|| DpuDecoder::new(ar)),
                    decoders: if is_dpu {
                        Vec::new()
                    } else {
                        vec![
                            FrameDecoder::new(Decoder::with_protocols(ar, cfg, &both), false),
                            FrameDecoder::new(Decoder::with_protocols(ar, cfg, &both), true),
                        ]
                    },
                    probe: !is_dpu,
                    audio_rate: ar,
                    freq_hz: Some(freq),
                    recorder: recorder(name, ar),
                });
            }
            v
        }
    };
    let (mut audio, mut power) = (Vec::new(), Vec::new());
    let mut found_dpu: Vec<DpuDecoded> = Vec::new();
    let mut held = dedupe::Dedupe::new(chans.iter().filter(|c| c.dpu.is_some()).count());
    let mut next_stats = Instant::now() + Duration::from_secs(args.stats_interval.max(1));

    // Reconnect attempts since samples last arrived (reset by samples).
    let mut attempts = 0u32;
    loop {
        hb.beat();
        let block = match src.next_block() {
            Ok(Some(b)) => b,
            Ok(None) => break,
            Err(e) if e.downcast_ref::<soapy::Stalled>().is_some() => {
                // Close the handle and reopen in-process with the same args, waiting longer each
                // time (a quick close/reopen can find a SoapyRemote server still restarting).
                eprintln!("fredd: {e}; closing the device");
                set_state(web::State::Reconnecting);
                drop(src);
                hb.beat();
                loop {
                    attempts += 1;
                    if attempts > MAX_RECONNECT_ATTEMPTS {
                        eprintln!(
                            "fredd: no samples after {MAX_RECONNECT_ATTEMPTS} reconnect attempts; exiting"
                        );
                        std::process::exit(1);
                    }
                    let wait = reconnect_backoff_s(attempts);
                    eprintln!(
                        "fredd: reconnect attempt {attempts}/{MAX_RECONNECT_ATTEMPTS}: reopening {} in {wait} s",
                        args.input
                    );
                    let until = Instant::now() + Duration::from_secs(wait);
                    while Instant::now() < until {
                        hb.beat();
                        if stop.load(Ordering::Relaxed) {
                            eprintln!("fredd: stopping");
                            return Ok(());
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    hb.beat();
                    match input::open(&args.input, &tuning, args.udp_rate, losses.clone()) {
                        Ok(s) => {
                            src = s;
                            break;
                        }
                        Err(e) => eprintln!("fredd: reopen failed: {e:#}"),
                    }
                }
                reconnects.fetch_add(1, Ordering::Relaxed);
                eprintln!("fredd: reconnected {} (attempt {attempts})", src.describe());
                continue;
            }
            Err(e) => return Err(e),
        };
        if matches!(&block, Block::Iq(v) if !v.is_empty())
            || matches!(&block, Block::Audio(a) if !a.is_empty())
        {
            attempts = 0;
        }
        // an SDR always sends samples, but a source of audio can be silent
        if attempts == 0 && !matches!(&block, Block::Iq(v) if v.is_empty()) {
            set_state(web::State::Ok);
        }
        if stop.load(Ordering::Relaxed) {
            eprintln!("fredd: stopping");
            for c in &mut chans {
                let s = c.stats();
                c.reporter.report(s, None, false, None);
            }
            if let Some((run, rep)) = &mut itc_run {
                rep.report(run.core_stats(), None, false, Some(run.stats_extra()));
            }
            return Ok(());
        }
        if let (Some((run, _)), Block::Iq(iq)) = (&mut itc_run, &block) {
            let t = src.block_time().unwrap_or_else(std::time::SystemTime::now);
            run.process(iq, t, &outputs)?;
        }
        if let Block::Iq(iq) = &block {
            for (f, mid) in &mut fronts {
                mid.clear();
                f.process(iq, mid);
            }
        }
        for (ci, c) in chans.iter_mut().enumerate() {
            let samples: &[f32] = match &block {
                Block::Audio(a) => a,
                Block::Iq(_) => {
                    audio.clear();
                    power.clear();
                    let (fi, back) = c.back.as_mut().expect("IQ source has a channel");
                    back.process_power(&fronts[*fi].1, &mut audio, &mut power);
                    if let Some(r) = c.recorder.as_mut() {
                        r.push(&audio, back.power_now_dbfs());
                    }
                    &audio
                }
            };
            if let Some(dec) = &mut c.dpu {
                let power = c.back.is_some().then_some(&power[..]);
                dec.process(samples, power, &mut found_dpu);
                hold_dpu(&mut held, &mut found_dpu, ci, c, &args, &dpu);
            }
            c.send_frames(Some(samples), &args, &outputs)?;
        }
        // every channel has seen the stream up to here
        if let Some(c) = chans.iter().find(|c| c.dpu.is_some()) {
            send_dpu(&outputs, held.take(c.stream_s()))?;
        }
        if args.stats_interval > 0 && Instant::now() >= next_stats {
            next_stats += Duration::from_secs(args.stats_interval);
            for c in &mut chans {
                let power = c.back.as_mut().and_then(|(_, b)| b.take_power());
                let s = c.stats();
                let line = c.reporter.report(s, power, true, None);
                for o in outputs.iter().filter(|o| o.wants_stats()) {
                    o.send(&line);
                }
            }
            if let Some((run, rep)) = &mut itc_run {
                let line = rep.report(run.core_stats(), None, true, Some(run.stats_extra()));
                for o in outputs.iter().filter(|o| o.wants_stats()) {
                    o.send(&line);
                }
            }
        }
    }
    if let Some((run, rep)) = &mut itc_run {
        run.finish(&outputs)?;
        rep.report(run.core_stats(), None, false, Some(run.stats_extra()));
    }
    for (ci, c) in chans.iter_mut().enumerate() {
        c.send_frames(None, &args, &outputs)?;
        if let Some(dec) = &mut c.dpu {
            dec.finish(&mut found_dpu);
            hold_dpu(&mut held, &mut found_dpu, ci, c, &args, &dpu);
        }
    }
    send_dpu(&outputs, held.take(f64::INFINITY))?;
    let limit = if src.is_live() {
        output::FLUSH_STOP
    } else {
        output::FLUSH_END
    };
    output::flush(&mut outputs, limit);
    for c in &mut chans {
        let s = c.stats();
        c.reporter.report(s, None, false, None);
    }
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

/// FREDD_ENABLED=false: never open the input; report `"enabled":false` stats until stopped.
fn run_disabled(
    args: &Args,
    outputs: &[Output],
    stop: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    eprintln!(
        "fredd {}: disabled (FREDD_ENABLED=false), not opening {}",
        env!("CARGO_PKG_VERSION"),
        args.input
    );
    let started = Instant::now();
    let every = Duration::from_secs(args.stats_interval.max(1));
    let mut next = Instant::now();
    loop {
        if Instant::now() >= next {
            next += every;
            let msg = serde_json::json!({
                "schema": SCHEMA,
                "type": "stats",
                "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "station": args.station,
                "name": args.name,
                "enabled": false,
                "input": args.input,
                "uptime_s": started.elapsed().as_secs(),
                "interval_s": every.as_secs(),
                "audio_s": 0, "bits": 0, "syncs": 0, "frames": 0, "hot_frames": 0,
                "bch_corrected": 0, "bch_failed": 0, "overflows": 0, "reconnects": 0,
            });
            let line = msg.to_string();
            eprintln!("fredd stats: {line}");
            for o in outputs.iter().filter(|o| o.wants_stats()) {
                o.send(&line);
            }
            if let Some(path) = &args.status_file {
                write_status(path, &line);
            }
        }
        if stop.load(Ordering::Relaxed) {
            eprintln!("fredd: stopping");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Replace the status file atomically (read by the container healthcheck).
fn write_status(path: &str, line: &str) {
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, line)
        .and_then(|_| std::fs::rename(&tmp, path))
        .is_err()
    {
        eprintln!("fredd: cannot write status file {path}");
    }
}

struct Reporter {
    station: Option<String>,
    name: Option<String>,
    /// Channel name: "eot", "hot", or "eot+hot" for audio inputs.
    channel: String,
    input: String,
    freq_hz: Option<u32>,
    center_hz: Option<u32>,
    /// `sample_rate`, `gain_db` (null = auto) and `ppm` of an IQ input.
    radio: Option<serde_json::Value>,
    cpu: CpuMeter,
    audio_rate: f64,
    started: Instant,
    last: Instant,
    last_samples: u64,
    losses: Arc<input::Losses>,
    reconnects: Arc<AtomicU64>,
    status_file: Option<String>,
}

impl Reporter {
    /// Log stats to stderr, optionally refresh the status file; returns the JSON stats message.
    fn report(
        &mut self,
        s: Stats,
        power: Option<fredhub_core::iq::PowerStats>,
        write_status: bool,
        extra: Option<serde_json::Value>,
    ) -> String {
        let now = Instant::now();
        let interval = now.duration_since(self.last).as_secs_f64().max(1e-3);
        // Seconds of signal per wall-clock second in this interval: ~1.0 for a healthy live SDR.
        let realtime = (s.samples - self.last_samples) as f64 / self.audio_rate / interval;
        self.last = now;
        self.last_samples = s.samples;
        let r1 = |v: f32| (v as f64 * 10.0).round() / 10.0;
        let mut msg = serde_json::json!({
            "schema": SCHEMA,
            "type": "stats",
            "time": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "station": self.station,
            "name": self.name,
            "enabled": true,
            "channel": self.channel,
            "input": self.input,
            "freq_hz": self.freq_hz,
            "center_hz": self.center_hz,
            "uptime_s": self.started.elapsed().as_secs(),
            "interval_s": (interval * 10.0).round() / 10.0,
            "audio_s": (s.samples as f64 / self.audio_rate).round(),
            "realtime": (realtime * 1000.0).round() / 1000.0,
            "bits": s.bits, "syncs": s.syncs, "frames": s.frames, "hot_frames": s.hot_frames,
            "bch_corrected": s.bch_corrected, "bch_failed": s.bch_failed,
            "overflows": self.losses.overflows.load(Ordering::Relaxed),
            "lost_s": self.losses.lost_s(),
            "reconnects": self.reconnects.load(Ordering::Relaxed),
            "power_mean_dbfs": power.map(|p| r1(p.mean_dbfs)),
            "power_peak_dbfs": power.map(|p| r1(p.peak_dbfs)),
        });
        if let Some(o) = msg.as_object_mut() {
            if let Some(serde_json::Value::Object(r)) = &self.radio {
                o.extend(r.clone());
            }
            if let Some(c) = self.cpu.percent() {
                o.insert("cpu_pct".into(), c.into());
            }
            if let Some(serde_json::Value::Object(m)) = extra {
                o.extend(m);
            }
        }
        let line = msg.to_string();
        eprintln!("fredd stats: {line}");
        if let (true, Some(path)) = (write_status, &self.status_file) {
            self::write_status(path, &line);
        }
        line
    }
}

/// CPU time of the whole fredd process per wall-clock second since the last reading, in % of
/// one core (Linux `/proc/self/stat`; None elsewhere and for the first reading).
struct CpuMeter {
    last: Option<(Instant, f64)>,
}

impl CpuMeter {
    fn new() -> Self {
        CpuMeter { last: None }
    }

    fn percent(&mut self) -> Option<f64> {
        let now = Instant::now();
        let cpu_s = std::fs::read_to_string("/proc/self/stat")
            .ok()
            .and_then(|s| proc_cpu_s(&s, 100.0))?;
        let prev = self.last.replace((now, cpu_s));
        let (t0, c0) = prev?;
        let wall = now.duration_since(t0).as_secs_f64();
        (wall > 0.5).then(|| ((cpu_s - c0) / wall * 1000.0).round() / 10.0)
    }
}

/// utime + stime of a `/proc/<pid>/stat` line, in seconds (`hz` clock ticks a second; 100 on
/// every Linux build fredd runs on).
fn proc_cpu_s(stat: &str, hz: f64) -> Option<f64> {
    // the command name (field 2) is in parentheses and may hold spaces
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // fields 14 and 15 of the line = 12 and 13 after the name
    let ticks: f64 = f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?;
    Some(ticks / hz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_cpu_reads_utime_and_stime() {
        let line = "1234 (fredd x) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 9 0 1 2 3";
        assert_eq!(proc_cpu_s(line, 100.0), Some(3.0));
        assert_eq!(proc_cpu_s("garbage", 100.0), None);
    }

    #[test]
    fn reconnect_backoff_doubles_to_a_minute() {
        let waits: Vec<u64> = (1..=7).map(reconnect_backoff_s).collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(reconnect_backoff_s(u32::MAX), 60);
    }
}
