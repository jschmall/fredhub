use super::*;
use crate::db::Db;
use crate::train_model::tests as tm;
use crate::train_model::{build, Change, Inputs, Wayside};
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

/// It passed at T, stopped near the receiver and was last heard there at T + 25 min.
#[test]
fn a_train_that_stopped_here_stays_until_it_is_not_heard() {
    let mut full = tm::inputs(vec![]);
    let mut e = tm::eot(12345, T);
    e.train.end_ms = T + 40 * MIN; // a repeater, or commands to it, are heard longer
    full.eot.push(e);
    let mut r = records(&full).remove(0);
    let state = |r: &Value, now| activate(r, &geo(&full), now);
    assert!(state(&r, T + 31 * MIN).is_none());
    r["nearby"] = json!({"stopped_ms": T + 6 * MIN, "last_ms": T + 25 * MIN});
    let a = state(&r, T + 31 * MIN).unwrap();
    assert_eq!(a["state"], "heard");
    assert_eq!(a["clear_ms"].as_i64(), Some(T));
    assert!(a["leave_ms"].is_null());
    assert!(state(&r, T + 34 * MIN).is_some());
    assert!(state(&r, T + 35 * MIN).is_none());
}

/// The same with signal sites (issue: it was gone from 5 minutes after the rear passed until it
/// counted as parked, 30 minutes after the stop).
#[test]
fn a_train_with_signals_that_stopped_here_stays_until_it_is_parked() {
    let mut full = northbound();
    let mut e = tm::eot(12345, T + 150_000);
    e.train.end_ms = T + 60 * MIN;
    full.eot.push(e);
    // the head stops 3.5 min after it passed the station, before the next signals
    let stop = T + 210_000;
    full.changes.retain(|c| c.ts_ms <= stop);
    let base = records(&full).remove(0);
    assert!(base["eot"].is_object() && !base["waysides"].as_array().unwrap().is_empty());
    let g = geo(&full);
    let state = |r: &Value, now| activate(r, &g, now);
    // heard, but not near the receiver: it leaves as before
    assert!(state(&base, T + 20 * MIN).is_none());
    // `nearby` and `parked` at `now`, as the hub reads them from the frames
    let standing = |now: i64| {
        let mut r = base.clone();
        r["nearby"] = json!({"stopped_ms": stop, "last_ms": now});
        r["parked"] = json!({"since_ms": stop, "last_ms": now});
        r
    };
    let mut place = None;
    for m in 5..=33 {
        let now = T + m * MIN;
        let a = state(&standing(now), now).unwrap_or_else(|| panic!("gone after {m} min"));
        assert_eq!(a["state"], "heard", "{m}");
        assert_eq!(a["nearby"]["stopped_ms"].as_i64(), Some(stop));
        assert!(a["parked"].is_null() && a["leave_ms"].is_null(), "{m}");
        // it stands: its place does not move on
        let mp = a["position"]["mp_cont"].as_f64().expect("a place");
        assert_eq!(*place.get_or_insert(mp), mp, "{m}");
    }
    // then it is parked, at the same place
    let now = stop + STILL_MS;
    let a = state(&standing(now), now).unwrap();
    assert_eq!(a["parked"]["since_ms"].as_i64(), Some(stop));
    assert_eq!(a["position"]["mp_cont"].as_f64(), place);

    // it moves again after 10 minutes: on the list, but its place is not known
    let now = T + 15 * MIN;
    let mut r = standing(now);
    r["parked"] = Value::Null;
    let a = state(&r, now).expect("it is heard near the receiver");
    assert_eq!(a["none"]["position"], "moved_after_stop");
    assert!(a["position"].is_null());
    // ... until it passes a signal: then it is a train that left
    let ws = r["waysides"].as_array_mut().unwrap();
    ws.last_mut().unwrap()["head_ms"] = json!(now - MIN);
    assert!(state(&r, now).is_none());
    // and not heard near the receiver for 10 minutes: gone
    let mut r = standing(T + 10 * MIN);
    r["parked"] = Value::Null;
    assert!(state(&r, T + 20 * MIN).is_none());
}

