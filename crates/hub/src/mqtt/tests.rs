use super::*;
use crate::active::{active, Geo};
use crate::train_model::{build, tests as tm};
use clap::Parser;

const MIN: i64 = 60_000;

fn trains() -> Trains {
    let mut t = Trains::new("Hilltop");
    assert!(t.update(&[], 0).0.is_empty());
    t
}

/// The kinds of the events, in order.
fn kinds(ev: &[Value]) -> Vec<&str> {
    ev.iter()
        .map(|e| e["event_type"].as_str().unwrap())
        .collect()
}

fn heard(id: i64, unit: i64) -> Value {
    json!({"id": id, "state": "heard", "parts": [format!("eot:{unit}:1")], "eot": {"unit_addr": unit}})
}

fn on_track(id: i64, state: &str) -> Value {
    let mut t = json!({"id": id, "state": state, "parts": [format!("track:{id}")],
        "direction": {"value": "north"}});
    match state {
        "approaching" => {
            t["eta_s"] = json!(600.0);
            t["eta_error_s"] = json!(330.0);
            t["distance_mi"] = json!(8.3);
        }
        _ => t["head_ms"] = json!(1),
    }
    t
}

/// A train of the model, each 5 s from far away until after it left.
#[test]
fn one_train_from_start_to_end() {
    let mut inp = tm::inputs(vec![]);
    tm::run(&mut inp, true, 40.0, tm::T0, 150);
    let geo = Geo::new(inp.lines.clone(), inp.waysides.clone(), inp.station);
    let mut t = trains();
    let (mut all, mut states) = (Vec::new(), Vec::new());
    for s in (-3600..1800).step_by(5) {
        let now = tm::T0 + s * 1000;
        let mut recs = build(&inp.until(now));
        for (i, r) in recs.iter_mut().enumerate() {
            r["id"] = json!(i + 1);
        }
        let (ev, st) = t.update(&active(&recs, &geo, now), now);
        all.extend(ev.into_iter().map(|e| (s, e)));
        if states.last() != Some(&st) {
            states.push(st);
        }
    }
    let ev: Vec<Value> = all.iter().map(|e| e.1.clone()).collect();
    assert_eq!(kinds(&ev), ["coming", "passing", "gone"], "{all:#?}");
    let at: Vec<i64> = all.iter().map(|e| e.0).collect();
    assert!((-300..-200).contains(&at[0]), "{at:?}");
    assert!(at[1].abs() < 30 && (120..200).contains(&at[2]), "{at:?}");
    assert_eq!(ev[0]["minutes"], 5);
    assert_eq!(ev[0]["direction"], "northbound");
    assert_eq!(ev[0]["text"], "Northbound train, about 5 minutes away");
    assert_eq!(ev[1]["text"], "Northbound train passes Hilltop");
    assert_eq!(ev[2]["text"], "Northbound train passed Hilltop");
    assert_eq!(ev[2]["passed"], true);
    // not a message each 5 s
    assert!(states.len() < 25, "{} states", states.len());
    assert_eq!(states.last().unwrap()["near"], 0);
}

#[test]
fn a_rear_device_alone() {
    let mut t = trains();
    let mut a = heard(1, 12_345);
    let (ev, st) = t.update(&[a.clone()], MIN);
    assert_eq!(kinds(&ev), ["heard"]);
    assert_eq!(ev[0]["text"], "Train heard");
    assert_eq!(ev[0]["rear_device"], 12_345);
    assert_eq!((&st["near"], &st["next"]), (&json!(1), &Value::Null));
    // its strongest message so far is not the end of the train
    a["state"] = json!("leaving");
    let (ev, st) = t.update(&[a.clone()], 2 * MIN);
    assert!(ev.is_empty() && st["near"] == 1, "{ev:?}");
    let (ev, st) = t.update(&[], 12 * MIN);
    assert_eq!(kinds(&ev), ["gone"]);
    assert_eq!((&ev[0]["passed"], &st["near"]), (&json!(false), &json!(0)));
    // heard again after a silence, with a new record: no news, until much later
    assert!(t.update(&[heard(2, 12_345)], 20 * MIN).0.is_empty());
    assert!(t.update(&[], 32 * MIN).0.is_empty());
    assert_eq!(kinds(&t.update(&[heard(3, 12_345)], 90 * MIN).0), ["heard"]);
}

/// The rear device gets the record of the track that comes: the same train, no end of the first.
#[test]
fn joined_records() {
    let mut t = trains();
    let first = heard(1, 12_345);
    let mut track = on_track(2, "approaching");
    assert_eq!(
        kinds(&t.update(std::slice::from_ref(&first), 0).0),
        ["heard"]
    );
    let both = [first, track.clone()];
    assert_eq!(kinds(&t.update(&both, 1).0), ["coming"]);
    track["eot"] = json!({"unit_addr": 12_345});
    assert!(t.update(&[track.clone()], 2).0.is_empty());
    // the same with a new ID in place of both
    track["id"] = json!(3);
    assert!(t.update(&[track.clone()], 3).0.is_empty());
    assert_eq!(
        kinds(&t.update(&[on_track(3, "passing")], 4).0),
        ["passing"]
    );
    assert_eq!(kinds(&t.update(&[on_track(3, "leaving")], 5).0), ["gone"]);
    assert!(t.update(&[], 6).0.is_empty());
}

