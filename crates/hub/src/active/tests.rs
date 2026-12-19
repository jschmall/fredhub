use super::*;
use crate::db::Db;
use crate::train_model::tests as tm;
use crate::train_model::{build, Inputs};
use serde_json::json;

const MIN: i64 = 60_000;
const T: i64 = tm::T0;

fn known(full: &Inputs, now: i64) -> Inputs {
    full.until(now)
}

fn geo(inp: &Inputs) -> Geo {
    Geo::new(inp.lines.clone(), inp.waysides.clone(), inp.station)
}

fn records(inp: &Inputs) -> Vec<Value> {
    build(inp)
        .into_iter()
        .enumerate()
        .map(|(i, mut r)| {
            r["id"] = json!(i as i64 + 1);
            r
        })
        .collect()
}

/// The single active train at `now` from what was known at `heard` (default: `now`).
fn at(full: &Inputs, heard: i64, now: i64) -> Option<Value> {
    let a = active(&records(&known(full, heard)), &geo(full), now);
    assert!(a.len() <= 1, "{a:#?}");
    a.into_iter().next()
}

/// A train northbound (rising mileposts) at 40 mph, head at the station (continuous MP 107)
/// at T; blocks clear 150 s after the head passes the next wayside (1.67 mi long).
fn northbound() -> Inputs {
    let mut inp = tm::inputs(vec![]);
    tm::run(&mut inp, true, 40.0, T, 150);
    inp
}

#[test]
fn life_of_a_train() {
    let full = northbound();
    // three waysides passed (a track needs three): MP 100, 102, 104 (T-4.5 min)
    assert!(at(&full, T - 5 * MIN, T - 5 * MIN).is_none());
    let a = at(&full, T - 4 * MIN, T - 4 * MIN).expect("active while approaching");
    assert_eq!(a["state"], "approaching");
    let mp = a["position"]["milepost"].as_f64().unwrap();
    assert!((mp - 104.33).abs() < 0.15, "{mp}");
    assert_eq!(a["position"]["method"], "extrapolated");
    assert_eq!(a["position"]["wiu"], format!("7{}{}01203", tm::RR, tm::LN));
    let d = a["distance_mi"].as_f64().unwrap();
    assert!((d - 2.7).abs() < 0.2, "{d}");
    let eta = a["eta_s"].as_f64().unwrap();
    assert!((eta - 240.0).abs() < 30.0, "{eta}");
    assert!(a["eta_error_s"].as_f64().unwrap() > 0.0);
    assert!(a["position"]["lat"].is_f64());
    assert_eq!(a["none"]["eot"], "not_heard_yet");
    assert_eq!(a["none"]["length"], "measured_at_station");
    // a minute out: the model's own head time is the ETA
    let a = at(&full, T - MIN, T - MIN).unwrap();
    assert_eq!(a["state"], "approaching");
    let eta = a["eta_s"].as_f64().unwrap();
    assert!((eta - 60.0).abs() < 20.0, "{eta}");
    // the head has passed, the rear not yet
    let a = at(&full, T + 30_000, T + 30_000).unwrap();
    assert_eq!(a["state"], "passing");
    assert!(a["eta_s"].is_null() && a["distance_mi"].is_null());
    let head = a["head_ms"].as_i64().unwrap();
    assert!((head - T).abs() < 15_000, "{}", head - T);
    // rear past (length from block clearing: 1.67 mi at 40 mph = 150 s after the head)
    let a = at(&full, T + 6 * MIN, T + 6 * MIN).unwrap();
    assert_eq!(a["state"], "leaving");
    let len = a["length"]["block"]["miles"].as_f64().unwrap();
    assert!((len - 1.67).abs() < 0.1, "{len}");
    let clear = a["clear_ms"].as_i64().unwrap();
    assert!((clear - (T + 150_000)).abs() < 20_000, "{}", clear - T);
    assert_eq!(a["leave_ms"].as_i64(), Some(clear + LEAVE_MS));
    assert!(a["rear_position"]["milepost"].is_f64());
    assert!(a["none"]["length"].is_null());
    // gone a few minutes after the rear cleared, although the waysides still change
    assert!(at(&full, T + 9 * MIN, T + 9 * MIN).is_none());
}