/// From stored messages: the live list works out `nearby` itself.
#[test]
fn live_list_keeps_a_stopped_train() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    // passes at minute 10, stands from minute 14 on; a repeater copies each message
    for i in 0..31i64 {
        let rf = match i {
            10 => -10.0,
            14.. => -25.0,
            _ => -40.0,
        };
        for (repeater, rf) in [(false, rf), (true, -40.0)] {
            let msg = json!({"type": "eot", "freq_offset_hz": 100.0, "rf_dbfs": rf, "repeater": repeater,
                "eot": {"unit_addr": 12345, "pressure_psig": 80, "motion": i < 14}});
            db.insert(T + i * MIN, msg).unwrap();
        }
    }
    let db = std::sync::Mutex::new(db);
    let now = T + 31 * MIN;
    let full = crate::train_model::Update::Full;
    crate::train_model::update(&db, full, now, 15 * MIN, &[], None).unwrap();
    let live = |now| {
        db.lock()
            .unwrap()
            .live_now(now, None, None, crate::active::APPROACH_MAX_MI)
            .unwrap()
            .0
    };
    let a = live(now);
    assert_eq!(a.len(), 1, "{a:#?}");
    assert_eq!(a[0]["nearby"]["stopped_ms"].as_i64(), Some(T + 14 * MIN));
    assert_eq!(a[0]["nearby"]["last_ms"].as_i64(), Some(T + 30 * MIN));
    assert!(live(T + 40 * MIN).is_empty());
}

/// A rear device that stands from minute `stop` on; `motion_at`: one more frame with motion.
fn standing(stop: i64, minutes: i64, skip: std::ops::Range<i64>, motion_at: i64) -> Vec<Value> {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for i in (0..=minutes).filter(|i| !skip.contains(i)) {
        let msg = json!({"type": "eot", "freq_offset_hz": 100.0, "rf_dbfs": -40.0,
            "eot": {"unit_addr": 12345, "pressure_psig": 80, "motion": i < stop || i == motion_at}});
        db.insert(T + i * MIN, msg).unwrap();
        // commands to the device do not say that it stands or moves
        let hot = json!({"type": "hot", "hot": {"unit_addr": 12345, "command": "status_request"}});
        db.insert(T + i * MIN + 5_000, hot).unwrap();
    }
    let db = std::sync::Mutex::new(db);
    let now = T + minutes * MIN + 10_000;
    let full = crate::train_model::Update::Full;
    crate::train_model::update(&db, full, now, 30 * MIN, &[], None).unwrap();
    let live = db
        .lock()
        .unwrap()
        .live_now(now, None, None, crate::active::APPROACH_MAX_MI)
        .unwrap()
        .0;
    live
}

#[test]
fn a_rear_device_without_motion_for_30_minutes_is_parked() {
    // stopped at minute 10: not parked after 29 minutes, parked after 30
    assert!(standing(10, 39, 0..0, -1)
        .iter()
        .all(|t| t["parked"].is_null()));
    let a = standing(10, 40, 0..0, -1);
    assert_eq!(a.len(), 1, "{a:#?}");
    assert_eq!(a[0]["state"], "heard");
    assert_eq!(a[0]["parked"]["since_ms"].as_i64(), Some(T + 10 * MIN));
    assert_eq!(a[0]["parked"]["last_ms"].as_i64(), Some(T + 40 * MIN));
    assert!(a[0]["leave_ms"].is_null());
    // it moves again: not parked at once
    assert!(standing(10, 60, 0..0, 60)
        .iter()
        .all(|t| t["parked"].is_null()));
    // it never moved while fredhub heard it: on the list only when parked
    assert!(standing(0, 29, 0..0, -1).is_empty());
    let a = standing(0, 31, 0..0, -1);
    assert_eq!(a[0]["eot"]["kind"], "idle");
    assert_eq!(a[0]["parked"]["since_ms"].as_i64(), Some(T));
    // a silence of more than 10 minutes: it can have moved, so the time starts again
    assert!(standing(0, 45, 15..30, -1).is_empty());
    let a = standing(0, 62, 15..30, -1);
    assert_eq!(a[0]["parked"]["since_ms"].as_i64(), Some(T + 30 * MIN));
}

/// The live list `after` minutes after the last EOT message of minute 40. HOT commands to the
/// device start 5 minutes before its first message and do not stop.
fn only_hot_after(after: i64, motion: impl Fn(i64) -> bool) -> Vec<Value> {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for i in -5..=40 + after {
        if (0..=40).contains(&i) {
            let msg = json!({"type": "eot", "freq_offset_hz": 100.0, "rf_dbfs": -40.0,
                "eot": {"unit_addr": 12345, "pressure_psig": 80, "motion": motion(i)}});
            db.insert(T + i * MIN, msg).unwrap();
        }
        let hot = json!({"type": "hot", "hot": {"unit_addr": 12345, "command": "status_request"}});
        db.insert(T + i * MIN - 5_000, hot).unwrap();
    }
    let db = std::sync::Mutex::new(db);
    let now = T + (40 + after) * MIN;
    let full = crate::train_model::Update::Full;
    crate::train_model::update(&db, full, now, 30 * MIN, &[], None).unwrap();
    let db = db.lock().unwrap();
    // the record itself goes on: history and grouping count the commands
    let end = db.train_records(0, 10).unwrap()[0]["eot"]["end_ms"].as_i64();
    assert_eq!(end, Some((now - 5_000).max(T + 40 * MIN)));
    let live = db.live_now(now, None, None, crate::active::APPROACH_MAX_MI);
    live.unwrap().0
}

