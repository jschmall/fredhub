//! ITC (220 MHz PTC radio) decoding from one wideband IQ input: every channel of the list,
//! each packet with a good CRC sent as an `itc_packet` message. Beacons are also sent in the
//! older `itc` form that fredhub 0.9.x reads.

use crate::announced::Announced;
use crate::output::Output;
use anyhow::Result;
use fredhub_core::iq::C32;
use fredhub_core::itc::link::{self, hex, Message};
use fredhub_core::itc::wideband::{GateConfig, ItcBank, WidePacket};
use fredhub_core::itc::Mode;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

/// Channels of the ITC survey site (MHz): 220.1125 220.1375 220.4125 220.4375 220.7125
/// 220.7375 220.7625 221.1125 221.7625. All fit one RTL at 221.05625 MHz, 2.4 MS/s.
pub const DEFAULT_CHANNELS: &str =
    "220112500,220137500,220412500,220437500,220712500,220737500,220762500,221112500,221762500";
pub const DEFAULT_CENTER: u32 = 221_056_250;
pub const DEFAULT_RATE: u32 = 2_400_000;
/// The most channels that beacons can add: a limit for the processor time.
const MAX_ADDED: usize = 16;
/// Beacons in the moving average of the carrier offset.
const OFFSET_BEACONS: usize = 64;

#[derive(Serialize)]
struct PacketMessage<'a> {
    schema: u32,
    #[serde(rename = "type")]
    kind: &'static str,
    /// Wall-clock time of the start of the sync word.
    time: String,
    /// Seconds from the start of the input stream to the start of the sync word.
    stream_offset_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    channel_hz: u64,
    /// "HR" (half rate, 16 kbps) or "FR" (full rate, 32 kbps).
    mode: Mode,
    /// ITC link type (1 QSTAT, 2 beacon, 3 ACK, 4 ACQ, 5 CNTL, 6 TIME, 0x33/0x34 wayside, 0x70 unicast).
    link_type: u8,
    link_type_name: &'static str,
    /// Header length: payload + tail + CRC bytes.
    len: u16,
    payload: String,
    /// The 4 bytes before the CRC for types other than 0x01-0x05 and 0x70; empty otherwise.
    tail: String,
    /// Bytes corrected in each RS block.
    rs: &'a [i8],
    rs_corrected: u32,
    sync_errors: u32,
    header_errors: u32,
    /// Mean channel power over the packet, dBFS.
    level_dbfs: f32,
    /// Carrier frequency minus the channel frequency, Hz (SDR and transmitter error).
    freq_offset_hz: f32,
    /// Parsed payload; every field as {"v": value, "c": confidence}.
    fields: &'a Message,
}

pub struct ItcRun {
    bank: ItcBank,
    rate: f64,
    /// Input samples consumed.
    samples: u64,
    /// Arrival time of the last block's final sample.
    last_time: SystemTime,
    offsets: VecDeque<f32>,
    found: Vec<WidePacket>,
    /// The channels that beacons name.
    announced: Announced,
    /// Decode the named channels too.
    add_channels: bool,
    /// The channels added because beacons name them.
    added: Vec<u64>,
    station: Option<String>,
    name: Option<String>,
    schema: u32,
}