#[test]
fn a_train_that_stops_hearing_leaves_after_ten_minutes() {
    let full = northbound();
    // nothing more heard after T-4 min (last evidence: the drop at MP 104, T-4.5 min)
    assert!(at(&full, T - 4 * MIN, T + 5 * MIN).is_some());
    assert!(at(&full, T - 4 * MIN, T + 6 * MIN).is_none());
}

#[test]
fn position_stops_at_the_next_wayside() {
    let full = northbound();
    // heard up to MP 104 (T-4.5 min), then nothing: the head is not moved past MP 106
    let a = at(&full, T - 4 * MIN, T - MIN).unwrap();
    assert_eq!(a["state"], "approaching");
    let mp = a["position"]["milepost"].as_f64().unwrap();
    assert!((mp - 106.0).abs() < 1e-6, "{mp}");
}

#[test]
fn southbound_runs_the_other_way() {
    let mut full = tm::inputs(vec![]);
    tm::run(&mut full, false, 30.0, T, 150);
    let a = at(&full, T - 4 * MIN, T - 4 * MIN).unwrap();
    assert_eq!(a["state"], "approaching");
    assert_eq!(a["direction"]["value"], "south");
    assert_eq!(a["position"]["rising_mileposts"], false);
    let eta = a["eta_s"].as_f64().unwrap();
    assert!((eta - 240.0).abs() < 40.0, "{eta}");
}

#[test]
fn eot_alone_is_heard_then_leaves_at_its_closest_approach() {
    let mut full = tm::inputs(vec![]);
    full.eot.push(tm::eot(12345, T));
    let a = at(&full, T - 5 * MIN, T - 5 * MIN).unwrap();
    assert_eq!(a["state"], "heard");
    assert!(a["position"].is_null());
    let a = at(&full, T + MIN, T + MIN).unwrap();
    assert_eq!(a["state"], "leaving");
    assert_eq!(a["clear_ms"].as_i64(), Some(T));
    assert!(at(&full, T + 6 * MIN, T + 6 * MIN).is_none());
}

#[test]
fn reasons_for_missing_values() {
    // southbound at 30 mph, three waysides passed, 9 mi out: no station time yet
    let mut full = tm::inputs(vec![]);
    tm::run(&mut full, false, 30.0, T, 150);
    let recs = records(&known(&full, T - 17 * MIN));
    let r = recs.iter().find(|r| r["waysides"].is_array()).unwrap();
    assert_eq!(r["none"]["at_station"], "not_at_station");
    assert_eq!(r["none"]["speed_wayside"], "not_at_station");
    assert_eq!(r["none"]["length"], "no_wayside_speed");
    assert_eq!(r["none"]["eot"], "no_eot_presence_fits");
    let recs = records(&known(&full, T + 6 * MIN));
    let r = recs.iter().find(|r| r["waysides"].is_array()).unwrap();
    assert!(r["none"]["at_station"].is_null() && r["none"]["length"].is_null());
}

#[test]
fn locomotives_on_no_train() {
    let now = T;
    let v = |id: i64, end: i64, start: i64| OpenVisit {
        id,
        radio_id: format!("49aa0{id}"),
        railroad: Some("xx".into()),
        number: Some(format!("10{id}")),
        start_ms: start,
        end_ms: end,
        base: Some("48aa01".into()),
        bases: 1,
    };
    let visits = vec![
        v(1, now - MIN, now - 20 * MIN),
        v(2, now - 2 * MIN, now - 3 * 3_600_000),
        v(3, now - 20 * MIN, now - 30 * MIN),
    ];
    let recs = vec![
        json!({"id": 7, "parts": ["track:802-999:r:x:1", "visit:1"]}),
        json!({"id": 8, "parts": ["visit:2"]}),
    ];
    let l = loose_locos(&visits, &recs, now);
    assert_eq!(l.len(), 1, "{l:#?}");
    assert_eq!(l[0]["number"], "102");
    assert_eq!(l[0]["record_id"], 8);
    assert_eq!(l[0]["parked"], true);
    // a record of locomotive visits alone is no active train
    assert!(activate(&recs[1], &geo(&tm::inputs(vec![])), now).is_none());
}