#[test]
fn commands_to_a_silent_rear_device_do_not_keep_the_train() {
    // it moved in its last message
    let a = only_hot_after(9, |_| true);
    assert_eq!(a.len(), 1, "{a:#?}");
    assert_eq!(a[0]["last_ms"].as_i64(), Some(T + 40 * MIN));
    let e = &a[0]["eot"];
    assert_eq!(e["first_ms"].as_i64(), Some(T));
    assert_eq!(e["heard_ms"].as_i64(), Some(T + 40 * MIN));
    assert_eq!(e["motion"], true);
    for after in [10, 60, 5 * 60] {
        assert!(only_hot_after(after, |_| true).is_empty(), "{after}");
    }
    // parked, after it moved and without any motion: not back as a usual train
    for start in [5, 0] {
        let a = only_hot_after(9, |i| i < start);
        assert_eq!(a[0]["parked"]["last_ms"].as_i64(), Some(T + 40 * MIN));
        assert_eq!(a[0]["eot"]["motion"], false);
        for after in [10, 60] {
            assert!(only_hot_after(after, |i| i < start).is_empty(), "{after}");
        }
    }
}

/// Signals keep a train on the list after its rear device is silent: the card tells when it was heard.
#[test]
fn an_old_record_does_not_take_the_messages_of_the_next_one() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for (i, motion) in [(0, true), (5, false), (60, true)] {
        let msg = json!({"type": "eot", "eot": {"unit_addr": 12345, "pressure_psig": 80, "motion": motion}});
        db.insert(T + i * MIN, msg).unwrap();
    }
    let mut r = json!({"eot": {"unit_addr": 12345, "start_ms": T, "end_ms": T + 6 * MIN}});
    db.add_heard(&mut r, T + 61 * MIN).unwrap();
    assert_eq!(r["eot"]["heard_ms"].as_i64(), Some(T + 5 * MIN));
    assert_eq!(r["eot"]["motion"], false);
    let mut r = json!({"id": 1});
    db.add_heard(&mut r, T).unwrap();
    assert_eq!(r, json!({"id": 1}));
}

/// The live list at the last minute for a rear device that passes at minute 5 and says each minute whether it moves.
fn device(minutes: i64, motion: impl Fn(i64) -> bool) -> Vec<Value> {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for i in 0..=minutes {
        // strongest when it passes, then far weaker: `nearby` does not keep it
        let rf = if i == 5 { -10.0 } else { -45.0 };
        let msg = json!({"type": "eot", "freq_offset_hz": 100.0, "rf_dbfs": rf, "repeater": false,
            "eot": {"unit_addr": 12345, "pressure_psig": 80, "motion": motion(i)}});
        db.insert(T + i * MIN, msg).unwrap();
    }
    let db = std::sync::Mutex::new(db);
    let now = T + minutes * MIN + 10_000;
    let full = crate::train_model::Update::Full;
    crate::train_model::update(&db, full, now, 30 * MIN, &[], None).unwrap();
    let live = db
        .lock()
        .unwrap()
        .live_now(now, None, None, crate::active::APPROACH_MAX_MI)
        .unwrap()
        .0;
    live
}

#[test]
fn a_train_that_moves_again_stays_while_it_is_heard() {
    // it passed at minute 5, stands from 10 to 49, then moves
    let a = device(75, |i| !(10..50).contains(&i));
    assert_eq!(a.len(), 1, "{a:#?}");
    assert!(a[0]["parked"].is_null());
    assert_eq!(a[0]["state"], "heard");
    assert_eq!(a[0]["was_parked"]["since_ms"].as_i64(), Some(T + 10 * MIN));
    assert_eq!(a[0]["was_parked"]["last_ms"].as_i64(), Some(T + 49 * MIN));
    assert!(a[0]["leave_ms"].is_null());
    // a train that stood for less than 30 minutes, or not at all, leaves as before
    assert!(device(75, |i| !(10..35).contains(&i)).is_empty());
    assert!(device(75, |_| true).is_empty());
}

#[test]
fn a_long_stop_does_not_undo_that_a_train_moved() {
    // 10 of 131 messages with motion
    let a = device(130, |i| i < 10);
    assert_eq!(a.len(), 1, "{a:#?}");
    assert_eq!(a[0]["eot"]["kind"], "train");
    assert_eq!(a[0]["parked"]["since_ms"].as_i64(), Some(T + 10 * MIN));
    // one message with motion after the stop does not take an idle device off the list
    let a = device(130, |i| i == 129);
    assert_eq!(a[0]["eot"]["kind"], "idle");
    assert!(a[0]["parked"].is_null() && a[0]["was_parked"].is_object());
    // single messages with motion are no movement
    let a = device(130, |i| i == 20 || i == 60);
    assert_eq!(a[0]["eot"]["kind"], "idle");
    assert_eq!(device(130, |_| false)[0]["eot"]["kind"], "idle");
}

