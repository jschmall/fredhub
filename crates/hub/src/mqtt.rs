//! Trains to an MQTT broker (`FREDHUB_MQTT`): events, the trains near now, and the description of
//! both for Home Assistant.
//!
//! - `fredhub/event`: one message when a train is `heard`, `coming`, `passing` or `gone`. Not
//!   retained: an old event is not news.
//! - `fredhub/trains`: the trains near now (retained), when that changes.
//! - `fredhub/status`: `online` or `offline` (retained). The broker itself writes `offline` when
//!   the hub is gone.
//! - `homeassistant/device/fredhub/config`: so that Home Assistant makes the sensors by itself.
//!
//! The trains are those of the Live page (`active.rs`), worked out by the same loop. Each event
//! comes once for each train, in the order above, also when its record gets a new ID.

use crate::Args;
use anyhow::{Context, Result};
use fredhub_mqtt::{topic, Client, Settings};
use serde_json::{json, Value};

/// A train that left and comes back within this time is not `heard` again.
const REMEMBER_MS: i64 = 30 * 60_000;

/// How far a train came. An event is sent only when this rises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    /// Known, but nothing to tell: parked.
    Quiet,
    /// Its place is not known.
    Heard,
    Coming,
    /// Its front reached the receiver.
    Passing,
    /// Its rear passed the receiver.
    Passed,
}

impl Stage {
    fn of(t: &Value) -> Stage {
        // on a line without a receiver, `passing` has no time at the receiver
        let at_station = t["head_ms"].is_i64();
        match t["state"].as_str() {
            _ if t["parked"].is_object() => Stage::Quiet,
            Some("approaching") => Stage::Coming,
            Some("passing") if at_station => Stage::Passing,
            // a rear device alone: its strongest message so far, which can still change
            Some("leaving") if at_station => Stage::Passed,
            _ => Stage::Heard,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Stage::Coming => "coming",
            Stage::Passing => "passing",
            Stage::Passed => "gone",
            Stage::Heard | Stage::Quiet => "heard",
        }
    }
}

struct Seen {
    id: i64,
    parts: Vec<String>,
    unit: Option<i64>,
    stage: Stage,
    /// An event told of it, and none that it is gone.
    told: bool,
    /// As last seen, for the event that it is gone.
    last: Value,
    /// When it left the list.
    left_ms: Option<i64>,
}

impl Seen {
    /// The same train: also when its record was joined to a different one and has a new ID.
    fn is(&self, t: &Value) -> bool {
        t["id"] == self.id
            || (self.unit.is_some() && t["eot"]["unit_addr"].as_i64() == self.unit)
            || parts(t).any(|p| self.parts.iter().any(|q| q == p))
    }
}

/// The parts of a record that belong to one train only (a locomotive can change trains).
fn parts(t: &Value) -> impl Iterator<Item = &str> {
    let p = t["parts"].as_array().into_iter().flatten();
    p.filter_map(Value::as_str)
        .filter(|p| !p.starts_with("visit:"))
}

/// Which events were sent, and what is sent next.
pub struct Trains {
    seen: Vec<Seen>,
    /// The trains that were there when the hub started were not told, but are not news either.
    started: bool,
    /// Name of the receiver's place in the texts.
    place: String,
}

impl Trains {
    pub fn new(station_label: &str) -> Self {
        Trains {
            seen: Vec::new(),
            started: false,
            place: match station_label {
                "station" => "the receiver".into(),
                l => l.into(),
            },
        }
    }