#[test]
fn hidden_and_parked_trains() {
    let mut t = trains();
    let mut a = on_track(1, "approaching");
    a["hidden"] = json!("too_far");
    let (ev, st) = t.update(&[a.clone()], 0);
    assert!(ev.is_empty() && st["near"] == 0);
    a["hidden"] = Value::Null;
    assert_eq!(kinds(&t.update(&[a.clone()], 1).0), ["coming"]);
    // it stops and is not shown for a time: still the same train
    a["hidden"] = json!("not_closing");
    assert!(t.update(&[a.clone()], 2).0.is_empty());
    a["hidden"] = Value::Null;
    assert!(t.update(&[a.clone()], 3).0.is_empty());
    // parked: not near, but counted; then it comes again
    let mut p = a.clone();
    p["state"] = json!("heard");
    p["parked"] = json!({"since_ms": 1, "last_ms": 2});
    let (ev, st) = t.update(&[p], 4);
    assert!(ev.is_empty() && st["near"] == 0 && st["parked"] == 1);
    assert_eq!(kinds(&t.update(&[a], 5).0), ["coming"]);
    // a rear device that was parked all the time: no event at all
    let mut p = heard(9, 777);
    p["parked"] = json!({"since_ms": 1, "last_ms": 2});
    let mut t = trains();
    assert!(t.update(&[p], 0).0.is_empty());
    assert!(t.update(&[], 1).0.is_empty());
}

#[test]
fn trains_at_the_start_of_the_hub_are_no_news() {
    let mut t = Trains::new("station");
    let list = [on_track(1, "approaching"), on_track(2, "leaving")];
    let (ev, st) = t.update(&list, 0);
    assert!(ev.is_empty() && st["near"] == 1, "{st}");
    let (ev, _) = t.update(&[on_track(1, "passing")], 1);
    assert_eq!(kinds(&ev), ["passing"]);
    assert_eq!(ev[0]["text"], "Northbound train passes the receiver");
}

#[test]
fn the_next_train_is_the_first_to_arrive() {
    let mut t = trains();
    let (mut a, mut b, mut c) = (
        on_track(1, "approaching"),
        on_track(2, "approaching"),
        on_track(3, "approaching"),
    );
    a["eta_s"] = Value::Null;
    a["direction"] = json!({"value": "rising"});
    b["eta_s"] = json!(900.0);
    c["locos"] = json!([{"railroad": "xx", "number": "4417"}, {"radio_id": "49aa01"}]);
    c["near"] = json!({"street": "Main St", "ms": 5});
    let (ev, st) = t.update(&[a, b, c], 0);
    assert_eq!((&st["coming"], &st["next"]["id"]), (&json!(3), &json!(3)));
    assert_eq!(st["next"]["locomotives"], json!(["XX 4417"]));
    // the front was there earlier
    assert_eq!(st["next"]["street"], Value::Null);
    assert_eq!(ev[0]["text"], "Train, about 8.5 miles away");
    assert_eq!(st["trains"].as_array().unwrap().len(), 3);
}

/// Home Assistant refuses an entity without these, or two with one ID.
#[test]
fn home_assistant_entities() {
    let (topic, msg) = discovery("homeassistant", "home/fredhub");
    assert_eq!(topic, "homeassistant/device/home_fredhub/config");
    let v: Value = serde_json::from_str(&msg).unwrap();
    assert!(v["device"]["identifiers"][0] == "home_fredhub" && v["origin"]["name"].is_string());
    let c = v["components"].as_object().unwrap();
    assert_eq!(c.len(), 5);
    let ids: std::collections::HashSet<_> = c
        .values()
        .map(|e| e["unique_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 5);
    for e in c.values() {
        assert!(e["platform"].is_string() && e["name"].is_string());
        assert!(e["state_topic"]
            .as_str()
            .unwrap()
            .starts_with("home/fredhub/"));
        assert_eq!(e["availability_topic"], "home/fredhub/status");
    }
    assert_eq!(
        c["near"]["value_template"],
        "{{ 'ON' if value_json.near > 0 else 'OFF' }}"
    );
}

#[test]
fn settings() {
    let get = |a: &[&str]| {
        let a = [&["fredhub"], a].concat();
        Config::from_args(&Args::parse_from(a))
    };
    assert!(get(&[]).unwrap().is_none());
    let c = get(&["--mqtt", "192.0.2.40"]).unwrap().unwrap();
    assert_eq!((c.broker.port, c.base.as_str()), (1883, "fredhub"));
    assert_eq!(c.discovery.as_deref(), Some("homeassistant"));
    assert_eq!(
        c.broker.will,
        Some(("fredhub/status".into(), "offline".into()))
    );
    let c = get(&["--mqtt", "b", "--mqtt-discovery", "off"]).unwrap();
    assert!(c.unwrap().discovery.is_none());
    for bad in [
        ["--mqtt-topic", "a/#"],
        ["--mqtt-password", "x"],
        ["--mqtt-discovery", "/"],
    ] {
        assert!(
            get(&[&["--mqtt", "b"], &bad[..]].concat()).is_err(),
            "{bad:?}"
        );
    }
    // not used: not checked
    assert!(get(&["--mqtt-topic", "a/#"]).unwrap().is_none());
}