#[test]
fn a_parked_train_stays_where_it_stopped() {
    // southbound at 30 mph, 2 mi out at T - 4 min; the rear device stands from then on
    let mut full = tm::inputs(vec![]);
    tm::run(&mut full, false, 30.0, T, 150);
    let stop = T - 4 * MIN;
    let before = at(&full, stop, stop).unwrap();
    let mut r = records(&known(&full, stop)).remove(0);
    let now = stop + 45 * MIN;
    let state = |r: &Value| activate(r, &geo(&full), now);
    assert!(state(&r).is_none(), "not heard for 45 minutes");
    r["parked"] = json!({"since_ms": stop, "last_ms": now - MIN});
    let a = state(&r).unwrap();
    assert_eq!(a["state"], "heard");
    assert_eq!(a["position"]["milepost"], before["position"]["milepost"]);
    assert_eq!(a["position"]["error_mi"], before["position"]["error_mi"]);
    assert_eq!(a["distance_mi"], before["distance_mi"]);
    for k in ["eta_s", "eta_ms", "eta_error_s", "hidden", "leave_ms"] {
        assert!(a[k].is_null(), "{k}");
    }
    assert_eq!(a["last_ms"].as_i64(), Some(now - MIN));
    // the front passed a signal long after the rear stopped: not one parked train
    let head = r["waysides"].as_array().unwrap();
    let head = head.iter().filter_map(|w| w["head_ms"].as_i64()).max();
    r["parked"]["since_ms"] = json!(head.unwrap() - 6 * MIN);
    assert!(state(&r).is_none());
    // the device is not heard for 10 minutes: gone
    r["parked"] = json!({"since_ms": stop, "last_ms": now - 10 * MIN});
    assert!(state(&r).is_none());
}

/// A crossing with this street at a milepost of the test line, `north_m` beside it.
fn street(g: &Geo, id: &str, name: &str, mp: f64, north_m: f64) -> crate::crossings::Crossing {
    let (lat, lon) = lat_lon(&g.points(0), mp).unwrap();
    serde_json::from_value(json!({"id": id, "lat": lat + north_m / 111_195.0, "lon": lon, "street": name,
        "highway": null, "city": "Example City", "railroad": "XR", "road": true, "estimated": false}))
    .unwrap()
}

#[test]
fn a_known_place_has_the_street_of_the_nearest_crossing() {
    let full = northbound();
    let mut g = geo(&full);
    let list = |g: &Geo, v: &[(&str, &str, f64, f64)]| {
        let c = v.iter().map(|x| street(g, x.0, x.1, x.2, x.3)).collect();
        Some(Arc::new(Crossings {
            fetched_ms: 0,
            radius_m: 25_000.0,
            lat: 0.0,
            lon: 0.0,
            corridor: Vec::new(),
            crossings: c,
        }))
    };
    let near = |g: &Geo, now: i64| {
        let a = active(&records(&known(&full, now)), g, now);
        assert_eq!(a.len(), 1);
        (a[0]["position"].clone(), a[0]["near"].clone())
    };
    // the head passes MP 104 at T - 4.5 min
    let pass = T - 270_000;
    let (at_signal, later) = (pass + 5_000, pass + 60_000);
    assert!(near(&g, at_signal).1.is_null(), "no list, no name");
    g.crossings = list(
        &g,
        &[
            ("000001A", "Main St", 104.0, 60.0),
            ("000002B", "Oak Ave", 104.0, 300.0),
            ("000003C", "Mall Entrance", 104.0, 0.0),
        ],
    );
    // known well: the street now
    let (p, n) = near(&g, at_signal);
    assert!(p["error_mi"].as_f64().unwrap() <= 0.3, "{p}");
    assert_eq!(
        n,
        json!({"street": "Main St", "city": "Example City", "crossing": "000001A", "ms": null})
    );
    // moved on: not known well, so the street of the signal, with its time
    let (p, n) = near(&g, later);
    assert!(p["error_mi"].as_f64().unwrap() > 0.3, "{p}");
    assert_eq!(n["street"], "Main St");
    assert_eq!(n["ms"], p["wayside_ms"]);
    // a crossing where the hub only thinks that the train is: no name
    let mp = p["mp_cont"].as_f64().unwrap();
    g.crossings = list(&g, &[("000004D", "Far Rd", mp, 0.0)]);
    assert!(near(&g, later).1.is_null());
    // too far from the signal
    g.crossings = list(&g, &[("000005E", "Hill Rd", 104.0, 600.0)]);
    assert!(near(&g, at_signal).1.is_null());
    // a signal without a position of its own: its place is a guess
    let c = list(&g, &[("000001A", "Main St", 104.0, 0.0)]);
    let mut inp = full.clone();
    for w in inp
        .waysides
        .iter_mut()
        .filter(|w| w.milepost == Some(104.0))
    {
        w.lat = None;
    }
    let mut g2 = geo(&inp);
    g2.crossings = c;
    assert!(near(&g2, at_signal).1.is_null());
    // a train that only its rear device shows has no place: no name, also with a crossing here
    g.crossings = list(&g, &[("000006F", "Main St", 107.0, 0.0)]);
    let r = json!({"id": 1, "kind": "train", "waysides": [], "parts": ["eot:1:1"],
        "eot": {"kind": "train", "unit_addr": 1, "start_ms": T - MIN, "end_ms": T}});
    let a = active(&[r], &g, T);
    assert_eq!(a.len(), 1);
    assert!(a[0]["position"].is_null() && a[0]["near"].is_null());
}