    /// The events since the last call, and the trains near now. `trains`: the list of the Live page.
    pub fn update(&mut self, trains: &[Value], now: i64) -> (Vec<Value>, Value) {
        let mut events = Vec::new();
        let mut near = Vec::new();
        let mut parked = 0;
        // (here, because nobody calls this while there are no trains)
        self.seen
            .retain(|s| s.left_ms.map_or(true, |t| now - t < REMEMBER_MS));
        let ids: Vec<Option<i64>> = trains.iter().map(|t| t["id"].as_i64()).collect();
        // which of `seen` is still in the list
        let mut here = vec![false; self.seen.len()];
        for t in trains {
            let Some(id) = t["id"].as_i64() else { continue };
            // the Live page does not show it: too far away, or not coming nearer
            let hidden = t["hidden"].is_string();
            let stage = Stage::of(t);
            let known = self.seen.iter().position(|s| s.id == id).or_else(|| {
                // a new ID: not when the train with the old one is there too
                self.seen
                    .iter()
                    .position(|s| !ids.contains(&Some(s.id)) && s.is(t))
            });
            let i = match known {
                Some(i) => i,
                None if hidden => continue,
                None => {
                    self.seen.push(Seen {
                        id,
                        parts: Vec::new(),
                        unit: None,
                        stage: Stage::Quiet,
                        told: false,
                        last: Value::Null,
                        left_ms: None,
                    });
                    here.push(false);
                    self.seen.len() - 1
                }
            };
            let s = &mut self.seen[i];
            here[i] = true;
            s.left_ms = None;
            s.id = id;
            s.parts = parts(t).map(str::to_owned).collect();
            s.unit = t["eot"]["unit_addr"].as_i64();
            s.last = t.clone();
            if hidden {
                continue;
            }
            if stage == Stage::Quiet {
                // when it moves on, only its arrival is news
                s.stage = Stage::Heard;
                parked += 1;
                continue;
            }
            if !self.started {
                s.stage = stage;
                s.told = stage != Stage::Passed;
            } else if stage > s.stage {
                // it had passed before the hub heard of it: nothing to tell
                let missed = stage == Stage::Passed && !s.told;
                s.stage = stage;
                if !missed {
                    s.told = stage != Stage::Passed;
                    events.push(self.event(stage.name(), t, stage == Stage::Passed));
                }
            }
            if self.seen[i].stage != Stage::Passed {
                near.push(summary(t, stage));
            }
        }
        let mut joined = Vec::new();
        for i in 0..self.seen.len() {
            let s = &mut self.seen[i];
            if here[i] || s.left_ms.is_some() {
                continue;
            }
            // its record was joined to that of a different train: it is not gone
            if trains.iter().any(|t| s.is(t)) {
                joined.push(s.id);
                continue;
            }
            s.left_ms = Some(now);
            let (told, stage) = (std::mem::take(&mut s.told), s.stage);
            // it can come again if it did not pass
            if stage < Stage::Passing {
                s.stage = Stage::Heard;
            }
            if told {
                let last = std::mem::take(&mut s.last);
                events.push(self.event("gone", &last, stage == Stage::Passing));
            }
        }
        self.seen.retain(|s| !joined.contains(&s.id));
        self.started = true;

        let count = |state: &str| near.iter().filter(|t| t["state"] == state).count();
        let (coming, passing) = (count("coming"), count("passing"));
        // the first to arrive; one without a time comes last
        let next = near.iter().filter(|t| t["state"] == "coming");
        let next = next.min_by_key(|t| t["minutes"].as_i64().unwrap_or(i64::MAX));
        let state = json!({
            "near": near.len(), "coming": coming, "passing": passing, "parked": parked,
            "next": next, "trains": near,
        });
        (events, state)
    }

    fn event(&self, kind: &str, t: &Value, passed: bool) -> Value {
        let mut e = summary(t, Stage::of(t));
        let who = match direction(t) {
            Some(d) => format!("{}{} train", d[..1].to_uppercase(), &d[1..]),
            None => "Train".into(),
        };
        let place = &self.place;
        let text = match kind {
            "coming" => match (e["minutes"].as_i64(), e["distance_mi"].as_f64()) {
                (Some(0), _) => format!("{who}, less than 1 minute away"),
                (Some(1), _) => format!("{who}, about 1 minute away"),
                (Some(m), _) => format!("{who}, about {m} minutes away"),
                (None, Some(d)) => format!("{who}, about {d} miles away"),
                (None, None) => format!("{who} comes nearer"),
            },
            "passing" => format!("{who} passes {place}"),
            "gone" if passed => format!("{who} passed {place}"),
            "gone" => format!("{who} is not heard any more"),
            _ => format!("{who} heard"),
        };
        if let Value::Object(m) = &mut e {
            m.remove("state");
            m.insert("event_type".into(), json!(kind));
            m.insert("text".into(), json!(text));
            if kind == "gone" {
                m.insert("passed".into(), json!(passed));
                for k in ["minutes", "minutes_error", "distance_mi", "street"] {
                    m.insert(k.into(), Value::Null);
                }
            }
        }
        e
    }
}

/// `northbound`, when the compass direction is known.
fn direction(t: &Value) -> Option<String> {
    let d = t["direction"]["value"].as_str()?;
    ["north", "south", "east", "west"]
        .contains(&d)
        .then(|| format!("{d}bound"))
}

/// The values of a train that are useful in an automation, in steps that do not change each second.
fn summary(t: &Value, stage: Stage) -> Value {
    let minutes = |k: &str| t[k].as_f64().map(|s| (s / 60.0).round() as i64);
    let locos = t["locos"].as_array().into_iter().flatten();
    let locos: Vec<String> = locos
        .filter_map(|l| {
            let n = l["number"].as_str()?;
            let r = l["railroad"].as_str().unwrap_or("");
            Some(format!("{} {n}", r.to_uppercase()).trim().to_owned())
        })
        .collect();
    // (the street has a time when the front was there earlier)
    let near = &t["near"];
    let street = near["street"].as_str().filter(|_| near["ms"].is_null());
    json!({
        "id": t["id"],
        "state": stage.name(),
        "direction": direction(t),
        "minutes": minutes("eta_s"),
        "minutes_error": minutes("eta_error_s"),
        "distance_mi": t["distance_mi"].as_f64().map(|d| (d * 2.0).round() / 2.0),
        "speed_mph": t["speeds"]["wayside"]["mph"].as_f64().map(|v| v.round() as i64),
        "street": street,
        "locomotives": locos,
        "rear_device": t["eot"]["unit_addr"],
    })
}

