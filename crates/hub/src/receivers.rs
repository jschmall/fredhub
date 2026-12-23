//! The last stats message of each receiver channel (`/api/decoders`, `/metrics`, the live sources).
//!
//! Anyone who reaches the UDP port can send stats, so a message is cleaned before it is kept, and
//! made-up names cannot fill the memory or push out a receiver that reports.

use serde_json::Value;
use std::collections::BTreeMap;
use std::ops::Deref;

/// Receiver channels kept. A fredd has one for each channel (EOT, HOT, each DPU and test
/// channel), so this is enough for dozens of fredds.
pub const MAX: usize = 256;
/// The longest stats message taken. One of fredd with 100 ITC channels has about 12 KB.
pub const MAX_BYTES: usize = 32 * 1024;

const TEXTS: [&str; 4] = ["station", "name", "channel", "input"];
const NUMBERS: [&str; 25] = [
    "uptime_s",
    "interval_s",
    "audio_s",
    "realtime",
    "bits",
    "syncs",
    "frames",
    "hot_frames",
    "bch_corrected",
    "bch_failed",
    "overflows",
    "reconnects",
    "freq_hz",
    "center_hz",
    "power_mean_dbfs",
    "power_peak_dbfs",
    "sample_rate",
    "gain_db",
    "ppm",
    "cpu_pct",
    "itc_packets",
    "itc_crc_fail",
    "itc_offset_hz",
    "itc_offset_beacons",
    "itc_gate_duty",
];
const CHANNEL_NUMBERS: [&str; 6] = [
    "freq_hz",
    "packets",
    "crc_fail",
    "floor_dbfs",
    "gate_opens",
    "duty",
];

/// Remove the fields of a stats message that have the wrong type. `null` stays: it has a meaning
/// (`gain_db`: automatic).
pub fn clean(msg: &mut Value) {
    let Some(m) = msg.as_object_mut() else {
        return;
    };
    let bad = |v: Option<&Value>, ok: fn(&Value) -> bool| v.is_some_and(|v| !v.is_null() && !ok(v));
    for k in TEXTS {
        if bad(m.get(k), Value::is_string) {
            m.remove(k);
        }
    }
    for k in NUMBERS {
        if bad(m.get(k), Value::is_number) {
            m.remove(k);
        }
    }
    if bad(m.get("itc_channels"), Value::is_array) {
        m.remove("itc_channels");
    }
    for k in ["itc_added_channels", "itc_missing_channels"] {
        if bad(m.get(k), Value::is_array) {
            m.remove(k);
        }
        if let Some(a) = m.get_mut(k).and_then(Value::as_array_mut) {
            a.retain(Value::is_number);
        }
    }
    if let Some(a) = m.get_mut("itc_channels").and_then(Value::as_array_mut) {
        a.retain(Value::is_object);
        for c in a.iter_mut().filter_map(Value::as_object_mut) {
            for k in CHANNEL_NUMBERS {
                if bad(c.get(k), Value::is_number) {
                    c.remove(k);
                }
            }
        }
    }
}

/// Key ([`crate::decoder_key`]) -> (received at, stats message).
#[derive(Default)]
pub struct Receivers {
    last: BTreeMap<String, (i64, Value)>,
    /// Messages of each key since the hub started.
    reports: BTreeMap<String, u64>,
    /// The log has the line about a full table.
    logged: bool,
}

impl Receivers {
    /// Keep the newest stats message of a receiver. `false`: the table is full and this receiver
    /// is new, so the message is not kept.
    ///
    /// A full table gives a place away only when its receiver sent nothing for `live_ms`: of
    /// those, the one with the fewest reports, then the oldest. So one-time names go before a real
    /// receiver that is off, and a receiver that reports always stays.
    pub fn accept(&mut self, key: &str, now: i64, msg: Value, live_ms: i64) -> bool {
        if !self.last.contains_key(key) && self.last.len() >= MAX {
            let free = self
                .last
                .iter()
                .filter(|(_, (ms, _))| now - ms >= live_ms)
                .min_by_key(|(k, (ms, _))| (self.reports.get(*k).copied().unwrap_or(0), *ms))
                .map(|(k, _)| k.clone());
            let Some(k) = free else {
                if !std::mem::replace(&mut self.logged, true) {
                    eprintln!("fredhub: {MAX} receiver channels send reports: the reports of more are not kept");
                }
                return false;
            };
            self.last.remove(&k);
            self.reports.remove(&k);
        }
        self.last.insert(key.to_owned(), (now, msg));
        *self.reports.entry(key.to_owned()).or_default() += 1;
        true
    }
}

impl Deref for Receivers {
    type Target = BTreeMap<String, (i64, Value)>;
    fn deref(&self) -> &Self::Target {
        &self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LIVE: i64 = 300_000;

    #[test]
    fn clean_removes_fields_of_the_wrong_type() {
        let mut v = json!({"schema": 1, "type": "stats", "uptime_s": 5, "station": "my-station",
            "name": {"a": 1}, "realtime": "oops", "gain_db": null, "ppm": [1], "frames": 7, "new_field": "kept",
            "itc_channels": [{"freq_hz": 220112500, "packets": "<b>", "duty": 0.5}, null, "x"]});
        clean(&mut v);
        assert_eq!(
            v,
            json!({"schema": 1, "type": "stats", "uptime_s": 5, "station": "my-station",
            "gain_db": null, "frames": 7, "new_field": "kept",
            "itc_channels": [{"freq_hz": 220112500, "duty": 0.5}]})
        );
        let mut v = json!({"itc_channels": "many", "itc_added_channels": 3,
            "itc_missing_channels": [221437500, "<b>", null]});
        clean(&mut v);
        assert_eq!(v, json!({"itc_missing_channels": [221437500]}));
    }

    #[test]
    fn made_up_names_do_not_push_out_a_real_receiver() {
        let mut r = Receivers::default();
        for t in 0..5 {
            assert!(r.accept("off now", t * 60_000, json!({}), LIVE));
        }
        let t0 = 10 * LIVE;
        assert!(r.accept("my-station eot", t0, json!({}), LIVE));
        let mut kept = 0;
        for i in 0..5_000 {
            kept += r.accept(&format!("made up {i}"), t0 + 1, json!({}), LIVE) as usize;
        }
        // the silent receiver gave its place to the last one that fitted; no more came in
        assert_eq!((r.len(), kept), (MAX, MAX - 1));
        assert!(r.contains_key("my-station eot"));
        assert!(
            r.accept("my-station eot", t0 + 60_000, json!({}), LIVE),
            "a known receiver always reports"
        );
        // later the made-up names are silent and give their places to a new receiver
        assert!(r.accept("my-station hot", t0 + LIVE + 1, json!({}), LIVE));
        assert_eq!(r.len(), MAX);
        assert!(r.contains_key("my-station eot"));
    }

    #[test]
    fn of_the_silent_ones_the_least_heard_goes_first() {
        let mut r = Receivers::default();
        for t in 0..3 {
            r.accept("my-station eot", t, json!({}), LIVE);
        }
        for i in 1..MAX {
            r.accept(&format!("made up {i}"), 10 + i as i64, json!({}), LIVE);
        }
        for i in 0..1_000 {
            r.accept(&format!("later {i}"), 2 * LIVE, json!({}), LIVE);
        }
        assert_eq!(r.len(), MAX);
        assert!(!r.contains_key("made up 1"));
        // 255 made-up places first, then the real one: it is silent too
        assert!(!r.contains_key("my-station eot"));
        assert_eq!(r.reports.len(), MAX);
    }
}