#[test]
fn a_train_that_stopped_before_the_station_goes_on_from_there() {
    // southbound at 30 mph, past the last signal before the station when it stops for 45 minutes
    let mut full = tm::inputs(vec![]);
    tm::run(&mut full, false, 30.0, T, 150);
    let stop = T - 100_000;
    let before = at(&full, stop, stop).unwrap();
    let mut r = records(&known(&full, stop)).remove(0);
    let go = stop + 45 * MIN;
    let mut state = |now: i64| {
        r["was_parked"] = json!({"since_ms": stop, "last_ms": go, "heard_ms": now});
        activate(&r, &geo(&full), now)
    };
    // the time of the stop does not count: a quarter mile in 30 seconds
    let a = state(go + 30_000).unwrap();
    assert_eq!(a["state"], "approaching");
    let mi = |r: &Value| r["distance_mi"].as_f64().unwrap();
    assert!((mi(&before) - mi(&a) - 0.25).abs() < 0.11, "{a:#?}");
    assert!(a["eta_s"].as_f64().unwrap() > 40.0 && a["hidden"].is_null());
    assert_eq!(a["was_parked"]["last_ms"].as_i64(), Some(go));
    // it passes the station after the stop, not during it
    let a = state(go + 3 * MIN).unwrap();
    assert_eq!(a["state"], "passing");
    let head = a["head_ms"].as_i64().unwrap();
    assert!((head - (T + 45 * MIN)).abs() < MIN, "{}", head - go);
    // no signal change where one was due: the place is not known, but the train is heard
    let a = state(go + 60 * MIN).unwrap();
    assert_eq!(a["state"], "heard");
    assert_eq!(a["none"]["position"], "moved_after_stop");
    assert!(a["position"].is_null() && a["eta_s"].is_null() && a["leave_ms"].is_null());
    // the device is not heard for 10 minutes: gone
    r["was_parked"]["heard_ms"] = json!(go + 50 * MIN);
    assert!(activate(&r, &geo(&full), go + 60 * MIN).is_none());
    // a signal changed during the stop: it stays when it moves again, but that signal does not place it
    r["was_parked"] = json!({"since_ms": stop - 60 * MIN, "last_ms": go, "heard_ms": go});
    let a = activate(&r, &geo(&full), go).unwrap();
    assert_eq!(a["state"], "heard");
    assert!(a["position"].is_null());
}

#[test]
fn a_front_that_went_on_without_the_rear_gives_no_place() {
    // the train passed the station; its rear stood while signals further on changed
    let mut full = tm::inputs(vec![]);
    tm::run(&mut full, false, 30.0, T, 150);
    let now = T + 20 * MIN;
    let mut r = records(&known(&full, now)).remove(0);
    let last = heads(&r).max().unwrap();
    assert!(last > T + 6 * MIN, "a signal after the station");
    let stop = |since: i64, last: i64, heard: i64| json!({"since_ms": since, "last_ms": last, "heard_ms": heard});
    let no_place = |a: &Value| {
        assert_eq!(a["state"], "heard");
        assert_eq!(a["none"]["position"], "front_without_rear");
        assert!(a["position"].is_null() && a["near"].is_null() && a["rear_position"].is_null());
    };
    // the front passed its last signal before the stop, or in its first minutes: the place stays
    for since in [last + MIN, last - 4 * MIN] {
        r["was_parked"] = stop(since, now - MIN, now);
        let a = activate(&r, &geo(&full), now).unwrap();
        assert!(a["position"].is_object(), "{a:#?}");
    }
    // during the stop: that front is not with this rear device
    r["was_parked"] = stop(last - 6 * MIN, now - MIN, now);
    no_place(&activate(&r, &geo(&full), now).unwrap());
    // the same while it stands again after an earlier stop, also when that is not long yet
    r["was_parked"] = stop(T - 90 * MIN, T - 50 * MIN, now);
    r["parked"] = json!({"since_ms": last - 6 * MIN, "last_ms": now});
    no_place(&activate(&r, &geo(&full), now).unwrap());
    // the next signal after the stop: the front and the rear are together again
    r["parked"] = Value::Null;
    r["was_parked"] = stop(last - 40 * MIN, last - MIN, now);
    assert!(activate(&r, &geo(&full), now).unwrap()["position"].is_object());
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
        kept: false,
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
    let (trains, _) = d
        .live_now(
            T + 6 * MIN,
            full.station,
            None,
            crate::active::APPROACH_MAX_MI,
        )
        .unwrap();
    // no line data in this database: no position, but the state from the head time
    assert_eq!(trains.len(), 1);
    assert_eq!(trains[0]["state"], "leaving");
}