/// What Home Assistant needs to make the sensors: topic and message.
fn discovery(prefix: &str, base: &str) -> (String, String) {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let id = base.replace(|c| !ok(c), "_");
    let entity = |platform: &str, key: &str, name: &str, icon: &str, more: Value| {
        let mut e = json!({
            "platform": platform, "unique_id": format!("{id}_{key}"),
            "default_entity_id": format!("{platform}.{id}_{key}"),
            "name": name, "icon": icon,
            "state_topic": format!("{base}/trains"),
            "availability_topic": format!("{base}/status"),
        });
        if let (Value::Object(e), Value::Object(more)) = (&mut e, more) {
            e.extend(more);
        }
        e
    };
    let on = |what: &str| json!({"value_template": format!("{{{{ 'ON' if value_json.{what} > 0 else 'OFF' }}}}")});
    let msg = json!({
        "device": {"identifiers": [&id], "name": "fredhub", "manufacturer": "fredhub",
            "sw_version": env!("CARGO_PKG_VERSION")},
        "origin": {"name": "fredhub", "sw_version": env!("CARGO_PKG_VERSION"),
            "support_url": "https://github.com/jschmall/fredhub"},
        "components": {
            "near": entity("binary_sensor", "near", "Train near", "mdi:train", on("near")),
            "passing": entity("binary_sensor", "passing", "Train passing", "mdi:train", on("passing")),
            "count": entity("sensor", "count", "Trains near", "mdi:train", json!({
                "value_template": "{{ value_json.near }}", "state_class": "measurement"})),
            "next": entity("sensor", "next", "Next train", "mdi:train-variant", json!({
                "value_template": "{{ value_json.next.minutes if value_json.next else None }}",
                "device_class": "duration", "unit_of_measurement": "min",
                "json_attributes_topic": format!("{base}/trains"),
                "json_attributes_template": "{{ (value_json.next or {}) | tojson }}"})),
            "event": entity("event", "event", "Train", "mdi:train", json!({
                "state_topic": format!("{base}/event"),
                "event_types": ["heard", "coming", "passing", "gone"]})),
        },
    });
    (format!("{prefix}/device/{id}/config"), msg.to_string())
}

/// The connection to the broker.
pub struct Output {
    client: Client,
    base: String,
    trains: Trains,
}

/// The settings, checked. None: `FREDHUB_MQTT` is empty.
pub struct Config {
    broker: Settings,
    base: String,
    discovery: Option<String>,
}

impl Config {
    pub fn from_args(a: &Args) -> Result<Option<Config>> {
        let broker = a.mqtt.trim();
        if broker.is_empty() {
            return Ok(None);
        }
        let named =
            |name: &'static str, s: &str| topic(s).map_err(anyhow::Error::msg).context(name);
        let base = named("FREDHUB_MQTT_TOPIC", &a.mqtt_topic)?;
        let mut broker = Settings::new(broker, &a.mqtt_user, &a.mqtt_password)
            .map_err(anyhow::Error::msg)
            .context("FREDHUB_MQTT")?;
        broker.name = "fredhub".into();
        broker.will = Some((format!("{base}/status"), "offline".into()));
        let discovery = match a.mqtt_discovery.trim() {
            "" | "off" | "false" | "0" => None,
            p => Some(named("FREDHUB_MQTT_DISCOVERY", p)?),
        };
        Ok(Some(Config {
            broker,
            base,
            discovery,
        }))
    }

    pub fn start(self, station_label: &str) -> Result<Output> {
        let client = Client::start(self.broker)?;
        client.retain(&format!("{}/status", self.base), "online");
        if let Some(prefix) = &self.discovery {
            let (topic, message) = discovery(prefix, &self.base);
            client.retain(&topic, &message);
        }
        Ok(Output {
            client,
            base: self.base,
            trains: Trains::new(station_label),
        })
    }
}

impl Output {
    pub fn update(&mut self, trains: &[Value], now: i64) {
        let (events, state) = self.trains.update(trains, now);
        // the state first, so that it is there when an automation reads it after the event
        self.client
            .retain(&format!("{}/trains", self.base), &state.to_string());
        for e in events {
            self.client
                .publish(&format!("{}/event", self.base), &e.to_string());
        }
    }
}

#[cfg(test)]
mod tests;