#[test]
fn train_events_new_update_leave() {
    let full = northbound();
    let g = geo(&full);
    let mut prev = BTreeMap::new();
    let ev = |heard: i64, now: i64, prev: &mut BTreeMap<i64, (String, Value)>| {
        diff(prev, &active(&records(&known(&full, heard)), &g, now))
    };
    let e = ev(T - 4 * MIN, T - 4 * MIN, &mut prev);
    assert_eq!(e.len(), 1);
    assert_eq!(
        (e[0]["kind"].as_str(), e[0]["event"].as_str()),
        (Some("train"), Some("new"))
    );
    assert_eq!(e[0]["record"]["state"], "approaching");
    // nothing new, a second later: no message
    assert!(ev(T - 4 * MIN, T - 4 * MIN + 1_000, &mut prev).is_empty());
    // a new wayside: an update
    let e = ev(T - 90_000, T - 90_000, &mut prev);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["event"], "update");
    let e = ev(T + 30_000, T + 30_000, &mut prev);
    assert_eq!(e[0]["record"]["state"], "passing");
    let e = ev(T + 9 * MIN, T + 9 * MIN, &mut prev);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0]["event"], "leave");
    assert_eq!(e[0]["record"]["state"], "passing");
    assert!(prev.is_empty());
}

#[test]
fn fast_update_keeps_the_record_and_its_id() {
    let full = northbound();
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    // a record from hours before, outside the fast window: left alone
    let old = json!({"anchor_ms": T - 5 * 3_600_000, "parts": ["eot:1:2"],
        "span": {"start_ms": T - 5 * 3_600_000, "end_ms": T - 5 * 3_600_000}});
    let day = 86_400_000;
    let mut first = records(&known(&full, T - 4 * MIN));
    first.push(old);
    d.store_train_records(T - 4 * MIN - day, T + 3_600_000, &first)
        .unwrap();
    let id = d
        .train_records(0, 10)
        .unwrap()
        .iter()
        .find(|r| r["waysides"].is_array())
        .and_then(|r| r["id"].as_i64())
        .unwrap();
    // the fast update rebuilds the last 3 h only
    for now in [T - 90_000, T + 30_000, T + 6 * MIN] {
        let recs = records(&known(&full, now));
        d.store_train_records(now - 3 * 3_600_000, now + 3_600_000, &recs)
            .unwrap();
        let all = d.train_records(0, 10).unwrap();
        assert_eq!(all.len(), 2, "{all:#?}");
        let t = all.iter().find(|r| r["waysides"].is_array()).unwrap();
        assert_eq!(t["id"].as_i64(), Some(id));
        let n = known(&full, now).changes.len();
        assert!(n > 0);
    }
    let all = d.train_records(0, 10).unwrap();
    let t = all.iter().find(|r| r["waysides"].is_array()).unwrap();
    assert!(t["length"]["block"]["miles"].is_f64());
    let (trains, _) = d.live_now(T + 6 * MIN, full.station).unwrap();
    // no line data in this database: no position, but the state from the head time
    assert_eq!(trains.len(), 1);
    assert_eq!(trains[0]["state"], "leaving");
}

#[test]
fn milepost_back_from_continuous() {
    let l = tm::line(vec![(288.72, 295.67)]);
    for mp in [250.0, 288.0, 295.67, 296.23, 310.0] {
        assert!((l.uncont(l.cont(mp)) - mp).abs() < 1e-9, "{mp}");
    }
}