#[test]
fn milepost_back_from_continuous() {
    let l = tm::line(vec![(130.40, 137.15)]); // made-up equation
    for mp in [100.0, 130.0, 137.15, 138.00, 160.0] {
        assert!((l.uncont(l.cont(mp)) - mp).abs() < 1e-9, "{mp}");
    }
}

/// More waysides on the test line: (group, continuous milepost), each clear an hour before T.
fn add_waysides(inp: &mut Inputs, ws: &[(i64, f64)]) {
    for &(g, mp) in ws {
        let wiu = format!("7{}{}{g:03}03", tm::RR, tm::LN);
        inp.waysides.push(Wayside {
            wiu: wiu.clone(),
            railroad: tm::RR,
            line: tm::LN,
            group: g,
            name: None,
            milepost: Some(mp),
            lat: Some(tm::lat_of(mp)),
            lon: Some(tm::LON),
            error_m: Some(160.0),
            switches: Some(0),
        });
        inp.changes.push(Change {
            wiu,
            ts_ms: T - 3 * 3_600_000,
            signals: vec![3, 3],
            ..Default::default()
        });
    }
}

/// The signal facing `rising` drops at wayside group `g` at `t` (a head passing it).
fn drop(inp: &mut Inputs, g: i64, rising: bool, t: i64) {
    let mut s = vec![3, 3];
    s[usize::from(rising)] = 15;
    inp.changes.push(Change {
        wiu: format!("7{}{}{g:03}03", tm::RR, tm::LN),
        ts_ms: t,
        signals: s,
        ..Default::default()
    });
}

#[test]
fn a_train_far_out_is_hidden_until_it_comes_closer() {
    // southbound at 40 mph from MP 140, head at the station (MP 107) at T
    let mut full = tm::inputs(vec![]);
    add_waysides(
        &mut full,
        &(21..=30)
            .map(|g| (g, 100.0 + 2.0 * (g - 10) as f64))
            .collect::<Vec<_>>(),
    );
    for g in (10..=30).rev() {
        let mp = 100.0 + 2.0 * (g - 10) as f64;
        drop(
            &mut full,
            g,
            false,
            T - ((mp - 107.0) / 40.0 * 3_600_000.0) as i64,
        );
    }
    // 25 mi out: approaching, but too far to show; the reason says so
    let a = at(&full, T - 37 * MIN, T - 37 * MIN).expect("listed");
    assert_eq!(a["state"], "approaching");
    assert_eq!(a["hidden"], "too_far");
    assert_eq!(a["none"]["position"], "too_far");
    assert!(a["distance_mi"].as_f64().unwrap() > APPROACH_MAX_MI);
    // shown with FREDHUB_LIVE_DISTANCE_MI=30, and not with 20
    let wide = |mi: f64| {
        let mut g = geo(&full);
        g.max_mi = mi;
        let recs = records(&known(&full, T - 37 * MIN));
        active(&recs, &g, T - 37 * MIN)[0]["hidden"].clone()
    };
    assert!(wide(30.0).is_null());
    assert_eq!(wide(20.0), "too_far");
    // 10 mi out: shown
    let a = at(&full, T - 15 * MIN, T - 15 * MIN).unwrap();
    assert_eq!(a["state"], "approaching");
    assert!(
        a["hidden"].is_null() && a["none"]["position"].is_null(),
        "{a:#}"
    );
}