fn r1(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

fn stamp(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl ItcRun {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rate: f64,
        center_hz: u32,
        channels: &[u32],
        gate: bool,
        add_channels: bool,
        station: Option<String>,
        name: Option<String>,
        schema: u32,
    ) -> Result<Self> {
        let ch: Vec<u64> = channels.iter().map(|&c| c as u64).collect();
        let bank = ItcBank::new(rate, center_hz as f64, &ch, gate.then(GateConfig::default))
            .map_err(anyhow::Error::msg)?;
        Ok(ItcRun {
            bank,
            rate,
            samples: 0,
            last_time: SystemTime::now(),
            offsets: VecDeque::new(),
            found: Vec::new(),
            announced: Announced::default(),
            add_channels,
            added: Vec::new(),
            station,
            name,
            schema,
        })
    }

    pub fn process(
        &mut self,
        iq: &[C32],
        block_time: SystemTime,
        outputs: &[Output],
    ) -> Result<()> {
        self.samples += iq.len() as u64;
        self.last_time = block_time;
        let mut found = std::mem::take(&mut self.found);
        self.bank.process(iq, &mut found);
        self.emit(&mut found, outputs)?;
        self.found = found;
        Ok(())
    }

    pub fn finish(&mut self, outputs: &[Output]) -> Result<()> {
        let mut found = Vec::new();
        self.bank.finish(&mut found);
        self.emit(&mut found, outputs)
    }

    /// Wall clock at an input sample: the arrival of the last block minus the samples since.
    fn time_at(&self, sample: u64) -> SystemTime {
        let back = self.samples.saturating_sub(sample) as f64 / self.rate;
        self.last_time - Duration::from_secs_f64(back)
    }

    /// Channels that beacons name now for the second time: decode them, or say why not.
    fn named(&mut self, channels: Vec<u64>) {
        for f in channels {
            if self.bank.channels_hz().contains(&f) {
                continue;
            }
            let mhz = f as f64 / 1e6;
            let what = if !self.bank.reaches(f) {
                "not decoded: it is outside the SDR's range at this center and sample rate"
            } else if !self.add_channels {
                "not decoded: set FREDD_ITC_ADD_CHANNELS to true, or add it to FREDD_ITC_CHANNELS"
            } else if self.added.len() >= MAX_ADDED {
                "not decoded: too many channels were added"
            } else {
                match self.bank.add_channel(f) {
                    Ok(()) => {
                        self.added.push(f);
                        "decoded from now on"
                    }
                    Err(_) => "not decoded: it is outside the SDR's range",
                }
            };
            let at = self.samples as f64 / self.rate;
            eprintln!("fredd: ITC: base stations name channel {mhz:.4} MHz, {what} ({at:.1} s)");
        }
    }

    fn emit(&mut self, found: &mut Vec<WidePacket>, outputs: &[Output]) -> Result<()> {
        for w in found.drain(..) {
            let p = &w.packet;
            let Some(fields) = p.message() else {
                continue; // CRC failed: counted in the stats only
            };
            let time = stamp(self.time_at(w.sample));
            let msg = PacketMessage {
                schema: self.schema,
                kind: "itc_packet",
                time: time.clone(),
                stream_offset_s: (w.sample as f64 / self.rate * 1e4).round() / 1e4,
                station: self.station.as_deref(),
                name: self.name.as_deref(),
                channel_hz: w.channel_hz,
                mode: p.mode,
                link_type: p.ty,
                link_type_name: link::type_name(p.ty),
                len: p.len,
                payload: hex(p.payload()),
                tail: hex(p.tail()),
                rs: &p.rs,
                rs_corrected: p.rs.iter().map(|&c| c.max(0) as u32).sum(),
                sync_errors: p.sync_errors,
                header_errors: p.header_errors,
                level_dbfs: r1(w.level_dbfs),
                freq_offset_hz: r1(p.freq_offset_hz),
                fields: &fields,
            };
            let mut lines = vec![serde_json::to_string(&msg)?];
            if let Message::Beacon(b) = &fields {
                let named = self.announced.beacon(b);
                self.named(named);
                // base stations are GPS-locked: their offset is the SDR's error
                self.offsets.push_back(p.freq_offset_hz);
                if self.offsets.len() > OFFSET_BEACONS {
                    self.offsets.pop_front();
                }
                // the message fredhub 0.9.x reads (as made by scripts/itc-feed.py)
                let itc = json!({
                    "kind": "beacon",
                    "base_id": b.base_id.v,
                    "lat": b.lat.v,
                    "lon": b.lon.v,
                    "channel": (w.channel_hz as i64 - 217_587_500) / 25_000,
                    "local_channel": b.local_channel.v,
                    "util_raw": b.util.v,
                    "rate_raw": b.rate.v,
                    "channels": b.channels.v,
                });
                let mut old = json!({
                    "schema": self.schema, "type": "itc", "time": time,
                    "freq_hz": w.channel_hz, "itc": itc,
                });
                for (k, v) in [("station", &self.station), ("name", &self.name)] {
                    if let Some(v) = v {
                        old[k] = json!(v);
                    }
                }
                lines.push(old.to_string());
            }
            for l in &lines {
                for o in outputs {
                    o.send(l);
                }
            }
        }
        Ok(())
    }

    /// Moving average of the beacons' carrier offset, Hz.
    pub fn offset_hz(&self) -> Option<f32> {
        (!self.offsets.is_empty())
            .then(|| r1(self.offsets.iter().sum::<f32>() / self.offsets.len() as f32))
    }

    /// Counters in the form of [`fredhub_core::Stats`] (input samples, syncs, good packets).
    pub fn core_stats(&self) -> fredhub_core::Stats {
        let st = self.bank.stats();
        fredhub_core::Stats {
            samples: self.samples,
            syncs: st.iter().map(|s| s.syncs).sum(),
            frames: st.iter().map(|s| s.packets_ok).sum(),
            ..Default::default()
        }
    }

    /// ITC fields for the stats message.
    pub fn stats_extra(&self) -> Value {
        let st = self.bank.stats();
        let freqs = self.bank.channels_hz();
        let duty = |d: u64, n: u64| {
            if n == 0 {
                0.0
            } else {
                (d as f64 / n as f64 * 1000.0).round() / 1000.0
            }
        };
        let (dec, all): (u64, u64) = st
            .iter()
            .fold((0, 0), |a, s| (a.0 + s.decoded_samples, a.1 + s.samples));
        let missing: Vec<u64> = self
            .announced
            .channels_hz()
            .filter(|f| !freqs.contains(f))
            .collect();
        json!({
            "itc_packets": st.iter().map(|s| s.packets_ok).sum::<u64>(),
            "itc_crc_fail": st.iter().map(|s| s.crc_fail).sum::<u64>(),
            "itc_offset_hz": self.offset_hz(),
            "itc_offset_beacons": self.offsets.len(),
            "itc_gate_duty": duty(dec, all),
            "itc_added_channels": self.added,
            "itc_missing_channels": missing,
            "itc_channels": st.iter().zip(&freqs).map(|(s, f)| json!({
                "freq_hz": f,
                "packets": s.packets_ok,
                "crc_fail": s.crc_fail,
                "floor_dbfs": r1(s.floor_dbfs),
                "gate_opens": s.gate_opens,
                "duty": duty(s.decoded_samples, s.samples),
            })).collect::<Vec<_>>(),
        })
    }
}