#[test]
fn a_track_that_does_not_come_closer_is_hidden() {
    // waysides of a yard 5-6 mi out whose groups run on while their mileposts do not: a
    // "southbound" track that drops a wayside every 6 minutes for an hour without closing in
    let mut full = tm::inputs(vec![]);
    let yard: Vec<(i64, f64)> = (0..10)
        .map(|k| (60 - k, 112.6 - 0.05 * k as f64 + 0.3 * (k % 2) as f64))
        .collect();
    add_waysides(&mut full, &yard);
    for (k, (g, _)) in yard.iter().enumerate() {
        drop(&mut full, *g, false, T - 60 * MIN + k as i64 * 6 * MIN);
    }
    let now = T - 60 * MIN + 9 * 6 * MIN + 30_000;
    let a = at(&full, now, now).expect("listed");
    assert_eq!(a["state"], "approaching", "{a:#}");
    assert_eq!(a["hidden"], "not_closing");
    assert_eq!(a["none"]["position"], "not_closing");
    // a real train 5 mi out, closing at speed, is not held
    let full = northbound();
    let a = at(&full, T - 4 * MIN, T - 4 * MIN).unwrap();
    assert!(a["hidden"].is_null());
}

#[test]
fn eta_of_a_slowing_train_is_within_its_error() {
    // northbound legs at 60, 50, 40 mph, then 30 mph from MP 106 to the station (MP 107)
    let mut full = tm::inputs(vec![]);
    let t100 = T - 10 * MIN;
    let t102 = t100 + (2.0 / 60.0 * 3_600_000.0) as i64;
    let t104 = t102 + (2.0 / 50.0 * 3_600_000.0) as i64;
    let t106 = t104 + (2.0 / 40.0 * 3_600_000.0) as i64;
    let head = t106 + (1.0 / 30.0 * 3_600_000.0) as i64;
    for (g, t) in [(10, t100), (11, t102), (12, t104), (13, t106)] {
        drop(&mut full, g, true, t);
    }
    let now = t106 + 5_000;
    let a = at(&full, now, now).unwrap();
    assert_eq!(a["state"], "approaching");
    let (eta, err) = (
        a["eta_s"].as_f64().unwrap(),
        a["eta_error_s"].as_f64().unwrap(),
    );
    let off = (now as f64 / 1000.0 + eta) - head as f64 / 1000.0;
    assert!(
        off.abs() <= err,
        "ETA {off:+.0} s from the head, error ±{err} s"
    );
    // fitted over the last three waysides (44 mph), not the whole track (49 mph): later
    let whole = 6.0 / ((t106 - t100) as f64 / 3_600_000.0);
    let eta_whole = (1.0 / whole * 3600.0) - 5.0;
    assert!(eta > eta_whole + 3.0, "{eta} vs {eta_whole}");
    // the head passes by extrapolation: passing about when it reaches MP 107
    let a = at(&full, now, head + 10_000).unwrap();
    assert_eq!(a["state"], "passing");
    assert_eq!(a["head_method"], "extrapolated");
    assert!((a["head_ms"].as_i64().unwrap() - head).abs() < 45_000);
}

/// The station is on two lines: a train on the farther one gets a distance and an ETA too.
#[test]
fn a_train_on_the_second_line_approaches() {
    let mut inp = tm::inputs(vec![]);
    tm::run(&mut inp, true, 40.0, T, 150);
    // the line of the train, 1.5 km east, and a line without trains at its old place
    let old = inp.waysides.clone();
    for w in &mut inp.waysides {
        w.lon = Some(w.lon.unwrap() + 0.0176);
    }
    let mut l = inp.lines[0].clone();
    l.line = 888;
    inp.lines.push(l);
    inp.waysides.extend(old.into_iter().map(|w| Wayside {
        wiu: format!("x{}", w.wiu),
        line: 888,
        ..w
    }));
    let at = |t: i64| {
        let i = inp.until(t);
        let g = Geo::new(i.lines.clone(), i.waysides.clone(), i.station);
        assert_eq!(g.stations.len(), 2);
        assert_eq!(g.lines[g.stations[0].line].line, 888);
        let a = active(&build(&i), &g, t);
        assert_eq!(a.len(), 1);
        a[0].clone()
    };
    let a = at(T - 4 * MIN);
    assert_eq!(a["state"], "approaching", "{a:#}");
    assert!((a["distance_mi"].as_f64().unwrap() - 2.7).abs() < 0.5);
    assert!(a["eta_s"].is_number());
    assert_eq!(at(T + MIN)["state"], "passing");
}

/// What the live list showed on a private copy of a database, step by step: each record is built
/// from the data up to that time only, as in a running hub. No hub, no network.
/// `FREDHUB_PARKED_DB=copy.sqlite FREDHUB_STATION=lat,lon FREDHUB_PARKED_OUT=file.jsonl`, and
/// `FREDHUB_PARKED_DAYS` (7), `FREDHUB_PARKED_STEP_S` (300). One line for each step, for a comparison
/// of two versions; the output has real units and places.
#[test]
#[ignore]
fn prod_live() {
    use std::io::Write;
    let var = |k: &str| std::env::var(k).ok();
    let (Some(path), Some(out)) = (var("FREDHUB_PARKED_DB"), var("FREDHUB_PARKED_OUT")) else {
        eprintln!("SKIP: FREDHUB_PARKED_DB or FREDHUB_PARKED_OUT not set");
        return;
    };
    let station = var("FREDHUB_STATION").and_then(|s| {
        let (a, b) = s.split_once(',')?;
        a.trim().parse().ok().zip(b.trim().parse().ok())
    });
    let num = |k: &str, d: i64| var(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let step = num("FREDHUB_PARKED_STEP_S", 300) * 1000;
    let newest = "SELECT MAX(ts_ms) FROM frames";
    let end: i64 = Db::open(&path, 120_000)
        .unwrap()
        .conn
        .query_row(newest, [], |r| r.get(0))
        .unwrap();
    let from = end - num("FREDHUB_PARKED_DAYS", 7) * 1440 * MIN;
    let times: Vec<i64> = (from..=end).step_by(step as usize).collect();
    let list = |db: &Db, t: i64| {
        let mut inp = db
            .train_inputs(t - 360 * MIN, t, 360 * MIN, 15 * MIN, &[], station)
            .unwrap()
            .until(t);
        for e in &mut inp.eot {
            let pts = db
                .unit_points(e.train.unit_addr, e.train.start_ms, t.min(e.train.end_ms))
                .unwrap();
            let own: Vec<_> = pts.iter().filter(|p| !p.hot).collect();
            let pass = crate::db::Pass {
                id: 1,
                unit_addr: e.train.unit_addr,
                station: None,
                start_ms: e.train.start_ms,
                end_ms: pts.last().map_or(t, |p| p.ts_ms),
                frames: own.len() as i64,
                min_pressure: None,
                max_pressure: None,
                last_pressure: None,
                moving_frames: own.iter().filter(|p| p.motion).count() as i64,
                hot_frames: (pts.len() - own.len()) as i64,
                clean_frames: 0,
            };
            e.train = trains::group(&[pass], 15 * MIN).remove(0);
            e.train.settle(&pts);
            let a = trains::analyse(&pts, e.train.kind, &[]);
            (e.closest, e.fits) = (a.closest, a.fits);
        }
        let mut recs = records(&inp);
        for r in &mut recs {
            db.add_heard(r, t).unwrap();
            db.add_nearby(r, t).unwrap();
            db.add_parked(r, t).unwrap();
        }
        let g = Geo::new(inp.lines, inp.waysides, station);
        let a = active(&recs, &g, t);
        // rear devices heard now that no active train has
        let ids: Vec<_> = a.iter().map(|r| &r["parts"]).collect();
        let off = recs.iter().filter(|r| {
            let end = r["eot"]["end_ms"].as_i64();
            end.is_some_and(|e| t - e < ACTIVE_MS) && !ids.contains(&&r["parts"])
        });
        let off: Vec<Value> = off
            .map(|r| {
                json!({"parts": r["parts"], "unit": r["unit_addr"], "kind": r["eot"]["kind"],
                    "parked": r["parked"], "was_parked": r["was_parked"],
                    "heads": heads(r).collect::<Vec<_>>()})
            })
            .collect();
        json!({"t": t, "off": off, "trains": a.iter().map(|r| json!({
            "parts": r["parts"], "unit": r["unit_addr"], "kind": r["eot"]["kind"], "state": r["state"],
            "hidden": r["hidden"], "parked": r["parked"], "was_parked": r["was_parked"], "head_ms": r["head_ms"],
            "clear_ms": r["clear_ms"], "mp": r["position"]["mp_cont"], "err": r["position"]["error_mi"],
            "dir": r["direction"]["value"], "eta": r["eta_s"], "last": r["last_ms"],
            "none": r["none"]["position"], "closest": r["eot"]["closest"]["ms"], "notes": r["notes"],
            // miles from the station, and the signals that the front passed: time, milepost
            "away": r["position"]["mp_cont"].as_f64().and_then(|m| g.stations.first().map(|s| m - s.mp)),
            "heads": r["waysides"].as_array().into_iter().flatten()
                .map(|w| json!([w["head_ms"], w["milepost"]])).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()})
    };
    let lines: Vec<String> = std::thread::scope(|s| {
        let part = times.len().div_ceil(4).max(1);
        let jobs: Vec<_> = times
            .chunks(part)
            .map(|c| {
                s.spawn(|| {
                    let db = Db::open(&path, 120_000).unwrap();
                    c.iter()
                        .map(|t| list(&db, *t).to_string())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    let mut f = std::fs::File::create(out).unwrap();
    writeln!(f, "{}", lines.join("\n")).unwrap();
    eprintln!("{} lists", lines.len());
}
