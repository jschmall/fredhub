use super::*;

// A made-up line of a railroad with a code table (802 = UP: 3 clear, 8 approach, 15 stop).
pub(crate) const RR: i64 = 802;
pub(crate) const LN: i64 = 999;
pub(crate) const T0: i64 = 1_800_000_000_000;
pub(crate) const LON: f64 = -122.0;

pub(crate) fn lat_of(cont_mp: f64) -> f64 {
    40.0 + (cont_mp - 100.0) * M_PER_MILE / 111_320.0
}

pub(crate) fn line(equations: Vec<(f64, f64)>) -> Line {
    Line {
        railroad: RR,
        line: LN,
        rising: "north".into(),
        falling: "south".into(),
        first_signal_rising: false,
        equations,
        status: "inferred".into(),
        ..Default::default()
    }
}

/// Waysides at groups 10..=20, 2 miles apart from milepost 100 (continuous), with positions.
pub(crate) fn waysides(l: &Line) -> Vec<Wayside> {
    (10..=20)
        .map(|g| {
            let cont = 100.0 + 2.0 * (g - 10) as f64;
            // the imported milepost: back across the equations
            let mut mp = cont;
            for (back, ahead) in &l.equations {
                if mp >= *back {
                    mp += ahead - back;
                }
            }
            Wayside {
                wiu: format!("7{RR}{LN}{g:03}03"),
                railroad: RR,
                line: LN,
                group: g,
                name: None,
                milepost: Some(mp),
                lat: Some(lat_of(cont)),
                lon: Some(LON),
                error_m: Some(160.0),
                switches: Some(0),
            }
        })
        .collect()
}

pub(crate) fn inputs(equations: Vec<(f64, f64)>) -> Inputs {
    let l = line(equations);
    let ws = waysides(&l);
    // every wayside starts with both signals clear, an hour before
    let changes = ws
        .iter()
        .map(|w| Change {
            wiu: w.wiu.clone(),
            ts_ms: T0 - 3_600_000,
            signals: vec![3, 3],
            ..Default::default()
        })
        .collect();
    Inputs {
        waysides: ws,
        changes,
        lines: vec![l],
        bases: vec![
            Base {
                id: "48f001".into(),
                lat: lat_of(96.0),
                lon: LON + 0.1,
            },
            Base {
                id: "48f002".into(),
                lat: lat_of(118.0),
                lon: LON + 0.1,
            },
            Base {
                id: "48f003".into(),
                lat: lat_of(140.0),
                lon: LON + 0.1,
            },
        ],
        // station 300 m off the line at continuous milepost 107.0 (between groups 13 and 14)
        station: Some((lat_of(107.0), LON + 300.0 / 85_000.0)),
        ..Default::default()
    }
}

/// A train passing every wayside at `mph`; its head is at continuous milepost 107 at `t_station`.
/// The signal behind it drops to stop, and returns to approach `clear_s` after the head passes
/// the next wayside.
pub(crate) fn run(inp: &mut Inputs, rising: bool, mph: f64, t_station: i64, clear_s: i64) {
    let sig = if rising { 1 } else { 0 };
    let l = inp.lines[0].clone();
    let at = |w: &Wayside| {
        let d = l.cont(w.milepost.unwrap()) - 107.0;
        let d = if rising { d } else { -d };
        t_station + (d / mph * MS_PER_MPH_MILE) as i64
    };
    let mut ws = inp.waysides.clone();
    ws.sort_by_key(|w| if rising { w.group } else { -w.group });
    for (i, w) in ws.iter().enumerate() {
        let mut s = vec![3, 3];
        s[sig] = 15;
        inp.changes.push(Change {
            wiu: w.wiu.clone(),
            ts_ms: at(w),
            signals: s.clone(),
            ..Default::default()
        });
        if let Some(next) = ws.get(i + 1) {
            s[sig] = 8;
            inp.changes.push(Change {
                wiu: w.wiu.clone(),
                ts_ms: at(next) + clear_s * 1000,
                signals: s.clone(),
                ..Default::default()
            });
            s[sig] = 3;
            inp.changes.push(Change {
                wiu: w.wiu.clone(),
                ts_ms: at(next) + clear_s * 1000 + 600_000,
                signals: s,
                ..Default::default()
            });
        }
    }
}

pub(crate) fn eot(unit: i64, closest: i64) -> Eot {
    Eot {
        train: trains::Train {
            unit_addr: unit,
            kind: trains::Kind::Train,
            start_ms: closest - 20 * MIN,
            end_ms: closest + 20 * MIN,
            pass_ids: vec![1],
            eot_frames: 300,
            hot_frames: 10,
            moving_frames: 300,
            min_pressure: Some(80),
            max_pressure: Some(90),
            last_pressure: Some(88),
        },
        transmitters: json!([]),
        doppler: trains::Doppler {
            json: json!({"none": "no_clear_pass"}),
            ..Default::default()
        },
        fits: vec![],
        closest: Some((closest, "rf_peak", 35.0)),
    }
}

pub(crate) fn visit(id: i64, radio: &str, number: &str, bases: &[(&str, i64)]) -> Visit {
    Visit {
        id,
        radio_id: radio.into(),
        loco: Some(("xx".into(), number.into())),
        start_ms: bases[0].1,
        end_ms: bases.last().unwrap().1 + 10 * MIN,
        sightings: 50,
        bases: bases
            .iter()
            .map(|(b, t)| VisitBase {
                base_id: b.to_string(),
                start_ms: *t,
                via: "acq".into(),
            })
            .collect(),
    }
}

fn with_track(recs: &[Value]) -> Vec<&Value> {
    recs.iter().filter(|r| r["waysides"].is_array()).collect()
}

#[test]
fn milepost_equation() {
    // made-up equation: milepost 130.40 = 137.15 (6.75 miles of numbers skipped)
    let l = line(vec![(130.40, 137.15)]);
    assert_eq!(l.cont(100.0), 100.0);
    assert!((l.cont(138.00) - 131.25).abs() < 1e-9);
    // MP 126.50 -> MP 138.00 across the equation: 4.75 miles, not 11.50
    assert!(((l.cont(138.00) - l.cont(126.50)) - 4.75).abs() < 1e-9);
}

#[test]
fn joins_track_eot_and_loco() {
    let mut inp = inputs(vec![]);
    let t = T0;
    run(&mut inp, true, 34.0, t, 150);
    inp.eot.push(eot(12345, t + 100_000));
    inp.visits.push(visit(
        1,
        "49f001",
        "100",
        &[("48f001", t - 40 * MIN), ("48f002", t + 3 * MIN)],
    ));
    let recs = build(&inp);
    assert_eq!(recs.len(), 1, "{recs:#?}");
    let r = &recs[0];
    assert_eq!(r["unit_addr"], 12345);
    assert_eq!(r["kind"], "train");
    assert_eq!(r["direction"]["value"], "north");
    assert_eq!(r["direction"]["disagree"], false);
    assert_eq!(r["locos"][0]["number"], "100");
    assert_eq!(r["locos"][0]["confidence"], "probable");
    assert_eq!(r["locos"][0]["handover"]["to"], "48f002");
    let head = r["at_station"]["head_ms"].as_i64().unwrap();
    assert!((head - t).abs() < 15_000, "{}", head - t);
    let v = r["speeds"]["wayside"]["mph"].as_f64().unwrap();
    assert!((v - 34.0).abs() < 1.0, "{v}");
    assert_eq!(r["sources"], json!(["eot", "hot", "itc"]));
    assert_eq!(r["waysides"].as_array().unwrap().len(), 11);
    // block clearing 150 s at 34 mph = 1.42 mi
    let b = r["length"]["block"]["miles"].as_f64().unwrap();
    assert!((b - 1.42).abs() < 0.05, "{b}");
    // EOT closest 100 s after the head = 0.94 mi
    let e = r["length"]["eot"]["miles"].as_f64().unwrap();
    assert!((e - 0.94).abs() < 0.1, "{e}");
    assert!(r["length"]["eot"]["error_miles"].as_f64().unwrap() > 0.1);
}

#[test]
fn fragments_of_a_joined_radio_join_its_train() {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    // joined: hands over at the train's head time (visit ends T0 + 10 min)
    let mut joined = visit(
        1,
        "49f001",
        "100",
        &[("48f001", T0 - 40 * MIN), ("48f002", T0 + 3 * MIN)],
    );
    joined.end_ms = T0 + 10 * MIN;
    inp.visits.push(joined);
    // the same radio heard again at one base 25 min later: a fragment of the same presence
    let mut frag = visit(2, "49f001", "100", &[("48f002", T0 + 35 * MIN)]);
    frag.end_ms = T0 + 50 * MIN;
    inp.visits.push(frag);
    // NOT fragments: the same radio 4 h later (another time on the line), and a visit 20 min
    // later that hands over between two bases (a passage of its own)
    inp.visits
        .push(visit(3, "49f001", "100", &[("48f002", T0 + 4 * 60 * MIN)]));
    inp.visits.push(visit(
        4,
        "49f001",
        "100",
        &[("48f002", T0 + 30 * MIN), ("48f001", T0 + 40 * MIN)],
    ));
    // another radio heard at one base during the train, not joined to it: stays apart
    inp.visits
        .push(visit(5, "49f005", "500", &[("48f002", T0 + 5 * MIN)]));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t.len(), 1);
    let r = t[0];
    assert_eq!(r["locos"].as_array().unwrap().len(), 1, "{r:#}");
    assert_eq!(r["fragments"][0]["visit_id"], 2);
    let parts: Vec<&str> = r["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    assert!(
        parts.contains(&"visit:1") && parts.contains(&"visit:2"),
        "{parts:?}"
    );
    // the fragment does not widen the span
    assert!(r["span"]["end_ms"].as_i64().unwrap() < T0 + 35 * MIN);
    let own: Vec<i64> = recs
        .iter()
        .filter(|r| crate::train_list::class(r) == "locos_only")
        .map(|r| r["locos"][0]["visit_id"].as_i64().unwrap())
        .collect();
    assert_eq!(own, vec![3, 4, 5]);
}

#[test]
fn only_rear_clears_give_length_and_span() {
    let wiu = |g: i64| format!("7{RR}{LN}{g:03}03");
    let build_with = |cps: &[i64], late: &[(i64, i64)], last_clear: Option<i64>| {
        let mut inp = inputs(vec![]);
        for w in &mut inp.waysides {
            if cps.contains(&w.group) {
                w.switches = Some(1);
            }
        }
        run(&mut inp, true, 34.0, T0, 150);
        // move a wayside's clear (and its later return to clear) by `by` ms
        let drop = |inp: &Inputs, g: i64| {
            inp.changes
                .iter()
                .find(|c| c.wiu == wiu(g) && c.signals[1] == 15)
                .unwrap()
                .ts_ms
        };
        for &(g, by) in late {
            let d = drop(&inp, g);
            for c in inp
                .changes
                .iter_mut()
                .filter(|c| c.wiu == wiu(g) && c.ts_ms > d)
            {
                c.ts_ms += by;
            }
        }
        // the last wayside (group 20) clears too
        if let Some(at) = last_clear {
            let head = drop(&inp, 20);
            inp.changes.push(Change {
                wiu: wiu(20),
                ts_ms: head + at,
                signals: vec![3, 8],
                ..Default::default()
            });
        }
        let recs = build(&inp);
        with_track(&recs)[0].clone()
    };
    let rear = |r: &Value, g: i64| {
        let ws = r["waysides"].as_array().unwrap();
        let gs: Vec<_> = ws.iter().map(|w| w["group"].clone()).collect();
        ws.iter()
            .find(|w| w["group"] == g)
            .unwrap_or_else(|| panic!("{g} not in {gs:?}"))["clear_rear"]
            .clone()
    };
    let last_head = |r: &Value| {
        r["waysides"].as_array().unwrap().last().unwrap()["head_ms"]
            .as_i64()
            .unwrap()
    };

    // not changed: intermediates clearing normally give the length and the span end
    let r = build_with(&[], &[], Some(6 * MIN));
    let b = r["length"]["block"]["miles"].as_f64().unwrap();
    assert!((b - 1.42).abs() < 0.05, "{b}");
    assert_eq!(rear(&r, 20), true);
    assert_eq!(
        r["span"]["end_ms"].as_i64().unwrap(),
        last_head(&r) + 6 * MIN
    );

    // a late clear at the last wayside (2 h: a following train) does not stretch the span
    let r = build_with(&[], &[], Some(120 * MIN));
    assert_eq!(rear(&r, 20), false);
    assert_eq!(r["span"]["end_ms"].as_i64().unwrap(), last_head(&r));
    assert!(
        r["waysides"].as_array().unwrap().last().unwrap()["clear_ms"].is_i64(),
        "still shown"
    );

    // control points: one clearing as the intermediates do counts, one clearing 3 h later
    // (the next route) does not; the station pair (groups 13 and 14) keeps its length
    let r = build_with(&[12, 17], &[(17, 180 * MIN)], None);
    assert_eq!(rear(&r, 12), true);
    assert_eq!(rear(&r, 17), false);
    assert_eq!(r["waysides"][0]["control_point"], false);
    let b = r["length"]["block"]["miles"].as_f64().unwrap();
    assert!((b - 1.42).abs() < 0.05, "{b}");

    // the clears around the station all at control points that clear late: no length from them
    let r = build_with(
        &[12, 13, 14],
        &[(12, 40 * MIN), (13, 40 * MIN), (14, 40 * MIN)],
        None,
    );
    assert!(r["length"].get("block").is_none(), "{:#}", r["length"]);

    // only control points: no intermediate clear to compare with, so none counts
    let all: Vec<i64> = (10..=20).collect();
    let r = build_with(&all, &[], None);
    assert_eq!(rear(&r, 13), false);
    assert!(r["length"].get("block").is_none());

    // held by something else for 7 min more, not late: the rear was at the site after it before
    // that, so it is not the rear
    let r = build_with(&[], &[(13, 7 * MIN)], None);
    assert_eq!(rear(&r, 12), true);
    assert_eq!(rear(&r, 13), false);
    assert_eq!(rear(&r, 14), true);
    let b = r["length"]["block"]["miles"].as_f64().unwrap();
    assert!((b - 1.42).abs() < 0.05, "{b}");
}

#[test]
fn a_missing_wayside_gives_no_length() {
    // the tail clears the block to the next wayside: with that one missing from the track, the
    // clear against the head at the one after it is not the length (3.78 mi)
    let miles = |missing: &[i64]| {
        let mut inp = inputs(vec![]);
        run(&mut inp, true, 34.0, T0, 400);
        let gone: Vec<String> = missing
            .iter()
            .map(|g| format!("7{RR}{LN}{g:03}03"))
            .collect();
        inp.changes.retain(|c| !gone.contains(&c.wiu));
        let recs = build(&inp);
        with_track(&recs)[0]["length"]["block"]["miles"].as_f64()
    };
    assert!((miles(&[]).unwrap() - 3.78).abs() < 0.05);
    // the pairs on both sides of the station's pair
    assert!((miles(&[12, 15]).unwrap() - 3.78).abs() < 0.05);
    // every pair at the station
    assert_eq!(miles(&[11, 13, 15]), None);
}

#[test]
fn held_signals_give_no_length() {
    // each signal behind the train stays at stop for 16 minutes: 9 miles at 34 mph is not a train
    let length = |clear_s: i64| {
        let mut inp = inputs(vec![]);
        run(&mut inp, true, 34.0, T0, clear_s);
        let recs = build(&inp);
        with_track(&recs)[0].clone()
    };
    let held = length(960);
    assert!(held["length"]["block"].is_null(), "{}", held["length"]);
    assert_eq!(held["none"]["length"], "no_block_clearing_at_station");
    assert!(length(400)["length"]["block"]["miles"].as_f64().unwrap() > 3.7);
}

#[test]
fn a_local_unit_is_no_candidate_for_every_train() {
    let notes = |r: &Value| -> Vec<String> {
        r["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_str().unwrap().to_owned())
            .collect()
    };
    // three northbound trains two hours apart; a unit shuttling between the two bases for 6 h
    // (a handover each way every 10 min) has a handover that fits each of them
    let mut inp = inputs(vec![]);
    for k in 0..3 {
        run(&mut inp, true, 34.0, T0 + k * 120 * MIN, 150);
    }
    let hops: Vec<(&str, i64)> = (0..36)
        .map(|i| {
            (
                if i % 2 == 0 { "48f001" } else { "48f002" },
                T0 - 60 * MIN + i * 10 * MIN,
            )
        })
        .collect();
    inp.visits.push(visit(7, "49f007", "700", &hops));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t.len(), 3);
    for r in &t {
        assert_eq!(r["locos"], json!([]), "{r:#}");
        assert!(notes(r).is_empty(), "{:?}", notes(r));
    }
    let own: Vec<&Value> = recs
        .iter()
        .filter(|r| crate::train_list::class(r) == "locos_only")
        .collect();
    assert_eq!(own.len(), 1);
    let n = notes(own[0]);
    assert!(
        n[0].contains("fits 3 trains") && n[0].contains("local or yard unit"),
        "{n:?}"
    );
    assert_eq!(crate::equipment::fits_note(&n[0]), Some(("49f007", 3)));

    // NOT changed: the same unit near one train only still joins it (possible: it shuttles)
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    inp.visits.push(visit(7, "49f007", "700", &hops));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t[0]["locos"][0]["radio_id"], "49f007");
    assert_eq!(t[0]["locos"][0]["confidence"], "possible");

    // NOT changed: a short visit that fits two trains is noted on both
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    run(&mut inp, true, 40.0, T0 + 12 * MIN, 150);
    inp.visits.push(visit(
        8,
        "49f008",
        "800",
        &[("48f001", T0 - 20 * MIN), ("48f002", T0 + 11 * MIN)],
    ));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t.len(), 2, "{recs:#?}");
    for r in &t {
        assert!(
            notes(r)
                .iter()
                .any(|n| n == "locomotive radio 49f008 fits 2 trains: not joined"),
            "{:?}",
            notes(r)
        );
    }
}

#[test]
fn change_windows() {
    let c = |ts: i64, prev: Option<i64>, n: Option<i64>, last: Option<i64>| Change {
        ts_ms: ts,
        prev_ms: prev,
        burst_n: n,
        burst_ms: last,
        ..Default::default()
    };
    let end = T0 + 3_600_000;
    // heard as it happened: a full burst
    assert_eq!(
        change_window(
            &c(T0, Some(T0 - 900_000), Some(31), Some(T0 + 120_000)),
            None,
            end
        ),
        (0, true)
    );
    // its start missed: the burst heard over 80 s may have begun up to 36 s earlier
    assert_eq!(
        change_window(
            &c(T0, Some(T0 - 900_000), Some(21), Some(T0 + 80_000)),
            None,
            end
        ),
        (36_000, true)
    );
    // first heard in a keepalive: any time since the previous packet
    assert_eq!(
        change_window(&c(T0, Some(T0 - 900_000), Some(1), Some(T0)), None, end),
        (900_000, false)
    );
    // NOT judged: no burst data (before 0.21.0), the previous packet long ago (keepalives not
    // heard or not stored), another change right after, or too new for its burst to be complete
    assert_eq!(
        change_window(&c(T0, None, None, None), None, end),
        (0, true)
    );
    assert_eq!(
        change_window(&c(T0, Some(T0 - 7_200_000), Some(1), Some(T0)), None, end),
        (0, true)
    );
    assert_eq!(
        change_window(
            &c(T0, Some(T0 - 900_000), Some(1), Some(T0)),
            Some(T0 + 8_000),
            end
        ),
        (0, true)
    );
    assert_eq!(
        change_window(
            &c(T0, Some(T0 - 900_000), Some(1), Some(T0)),
            None,
            T0 + 60_000
        ),
        (0, true)
    );
}

#[test]
fn late_heard_heads_are_retimed_and_lone_clears_are_not_the_rear() {
    let wiu = |g: i64| format!("7{RR}{LN}{g:03}03");
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    // every change heard in its burst, the previous packet a minute before
    for c in &mut inp.changes {
        c.prev_ms = Some(c.ts_ms - 60_000);
        c.burst_n = Some(31);
        c.burst_ms = Some(c.ts_ms + 120_000);
    }
    let lone = |c: &mut Change, late: i64, since: i64| {
        let real = c.ts_ms;
        c.ts_ms += late;
        c.prev_ms = Some(real - since);
        c.burst_n = Some(1);
        c.burst_ms = Some(c.ts_ms);
    };
    let on_time = |inp: &Inputs, g: i64| {
        inp.changes
            .iter()
            .find(|c| c.wiu == wiu(g) && c.signals[1] == 15)
            .unwrap()
            .ts_ms
    };
    let (t16, t10) = (on_time(&inp, 16), on_time(&inp, 10));
    for c in inp.changes.iter_mut() {
        // group 16's drop first heard 150 s late in a keepalive (10 min after the one before);
        // so was group 10's (the first wayside: no neighbour before it, so not re-timed)
        if c.signals[1] == 15 && (c.wiu == wiu(16) || c.wiu == wiu(10)) {
            lone(c, 150_000, 600_000);
        }
        // group 13's clear (the station pair) first heard in a keepalive
        if c.wiu == wiu(13) && c.signals[1] == 8 {
            lone(c, 0, 600_000);
        }
    }
    let recs = build(&inp);
    let r = with_track(&recs)[0].clone();
    let w = |g: i64| {
        r["waysides"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["group"] == g)
            .unwrap()
            .clone()
    };
    let h16 = w(16)["head_ms"].as_i64().unwrap();
    assert!(
        (h16 - t16).abs() < 5_000,
        "re-timed {} s off",
        (h16 - t16) / 1000
    );
    assert_eq!(w(16)["head_heard_ms"], t16 + 150_000);
    assert_eq!(w(16)["head_window_s"], 750);
    assert_eq!(
        r["waysides"].as_array().unwrap().len(),
        11,
        "one track, as without the late drops"
    );
    assert_eq!(w(10)["head_ms"], t10 + 150_000, "first wayside: as heard");
    assert!(w(10)["head_heard_ms"].is_null());
    assert_eq!(w(15)["head_window_s"], 0);
    assert_eq!(w(13)["clear_rear"], false);
    assert_eq!(w(14)["clear_rear"], true);
    // the length still comes from the station's other pairs
    let b = r["length"]["block"]["miles"].as_f64().unwrap();
    assert!((b - 1.42).abs() < 0.05, "{b}");
}

#[test]
fn no_head_extrapolated_past_a_skipped_wayside() {
    let wiu = |g: i64| format!("7{RR}{LN}{g:03}03");
    // northbound, the station at continuous milepost 107 (between groups 13 at 106 and 14 at 108)
    let from = |first: i64| {
        let mut inp = inputs(vec![]);
        run(&mut inp, true, 34.0, T0, 150);
        inp.changes
            .retain(|c| (first..=20).any(|g| c.wiu == wiu(g)));
        let recs = build(&inp);
        with_track(&recs)[0].clone()
    };
    // NOT changed: the track starts at group 14, 1 mile past the station, no wayside between:
    // the head is extrapolated back to the station
    let r = from(14);
    assert_eq!(r["at_station"]["method"], "extrapolated");
    assert!((r["at_station"]["head_ms"].as_i64().unwrap() - T0).abs() < 20_000);
    // the track starts at group 15: group 14 lies between it and the station and was not
    // dropped, so the train started past the station: no head time at the station
    let r = from(15);
    assert!(r["at_station"].is_null(), "{:#}", r["at_station"]);
    assert_eq!(r["none"]["at_station"], "not_at_station");
}

#[test]
fn parts_that_do_not_fit_stay_apart() {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    // an EOT two hours later; a loco handing over the other way at the right time; a DPU train
    // heard all day (fits nothing clearly)
    inp.eot.push(eot(222, T0 + 120 * MIN));
    inp.visits.push(visit(
        2,
        "49f002",
        "200",
        &[("48f002", T0 - 30 * MIN), ("48f001", T0 + 4 * MIN)],
    ));
    let recs = build(&inp);
    assert_eq!(recs.len(), 3, "{recs:#?}");
    let t = with_track(&recs);
    assert_eq!(t.len(), 1);
    assert!(t[0]["unit_addr"].is_null());
    assert_eq!(t[0]["kind"], "itc");
    assert_eq!(t[0]["locos"], json!([]));
    let e = recs.iter().find(|r| r["unit_addr"] == 222).unwrap();
    assert!(e["waysides"].is_null() && e["direction"].is_null());
    let l = recs
        .iter()
        .find(|r| r["locos"][0]["number"] == "200")
        .unwrap();
    assert!(l["locos"][0]["handover"].is_null());
    assert!(l["unit_addr"].is_null());
}

#[test]
fn two_trains_close_together() {
    let mut inp = inputs(vec![]);
    let (a, b) = (T0, T0 + 12 * MIN);
    run(&mut inp, true, 34.0, a, 150);
    run(&mut inp, true, 30.0, b, 150);
    inp.eot.push(eot(1, a + 95_000));
    inp.eot.push(eot(2, b + 110_000));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t.len(), 2, "{recs:#?}");
    for r in t {
        let head = r["at_station"]["head_ms"].as_i64().unwrap();
        let unit = r["unit_addr"].as_i64().unwrap();
        assert_eq!(unit, if (head - a).abs() < MIN { 1 } else { 2 }, "{r:#}");
    }
    assert_eq!(recs.len(), 2);
}

#[test]
fn opposing_trains() {
    let mut inp = inputs(vec![]);
    let (n, s) = (T0, T0 + 2 * MIN);
    run(&mut inp, true, 34.0, n, 150);
    run(&mut inp, false, 40.0, s, 120);
    // the northbound's EOT passes 90 s after its head, 30 s before the southbound's head
    inp.eot.push(eot(7, n + 90_000));
    inp.visits.push(visit(
        3,
        "49f003",
        "300",
        &[("48f002", s - 30 * MIN), ("48f001", s + 2 * MIN)],
    ));
    let recs = build(&inp);
    let t = with_track(&recs);
    assert_eq!(t.len(), 2, "{recs:#?}");
    let nb = t
        .iter()
        .find(|r| r["direction"]["value"] == "north")
        .unwrap();
    let sb = t
        .iter()
        .find(|r| r["direction"]["value"] == "south")
        .unwrap();
    assert_eq!(nb["unit_addr"], 7);
    assert!(sb["unit_addr"].is_null());
    assert_eq!(sb["locos"][0]["number"], "300");
    assert!(nb["locos"].as_array().unwrap().is_empty());
}

#[test]
fn direction_sources_disagree() {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    // handover at the station northwards, but the visit as a whole goes from the far north
    // base to the middle one
    inp.visits.push(visit(
        4,
        "49f004",
        "400",
        &[
            ("48f003", T0 - 60 * MIN),
            ("48f001", T0 - 30 * MIN),
            ("48f002", T0 + 2 * MIN),
        ],
    ));
    let recs = build(&inp);
    let r = with_track(&recs)[0];
    assert_eq!(r["locos"][0]["number"], "400");
    assert_eq!(r["direction"]["value"], "north");
    assert_eq!(r["direction"]["disagree"], true, "{:#}", r["direction"]);
    assert!(r["notes"].to_string().contains("disagree"));
}

#[test]
fn wayside_speed_across_the_milepost_equation() {
    // the equation sits between groups 13 and 14: imported mileposts jump by 6.95 miles there
    let mut inp = inputs(vec![(106.5, 113.45)]);
    run(&mut inp, true, 40.0, T0, 150);
    let recs = build(&inp);
    let r = with_track(&recs)[0];
    let v = r["speeds"]["wayside"]["mph"].as_f64().unwrap();
    assert!((v - 40.0).abs() < 1.0, "{v}");
    // every leg is 2 miles, also the one across the equation
    for l in r["legs"].as_array().unwrap() {
        assert!((l["miles"].as_f64().unwrap() - 2.0).abs() < 0.01, "{l}");
    }
    let mp13 = r["waysides"][3]["milepost"].as_f64().unwrap();
    let mp14 = r["waysides"][4]["milepost"].as_f64().unwrap();
    assert!((mp14 - mp13 - 8.95).abs() < 0.01, "{mp13} {mp14}");
}

/// Made-up fast trains (no recording has one): a passenger train at 110 or 125 mph, with
/// milepost errors that make some of its legs look much faster, is one track.
#[test]
fn a_fast_train_is_one_track() {
    for (mph, off_mi) in [(79.0, 0.15), (90.0, 0.15), (110.0, 0.15), (125.0, 0.15)] {
        for rising in [true, false] {
            let mut inp = inputs(vec![]);
            run(&mut inp, rising, mph, T0, 30);
            // every other wayside stands `off_mi` from its milepost
            for w in inp.waysides.iter_mut().step_by(2) {
                w.milepost = w.milepost.map(|m| m + off_mi);
            }
            let t = tracks(&inp);
            assert_eq!(t.len(), 1, "{mph} {rising}");
            assert_eq!(t[0].passages.len(), 11, "{mph} {rising}");
            let recs = build(&inp);
            let v = with_track(&recs)[0]["speeds"]["wayside"]["mph"].as_f64();
            assert!((v.unwrap() - mph).abs() < 0.1 * mph, "{mph}: {v:?}");
        }
    }
}

/// Signal 1 of the wayside of group `g` drops to stop at `t`.
fn drop_at(inp: &mut Inputs, g: i64, t: i64) {
    let w = inp.waysides.iter().find(|w| w.group == g).unwrap();
    inp.changes.push(Change {
        wiu: w.wiu.clone(),
        ts_ms: t,
        signals: vec![3, 15],
        ..Default::default()
    });
}

#[test]
fn one_fast_leg_is_no_train() {
    let groups = |t: &Track| t.passages.iter().map(|p| p.group).collect::<Vec<_>>();
    let min = |m: f64| T0 + (m * MIN as f64) as i64;
    // 2 miles in 3 minutes (40 mph), then a signal ahead drops 1 minute later (120 mph)
    let mut inp = inputs(vec![]);
    for (g, m) in [(10, 0.0), (11, 3.0), (12, 6.0), (13, 7.0)] {
        drop_at(&mut inp, g, min(m));
    }
    let t = tracks(&inp);
    assert_eq!(t.len(), 1);
    assert_eq!(groups(&t[0]), [10, 11, 12]);
    // a later passage makes 12 to 13 likely (13 to 15 at 120 mph), but the train of 13 is at 14 first,
    // slowly: 12 to 13 is alone after all, and the track is cut there
    let mut inp = inputs(vec![]);
    for (g, m) in [
        (10, 0.0),
        (11, 3.0),
        (12, 6.0),
        (13, 7.0),
        (14, 8.9),
        (15, 9.0),
    ] {
        drop_at(&mut inp, g, min(m));
    }
    let t = tracks(&inp);
    assert_eq!(t.iter().map(groups).collect::<Vec<_>>(), [[10, 11, 12]]);
    // too fast for any train, also when it goes on
    let mut inp = inputs(vec![]);
    for (g, s) in [(10, 0.0), (11, 0.6), (12, 1.2), (13, 1.8)] {
        drop_at(&mut inp, g, min(s));
    }
    assert!(tracks(&inp).is_empty());
}

#[test]
fn doppler_far_from_the_wayside_speed_is_flagged() {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    let mut e = eot(9, T0 + 90_000);
    e.doppler.speed_ms = Some(45.0); // 100.7 mph
    e.closest = Some((T0 + 90_000, "doppler", 30.0));
    inp.eot.push(e);
    let recs = build(&inp);
    let r = &recs[0];
    assert_eq!(
        r["speeds"]["compare"]["disagree"], true,
        "{:#}",
        r["speeds"]
    );
    assert!(r["notes"].to_string().contains("Doppler"));
}

#[test]
fn a_signal_drop_alone_is_no_train() {
    let mut inp = inputs(vec![]);
    // one wayside drops to stop and back (a route cancelled): no track
    let w = inp.waysides[3].wiu.clone();
    inp.changes.push(Change {
        wiu: w.clone(),
        ts_ms: T0,
        signals: vec![3, 15],
        ..Default::default()
    });
    inp.changes.push(Change {
        wiu: w,
        ts_ms: T0 + MIN,
        signals: vec![3, 3],
        ..Default::default()
    });
    assert!(tracks(&inp).is_empty());
    // unknown codes are neither proceed nor occupied
    let w = inp.waysides[4].wiu.clone();
    inp.changes.push(Change {
        wiu: w,
        ts_ms: T0,
        signals: vec![3, 31],
        ..Default::default()
    });
    assert!(passages(&inp).iter().all(|p| p.2.to != 31));
}

#[test]
fn records_keep_their_ids() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    inp.eot.push(eot(5, T0 + 90_000));
    let recs = build(&inp);
    let (from, to) = (T0 - 86_400_000, T0 + 86_400_000);
    assert_eq!(db.store_train_records(from, to, &recs).unwrap(), 1);
    let id = db.train_records(0, 10).unwrap()[0]["id"].as_i64().unwrap();
    // the EOT presence alone again (the track not heard yet): same record id
    let mut only = inputs(vec![]);
    only.eot.push(eot(5, T0 + 90_000));
    let recs = build(&only);
    db.store_train_records(from, to, &recs).unwrap();
    let all = db.train_records(0, 10).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["id"].as_i64(), Some(id));
    assert_eq!(db.train_record(id).unwrap().unwrap()["unit_addr"], 5);
}

/// Whether a stored record has one of these parts, from the text of every record (as before
/// `parts_near`). `store_train_records` compares both for each record that any test stores.
pub(crate) fn stored_by_scan(c: &rusqlite::Connection, keys: &[&str]) -> bool {
    let mut st = c
        .prepare_cached("SELECT 1 FROM train_records WHERE (' ' || keys || ' ') LIKE ?1 LIMIT 1")
        .unwrap();
    keys.iter()
        .any(|k| st.exists([format!("% {k} %")]).unwrap())
}

/// The parts of the records near the window, against all records (the check is in
/// `store_train_records`): visits of up to 60 days, records anchored at any time of their span,
/// and fragments that lie outside it.
#[test]
fn a_part_stored_outside_the_window_is_found() {
    const H: i64 = 3_600_000;
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let mut seed = 7u64;
    let mut rnd = |n: i64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 33) as i64) % n
    };
    // presences by id: start and length, most of them short
    let parts: Vec<(i64, i64)> = (0..400)
        .map(|k| {
            let len = match k % 10 {
                0 => rnd(60 * 24 * H),
                1 => rnd(40 * H),
                _ => rnd(2 * H),
            };
            (T0 + rnd(60 * 24 * H), len + MIN)
        })
        .collect();
    let mut kept = 0;
    for step in 0..60 {
        // the window moves through the time; a record's anchor moves within its span
        let (from, to) = (T0 + step * 24 * H, T0 + (step + 1) * 24 * H);
        let mut recs = Vec::new();
        for (k, (a, len)) in parts.iter().enumerate() {
            let anchor = a + rnd(*len);
            let mut r = json!({"anchor_ms": anchor, "parts": [format!("visit:{k}")],
                "span": {"start_ms": a, "end_ms": a + len}});
            if k % 7 == 0 {
                // a part of the same radio, up to an hour after the span
                let f = a + len + rnd(FRAGMENT_GAP_MS);
                r["parts"] = json!([format!("visit:{k}"), format!("visit:{}", 1000 + k)]);
                r["fragments"] = json!([{"start_ms": f, "end_ms": f + H}]);
            }
            if anchor >= from && anchor < to {
                kept += 1;
                // now and then only the fragment is left of it
                if k % 14 == 0 && step % 2 == 1 {
                    r["parts"] = json!([format!("visit:{}", 1000 + k)]);
                    r["span"] = r["fragments"][0].clone();
                }
                recs.push(r);
            }
        }
        db.store_train_records(from, to, &recs).unwrap();
    }
    let n = db.train_records(0, 10_000).unwrap().len();
    assert!(n < kept, "{n} of {kept}: no part was stored elsewhere");
}

#[test]
fn record_lookup_by_part_or_time() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let mut inp = inputs(vec![]);
    inp.eot.push(eot(5, T0 + 90_000));
    let recs = build(&inp);
    let (from, to) = (T0 - 86_400_000, T0 + 86_400_000);
    db.store_train_records(from, to, &recs).unwrap();
    let rec = &db.train_records(0, 10).unwrap()[0];
    let id = rec["id"].as_i64().unwrap();
    let part = rec["parts"][0].as_str().unwrap().to_owned();
    assert!(part.starts_with("eot:5:"), "{part}");
    assert_eq!(
        db.train_record_lookup(Some(&part), None, None)
            .unwrap()
            .map(|x| x.0),
        Some(id)
    );
    assert_eq!(
        db.train_record_lookup(Some("dpu:999"), None, None).unwrap(),
        None
    );
    assert_eq!(
        db.train_record_lookup(Some("eot:5"), None, None).unwrap(),
        None
    ); // whole parts only
    assert_eq!(db.train_record_lookup(Some("%"), None, None).unwrap(), None);
    assert_eq!(
        db.train_record_lookup(Some("dpu:999"), None, Some(T0))
            .unwrap()
            .map(|x| x.0),
        Some(id)
    );
}

/// A wayside track heard from its 4th wayside on, then from the 1st: its key (first passage)
/// changes, so the record gets a new id. An old link (`id`, `t` = the old anchor) must reach
/// the new record, not a record anchored nearer `t`; and no id is handed out twice.
#[test]
fn lookup_follows_a_track_whose_first_passage_changed() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let (from, to) = (T0 - 86_400_000, T0 + 86_400_000);
    let mut full = inputs(vec![]);
    run(&mut full, true, 34.0, T0, 150);
    let first3: Vec<String> = full.waysides[..3].iter().map(|w| w.wiu.clone()).collect();
    let mut late = full.clone();
    late.changes
        .retain(|c| c.ts_ms < T0 - 3_000_000 || !first3.contains(&c.wiu));
    let recs = build(&late);
    assert_eq!(recs.len(), 1);
    db.store_train_records(from, to, &recs).unwrap();
    let old = db.train_records(0, 10).unwrap().remove(0);
    let (old_id, old_t) = (
        old["id"].as_i64().unwrap(),
        old["anchor_ms"].as_i64().unwrap(),
    );

    // now the whole track, and a record of another part anchored right at the old time
    let mut recs = build(&full);
    assert_ne!(recs[0]["parts"], old["parts"], "the track key changed");
    // (the link's time can be off: the old anchor of a record that has changed since)
    let t = old_t + 10_000;
    recs.push(
        json!({"anchor_ms": t, "parts": ["visit:77"], "span": {"start_ms": t, "end_ms": t + 60_000},
                     "locos": [{"radio_id": "49f077"}]}),
    );
    db.store_train_records(from, to, &recs).unwrap();
    let all = db.train_records(0, 10).unwrap();
    assert_eq!(all.len(), 2);
    let new = all.iter().find(|r| r["parts"] == recs[0]["parts"]).unwrap();
    let new_id = new["id"].as_i64().unwrap();
    assert_ne!(new_id, old_id);
    assert!(db.train_record(old_id).unwrap().is_none());
    // nearest the time alone: the other record (what 0.15.0 did)
    let decoy = all.iter().find(|r| r["parts"][0] == "visit:77").unwrap()["id"].as_i64();
    assert_eq!(
        db.train_record_lookup(None, None, Some(t))
            .unwrap()
            .map(|x| x.0),
        decoy
    );
    // with the old id: the train's record
    assert_eq!(
        db.train_record_lookup(None, Some(old_id), Some(t))
            .unwrap()
            .map(|x| x.0),
        Some(new_id)
    );
    // a current id is itself
    assert_eq!(
        db.train_record_lookup(None, Some(new_id), Some(0))
            .unwrap()
            .map(|x| x.0),
        Some(new_id)
    );
    // the track shrinks again: one more id; both old ids still lead to the train
    db.store_train_records(from, to, &build(&late)).unwrap();
    let cur = db.train_records(0, 10).unwrap()[0]["id"].as_i64().unwrap();
    assert!(
        cur != old_id && cur != new_id && cur != decoy.unwrap(),
        "ids are not handed out again"
    );
    for id in [old_id, new_id] {
        assert_eq!(
            db.train_record_lookup(None, Some(id), None)
                .unwrap()
                .map(|x| x.0),
            Some(cur),
            "old id {id}"
        );
    }
    // a model rebuild keeps them findable too
    db.clear_train_records(i64::MIN).unwrap();
    db.store_train_records(from, to, &build(&full)).unwrap();
    let rebuilt = db.train_records(0, 10).unwrap()[0]["id"].as_i64().unwrap();
    assert!(![old_id, new_id, cur].contains(&rebuilt));
    assert_eq!(
        db.train_record_lookup(None, Some(old_id), None)
            .unwrap()
            .map(|x| x.0),
        Some(rebuilt)
    );
}

/// The hub's updates run while two rear devices and a distributed power train are heard for
/// longer than the updates read back (6 h fast, 36 h full).
#[test]
fn a_long_presence_keeps_one_id() {
    const H: i64 = 60 * MIN;
    let gap = 15 * MIN;
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    let db = std::sync::Mutex::new(d);
    let end = T0 + 41 * H;
    // unit 7: heard for 8 h every minute, unit 8: for 40 h every 10 minutes (each a pass of its
    // own); both get near the receiver, and nearer, again and again: the closest approach moves
    let eot = |unit: i64, t: i64| {
        let k = (t - T0) / MIN;
        let level = -60.0
            + if k % 90 == 0 {
                20.0 + k as f64 / 100.0
            } else {
                0.0
            };
        json!({"schema": 1, "type": "eot", "station": "test", "rf_dbfs": level,
               "freq_offset_hz": 10.0, "repeater": false, "freq_quality": 0.95,
               "eot": {"unit_addr": unit, "pressure_psig": 80, "motion": true}})
    };
    let dpu = json!({"schema": 1, "type": "dpu", "station": "test", "freq_hz": 457_925_000,
        "dpu": {"role": "lead", "kind": "poll", "addr": "0102", "train_key": "55", "seq": 1}});
    let mut ids: BTreeMap<String, std::collections::BTreeSet<i64>> = BTreeMap::new();
    let mut ends: BTreeMap<String, i64> = BTreeMap::new();
    let (mut t, mut first_dpu) = (T0, None);
    while t <= end {
        let k = (t - T0) / MIN;
        {
            let mut d = db.lock().unwrap();
            if t < T0 + 8 * H {
                d.insert(t, eot(7, t)).unwrap();
            }
            if t < T0 + 40 * H && k % 10 == 0 {
                for i in 0..2 {
                    d.insert(t + i, eot(8, t)).unwrap();
                }
                let id = d.insert_dpu(t, &dpu).unwrap();
                first_dpu.get_or_insert(id);
            }
        }
        if k % 5 == 0 {
            let how = if k % 30 == 0 {
                Update::Full
            } else {
                Update::Fast
            };
            update(&db, how, t, gap, &[], None).unwrap();
            for r in db.lock().unwrap().train_records(0, 100).unwrap() {
                let part = r["parts"][0].as_str().unwrap().to_owned();
                ids.entry(part.clone())
                    .or_default()
                    .insert(r["id"].as_i64().unwrap());
                ends.insert(part, r["span"]["end_ms"].as_i64().unwrap());
            }
        }
        t += MIN;
    }
    let want: Vec<String> = [7, 8].iter().map(|u| format!("eot:{u}:{T0}")).collect();
    let got: Vec<&String> = ids.keys().filter(|k| k.starts_with("eot:")).collect();
    assert_eq!(got, want.iter().collect::<Vec<_>>(), "one start");
    assert!(want.iter().all(|w| ids[w].len() == 1), "one id: {ids:?}");
    // (the DPU train overlaps both, so it is a record of its own at times)
    assert_eq!(ids.len(), 3, "{ids:?}");
    // and the records follow to the end, also after more than a day
    assert_eq!(ends[&want[0]], T0 + 8 * H - MIN);
    assert_eq!(ends[&want[1]], T0 + 40 * H - 10 * MIN + 1);
    let d = db.lock().unwrap();
    let all = d.train_records(0, 100).unwrap();
    let parts: Vec<&str> = all
        .iter()
        .flat_map(|r| r["parts"].as_array().unwrap())
        .map(|p| p.as_str().unwrap())
        .collect();
    let dpu_part = format!("dpu:{}", first_dpu.unwrap());
    assert_eq!(parts.len(), 3, "{parts:?}");
    assert!(parts.contains(&dpu_part.as_str()), "{parts:?}");
    // the parts and ids that 0.30.0 made for the same trains still lead to them
    let find = |p: &str| d.train_record_lookup(Some(p), None, None).unwrap();
    for (p, cut) in [
        (want[1].as_str(), format!("eot:8:{}", T0 + 20 * H)),
        (
            dpu_part.as_str(),
            format!("dpu:{}", first_dpu.unwrap() + 100),
        ),
    ] {
        assert!(find(p).is_some());
        assert_eq!(find(&cut), find(p), "{cut}");
        d.conn
            .execute(
                "INSERT INTO train_records_retired (id, anchor_ms, start_ms, end_ms, keys) VALUES (999, ?1, ?1, ?1, ?2)",
                params![T0, cut],
            )
            .unwrap();
        assert_eq!(
            d.train_record_lookup(None, Some(999), None).unwrap(),
            find(p)
        );
        d.conn
            .execute("DELETE FROM train_records_retired WHERE id = 999", [])
            .unwrap();
    }
    assert_eq!(find(&format!("eot:8:{}", T0 - H)), None);
    assert_eq!(find(&format!("eot:9:{}", T0 + 20 * H)), None);
    drop(d);
    // built again from the stored data, a day at a time: the same two presences, whole
    rebuild_all(&db, end, i64::MIN, gap, &[], None).unwrap();
    let again = db.lock().unwrap().train_records(0, 100).unwrap();
    for w in &want {
        let r: Vec<&Value> = again
            .iter()
            .filter(|r| r["parts"].as_array().unwrap().contains(&json!(w)))
            .collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["eot"]["end_ms"].as_i64().unwrap(), ends[w]);
    }
    assert_eq!(again.iter().filter(|r| r["eot"].is_object()).count(), 2);
}

/// The ITC history is kept for a shorter time than the records: a rebuild must not take the
/// signal sites, speed, length and locomotives from the older ones.
#[test]
fn a_rebuild_keeps_records_whose_itc_data_is_gone() {
    const DAY: i64 = 86_400_000;
    let rec = |t: i64, parts: &[&str]| {
        json!({"anchor_ms": t, "parts": parts, "span": {"start_ms": t, "end_ms": t + MIN},
               "waysides": [{"wiu": "old"}]})
    };
    let day = |n: i64| T0 - n * DAY;
    // 100 days old with a track and its EOT, 95 days old with only an EOT, 10 days old
    let fill = |itc: bool| {
        let mut d = Db::open(":memory:", 120_000).unwrap();
        d.itc_model_prepare().unwrap();
        let track: &[&str] = if itc {
            &["eot:7:1", "track:802-999:r:x:1"]
        } else {
            &["eot:7:1"]
        };
        let recs = [
            rec(day(100), track),
            rec(day(95), &["eot:8:1"]),
            rec(day(10), &["track:802-999:r:x:2", "visit:3"]),
        ];
        d.store_train_records(0, T0 + DAY, &recs).unwrap();
        // the EOT data of the old train is still stored, and that of a train of today
        for t in [day(100), T0] {
            let m = json!({"schema": 1, "type": "eot", "station": "test",
                           "eot": {"unit_addr": 7, "pressure_psig": 80, "motion": true}});
            d.insert(t, m).unwrap();
        }
        std::sync::Mutex::new(d)
    };
    let rebuild = |d: &std::sync::Mutex<Db>, itc_from: i64| {
        let (_, kept) = rebuild_all(d, T0 + 60 * MIN, itc_from, 900_000, &[], None).unwrap();
        let mut a: Vec<i64> = d
            .lock()
            .unwrap()
            .train_records(0, 100)
            .unwrap()
            .iter()
            .map(|r| (T0 - r["anchor_ms"].as_i64().unwrap()) / DAY)
            .collect();
        a.sort();
        (kept, a)
    };

    let d = fill(true);
    let before = d.lock().unwrap().train_records(0, 100).unwrap();
    assert_eq!(rebuild(&d, day(90)), (2, vec![0, 95, 100]));
    let after = d.lock().unwrap().train_records(0, 100).unwrap();
    // the same records with the same ids; the one of 10 days ago is built from its (no) data
    assert_eq!(after[1..], before[1..]);
    assert!(d.lock().unwrap().train_model_current().unwrap());
    // and once more
    assert_eq!(rebuild(&d, day(90)), (2, vec![0, 95, 100]));

    // ITC kept always, nothing deleted: all built again
    assert_eq!(rebuild(&fill(true), i64::MIN), (0, vec![0, 100]));
    // no ITC in the old records: they lose nothing, so they are built again too
    assert_eq!(rebuild(&fill(false), day(90)), (0, vec![0, 100]));
    // the retention was shorter before: what it deleted counts
    let d = fill(true);
    {
        let mut d = d.lock().unwrap();
        d.conn.execute("INSERT INTO itc_visits (radio_id, start_ms, end_ms, sightings) VALUES ('49f001', ?1, ?1, 1)", [day(60)]).unwrap();
        d.prune_itc_model(day(50)).unwrap();
        d.prune_itc_model(day(55)).unwrap();
        assert_eq!(d.itc_history_from().unwrap(), day(50));
    }
    assert_eq!(rebuild(&d, day(365)), (2, vec![0, 95, 100]));
}

#[test]
fn line_info_finds_the_station_line() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let (none, all) = db.line_info(Some((45.0, -100.0))).unwrap();
    assert!(none.is_null());
    assert_eq!(all, serde_json::json!([]));
    db.import_lines(
        "railroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus\tevidence\n\
         802\t999\tnorth\tsouth\tfalling\t\tinferred\tmade up\n",
        1,
    )
    .unwrap();
    let (none, all) = db.line_info(Some((45.0, -100.0))).unwrap();
    assert!(none.is_null()); // no waysides with positions yet
    assert_eq!(all[0]["rising"], "north");
}

#[test]
fn line_import() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let n = db
        .import_lines(
            "# x\nrailroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus\tevidence\n\
             802\t999\tnorth\tsouth\tfalling\t106.5=113.45\tinferred\tmade up\n",
            1,
        )
        .unwrap();
    assert_eq!(n, 1);
    let l = &db.itc_lines().unwrap()[0];
    assert_eq!(
        (l.railroad, l.line, l.first_signal_rising),
        (802, 999, false)
    );
    assert_eq!(l.equations, vec![(106.5, 113.45)]);
    assert!(db
        .import_lines("railroad\tline\trising\n802\t1\tnorth\n", 1)
        .is_err());
    assert!(db
        .import_lines(
            "railroad\tline\trising\tfalling\tfirst_signal\n802\t1\tnorth\tsouth\tup\n",
            1
        )
        .is_err());
}

#[test]
fn a_bad_signal_direction_refuses_the_file() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for (cell, why) in [
        ("2", "signal=direction"),
        ("2=south", "rising or falling"),
        ("0=rising", "from 1 to 12"),
        ("13=rising", "from 1 to 12"),
        ("x=rising", "from 1 to 12"),
        ("2=rising;2=falling", "more than once"),
    ] {
        let tsv =
            format!("wiu\tname\tsignal_directions\n780299901003\tA\t\n780299901103\tB\t{cell}\n");
        let e = db.import_waysides(&tsv, 1).unwrap_err().to_string();
        assert!(e.starts_with("row 2: signal_directions "), "{e}");
        assert!(e.contains(why), "{cell}: {e}");
        assert!(db.itc_waysides().unwrap().is_empty(), "{cell}");
    }
}

/// Only a changed direction builds the train records again.
#[test]
fn changed_signal_directions_rebuild_the_records() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let mut import = |tsv: &str| {
        let n = db.line_imports().unwrap();
        db.set_train_model_current(n).unwrap();
        db.import_waysides(tsv, 1).unwrap();
        !db.train_model_current().unwrap()
    };
    assert!(!import("wiu\tname\n780299901003\tA\n"));
    assert!(!import("wiu\tsignal_directions\n780299901003\t\n"));
    assert!(import("wiu\tsignal_directions\n780299901003\t2=falling\n"));
    assert!(!import(
        "wiu\tsignal_directions\n780299901003\t2=falling;\n"
    ));
    assert!(!import("wiu\tname\n780299901003\tB\n"));
    assert!(import("wiu\tsignal_directions\n780299901003\t\n"));
}

/// Signal 2 of one site is for the other direction: a train that drops it there is whole only
/// with that signal's own direction.
#[test]
fn a_signal_with_its_own_direction() {
    let mut inp = inputs(vec![]);
    run(&mut inp, false, 40.0, T0, 60);
    let wiu = inp.waysides[4].wiu.clone();
    for c in inp.changes.iter_mut().filter(|c| c.wiu == wiu) {
        c.signals.swap(0, 1);
    }
    let sites = |inp: &Inputs| {
        let t = tracks(inp);
        assert_eq!(t.len(), 1);
        assert!(!t[0].rising);
        t[0].passages.len()
    };
    assert_eq!(sites(&inp), 10);
    let l = &mut inp.lines[0];
    l.exceptions.insert(wiu.clone(), [(1, false)].into());
    assert!(!l.signal_rising(&wiu, 0) && !l.signal_rising(&wiu, 1) && l.signal_rising(&wiu, 2));
    assert!(l.signal_rising("780299901003", 1));
    assert_eq!(sites(&inp), 11);
}

/// The 12-10 train (private files, real IDs): the ITC replay of `FREDHUB_ITC_REPLAY`, the
/// waysides of `FREDHUB_WAYSIDES` (import TSV) and lines of `FREDHUB_LINES`, and
/// `<replay>.train.json` beside the replay: station position, the EOT facts of the train
/// (the replay has ITC only), and what the record must say.
#[test]
fn replay_train() {
    let (Ok(path), Ok(wf), Ok(lf)) = (
        std::env::var("FREDHUB_ITC_REPLAY"),
        std::env::var("FREDHUB_WAYSIDES"),
        std::env::var("FREDHUB_LINES"),
    ) else {
        eprintln!("SKIP: FREDHUB_ITC_REPLAY, FREDHUB_WAYSIDES or FREDHUB_LINES not set");
        return;
    };
    let exp: Value = serde_json::from_str(
        &std::fs::read_to_string(path.trim_end_matches(".jsonl").to_owned() + ".train.json")
            .unwrap(),
    )
    .unwrap();
    let ms = |s: &Value| {
        chrono::DateTime::parse_from_rfc3339(s.as_str().unwrap())
            .unwrap()
            .timestamp_millis()
    };
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    for line in std::fs::read_to_string(&path).unwrap().lines() {
        let r: Value = serde_json::from_str(line).unwrap();
        let (Some(ty), Some(hex)) = (r["type"].as_u64(), r["payload"].as_str()) else {
            continue;
        };
        if r["ok"] != true || ty > 255 {
            continue;
        }
        let bytes: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let fields =
            serde_json::to_value(fredhub_core::itc::link::parse(ty as u8, &bytes)).unwrap();
        let msg = json!({"schema": 1, "type": "itc_packet", "time": r["t"], "channel_hz": r["channel_hz"],
                         "mode": r["mode"], "link_type": ty, "len": r["len"], "payload": hex, "tail": "",
                         "rs": [0], "fields": fields});
        let ts = ms(&r["t"]);
        d.insert_itc_packet(ts, ts, &msg).unwrap();
        if let Some(b) = crate::itc_packet_beacon(&msg) {
            d.insert_itc_beacon(ts, &b).unwrap();
        }
    }
    let mut cur = 0;
    while let (c, k @ 1..) = d.itc_model_catch_up(cur, 5000, 600_000).unwrap() {
        cur = c;
        let _ = k;
    }
    let station = (
        exp["station"]["lat"].as_f64().unwrap(),
        exp["station"]["lon"].as_f64().unwrap(),
    );
    let mid = ms(&exp["head_at_station"]);
    let mut inp = d
        .train_inputs(
            mid - 3_600_000,
            mid + 3_600_000,
            0,
            900_000,
            &[720.0],
            Some(station),
        )
        .unwrap();
    // the EOT side, from the train file (no EOT frames in the replay)
    let e = &exp["eot"];
    let closest = ms(&e["closest"]);
    let mut eot = eot(e["unit_addr"].as_i64().unwrap(), closest);
    eot.train.start_ms = ms(&e["start"]);
    eot.train.end_ms = ms(&e["end"]);
    eot.doppler.speed_ms = e["doppler_ms"].as_f64();
    inp.eot.push(eot);
    let st = station_on_line(&inp);
    eprintln!("station on line: {st:?}");
    let trk = tracks(&inp);
    for t in &trk {
        let p = &t.passages;
        eprintln!(
            "track {} {} passages, groups {}..{}, {} .. {}",
            if t.rising { "rising" } else { "falling" },
            p.len(),
            p[0].group,
            p.last().unwrap().group,
            hm(p[0].drop_ms),
            hm(p.last().unwrap().drop_ms)
        );
    }
    if std::env::var("FREDHUB_ACTIVE_DEBUG").is_ok() {
        for t in &trk {
            for p in &t.passages {
                eprintln!(
                    "  P {} g{} mp {:?} drop {} clear {:?}",
                    if t.rising { "r" } else { "f" },
                    p.group,
                    p.mp.map(|m| (m * 100.0).round() / 100.0),
                    hm(p.drop_ms),
                    p.clear_ms.map(hm)
                );
            }
        }
    }
    let recs = build(&inp);
    eprintln!("METRICS replay 12-10: {}", metrics(&recs));
    let ours: Vec<&Value> = recs
        .iter()
        .filter(|r| r["unit_addr"] == e["unit_addr"])
        .collect();
    assert_eq!(ours.len(), 1, "one record with the EOT");
    let r = ours[0];
    let mut short = r.clone();
    for k in ["waysides", "legs", "transmitters"] {
        let n = short[k].as_array().map_or(0, |a| a.len());
        short[k] = json!(format!("[{n} items]"));
    }
    eprintln!("record: {}", serde_json::to_string_pretty(&short).unwrap());
    std::fs::write(
        std::env::temp_dir().join("replay-train-record.json"),
        serde_json::to_string_pretty(r).unwrap(),
    )
    .ok();
    // the Train page's form of the record (/api/trains/{id}): class, a value or a reason for
    // everything the page shows, aspects and continuous mileposts on every wayside. Written to
    // target/ (gitignored: real IDs) for the page's render test (scripts/js-test.sh).
    let mut stored = r.clone();
    stored["id"] = json!(1);
    let page = crate::train_page::detail(stored, &inp.lines, None);
    assert_eq!(page["class"], "train");
    assert!(
        crate::train_page::uncovered(&page).is_empty(),
        "no value and no reason: {:?}",
        crate::train_page::uncovered(&page)
    );
    let pws = page["waysides"].as_array().unwrap();
    assert_eq!(pws.len(), r["waysides"].as_array().unwrap().len());
    for w in pws {
        assert!(w["mp_cont"].is_number() || w["milepost"].is_null(), "{w}");
        assert!(
            w["to_aspect"].is_string(),
            "aspect of code {}: {w}",
            w["to"]
        );
        assert!(w["leg"].is_object() || w["none"]["leg"].is_string(), "{w}");
        assert!(
            w["clear_ms"].is_number() || w["none"]["clear"].is_string(),
            "{w}"
        );
    }
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/replay-train-detail.json");
    std::fs::write(&out, serde_json::to_string_pretty(&page).unwrap()).unwrap();
    eprintln!("Train page record: {}", out.display());
    let loco = r["locos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["radio_id"] == exp["radio"])
        .unwrap_or_else(|| panic!("loco {} not joined", exp["loco"]));
    assert_eq!(
        format!(
            "{} {}",
            loco["railroad"].as_str().unwrap(),
            loco["number"].as_str().unwrap()
        ),
        exp["loco"].as_str().unwrap()
    );
    let h = &exp["handover"];
    assert_eq!(loco["handover"]["from"], h["from"]);
    assert_eq!(loco["handover"]["to"], h["to"]);
    assert!((loco["handover"]["ms"].as_i64().unwrap() - ms(&h["at"])).abs() <= 5_000);
    assert_eq!(r["direction"]["value"], exp["direction"]);
    let head = r["at_station"]["head_ms"].as_i64().unwrap();
    assert!(
        (head - mid).abs() <= 60_000,
        "head at the station {}",
        hm(head)
    );
    let v = r["speeds"]["wayside"]["mph"].as_f64().unwrap();
    let want = exp["wayside_mph"].as_f64().unwrap();
    assert!(
        (v - want).abs() <= 6.0,
        "wayside speed {v} mph, train file {want}"
    );
    // the Live page's life of this train: every 30 s, the active trains from what had been
    // heard by then (A2). It must appear, approach with an ETA near the real head time, pass,
    // leave and be gone.
    let geo = crate::active::Geo::new(inp.lines.clone(), inp.waysides.clone(), Some(station));
    // followed by its wayside track: the EOT and the locomotives join it only near the station
    let track = r["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p.as_str().is_some_and(|p| p.starts_with("track:")))
        .cloned()
        .expect("the record has a wayside track");
    let ours = |a: &Value| a["parts"].as_array().is_some_and(|p| p.contains(&track));
    let active_at = |heard: i64, now: i64| -> Vec<Value> {
        let recs: Vec<Value> = build(&inp.until(heard))
            .into_iter()
            .enumerate()
            .map(|(i, mut r)| {
                r["id"] = json!(i);
                r
            })
            .collect();
        crate::active::active(&recs, &geo, now)
    };
    let e_start = ms(&e["start"]);
    let mut split = Vec::new(); // times the EOT showed as a row of its own
    let (mut states, mut etas) = (Vec::<String>::new(), Vec::new());
    let mut t = mid - 30 * 60_000;
    while t < mid + 40 * 60_000 {
        let recs: Vec<Value> = build(&inp.until(t))
            .into_iter()
            .enumerate()
            .map(|(i, mut r)| {
                r["id"] = json!(i);
                r
            })
            .collect();
        let all_a = crate::active::active(&recs, &geo, t);
        if std::env::var("FREDHUB_ACTIVE_DEBUG").is_ok() {
            for a in &all_a {
                eprintln!(
                    "ACT {} id={} kind={} state={} hidden={} mi={} pos={} unit={} ws={} locos={} parts={}",
                    hm(t),
                    a["id"],
                    a["kind"],
                    a["state"],
                    a["hidden"],
                    a["distance_mi"],
                    a["position"]["mp_cont"],
                    a["unit_addr"],
                    a["waysides"].as_array().map_or(0, |w| w.len()),
                    a["locos"].as_array().map_or(0, |w| w.len()),
                    a["parts"]
                );
            }
        }
        if t >= e_start + 60_000
            && all_a
                .iter()
                .any(|a| a["unit_addr"] == e["unit_addr"] && !ours(a))
        {
            split.push(hm(t));
        }
        if let Some(a) = all_a.iter().find(|a| ours(a)) {
            if t >= e_start + 60_000 && t < mid + 10 * 60_000 {
                assert_eq!(a["unit_addr"], e["unit_addr"], "EOT joined at {}", hm(t));
            }
        }
        let s = all_a
            .into_iter()
            .find(|a| ours(a))
            .map_or("gone".to_owned(), |a| {
                if let (Some(eta), Some(err)) = (a["eta_s"].as_f64(), a["eta_error_s"].as_f64()) {
                    etas.push((t, eta, err));
                }
                a["state"].as_str().unwrap_or("").to_owned()
            });
        if states.last() != Some(&s) {
            eprintln!("  {} {s}", hm(t));
            states.push(s);
        }
        t += 30_000;
    }
    let pos = |s: &str| states.iter().position(|x| x == s);
    let (ap, pa, le) = (pos("approaching"), pos("passing"), pos("leaving"));
    assert!(
        ap.is_some() && ap < pa && pa < le,
        "states in order: {states:?}"
    );
    assert_eq!(
        states.last().map(String::as_str),
        Some("gone"),
        "{states:?}"
    );
    // the ETA made in the last 10 minutes before the head: within its error (+1 min) of it
    for (t, eta, err) in &etas {
        eprintln!(
            "  ETA at {}: {:+.0} s from the head, error ±{err} s",
            hm(*t),
            (t + (*eta as i64) * 1000 - head) as f64 / 1000.0
        );
    }
    for (t, eta, err) in etas.iter().filter(|x| x.0 >= mid - 10 * 60_000) {
        let off = (t + (*eta as i64) * 1000 - head) as f64 / 1000.0;
        assert!(
            off.abs() <= err + 60.0,
            "ETA at {}: {off:+.0} s from the head, error ±{err} s",
            hm(*t)
        );
    }
    assert!(!etas.is_empty(), "an ETA while approaching");
    // early EOT join: one row from a minute after the EOT is first heard (0.13.0 showed the EOT
    // "heard" and the track "approaching" as two rows until the closest approach, ~20 min)
    assert!(split.is_empty(), "EOT as a row of its own at {split:?}");

    // passing starts when the extrapolated head reaches the station: every 5 s around it.
    // 0.13.0 waited for the model's head time from the last leg alone (22:19:29Z; the 30 s
    // steps above showed it at 22:19:44Z).
    let mut start = None;
    let mut t = mid - 3 * 60_000;
    while t < mid + 3 * 60_000 && start.is_none() {
        if active_at(t, t)
            .iter()
            .any(|a| ours(a) && a["state"] == "passing")
        {
            start = Some(t);
        }
        t += 5_000;
    }
    let start = start.expect("passing within 3 min of the head");
    eprintln!(
        "  passing from {} (head at the station {}, 0.13.0 22:19:44Z)",
        hm(start),
        hm(head)
    );
    assert!(
        start <= ms(&json!("2026-12-10T22:19:20Z")) && (start - head).abs() <= 45_000,
        "passing from {}",
        hm(start)
    );

    // positions against the replay's wayside times: a second before the head drops each
    // wayside, the extrapolated head (from the earlier waysides only) is near that wayside
    let line = &inp.lines[0];
    let mut ws: Vec<&Value> = r["waysides"].as_array().unwrap().iter().collect();
    ws.sort_by_key(|w| w["head_ms"].as_i64());
    let mut offs = Vec::new();
    for w in ws.iter().skip(3) {
        let (Some(t), Some(mp)) = (w["head_ms"].as_i64(), w["milepost"].as_f64()) else {
            continue;
        };
        if t < mid - 25 * 60_000 || t > mid + 5 * 60_000 {
            continue;
        }
        let Some(a) = active_at(t - 1000, t - 1000).into_iter().find(|a| ours(a)) else {
            continue;
        };
        let (pos, err) = (
            a["position"]["mp_cont"].as_f64().unwrap(),
            a["position"]["error_mi"].as_f64().unwrap(),
        );
        let d = if a["position"]["rising_mileposts"] == true {
            1.0
        } else {
            -1.0
        };
        let off = (line.cont(mp) - pos) * d;
        eprintln!(
            "  {} wayside MP {mp}: head at {pos:.2} ({}), {off:+.2} mi behind, error ±{err}",
            hm(t),
            a["position"]["method"].as_str().unwrap_or("")
        );
        offs.push((off, err));
    }
    assert!(offs.len() >= 8, "{offs:?}");
    // never ahead of a wayside not yet dropped; behind by at most its error and a quarter mile
    for (off, err) in &offs {
        assert!(*off >= -0.01 && *off <= err + 0.25, "{off} ±{err}");
    }
    let mut a: Vec<f64> = offs.iter().map(|o| o.0).collect();
    a.sort_by(f64::total_cmp);
    assert!(a[a.len() / 2] <= 0.3, "median {}", a[a.len() / 2]);
}

#[test]
fn shuttle_needs_handovers_over_hours() {
    // flapping at a boundary for half an hour (a train dwelling there) is not shuttling
    let v = visit(
        5,
        "49f005",
        "500",
        &[
            ("48f001", T0),
            ("48f002", T0 + 10 * MIN),
            ("48f001", T0 + 20 * MIN),
            ("48f002", T0 + 26 * MIN),
            ("48f001", T0 + 30 * MIN),
        ],
    );
    assert!(!shuttles(&v));
    // back and forth for hours: a local unit
    let v = visit(
        6,
        "49f006",
        "600",
        &[
            ("48f002", T0),
            ("48f001", T0 + 60 * MIN),
            ("48f002", T0 + 62 * MIN),
            ("48f001", T0 + 150 * MIN),
            ("48f002", T0 + 152 * MIN),
        ],
    );
    assert!(shuttles(&v));
}

/// Records from a copy of a live hub's data, fetched through its API (private): set
/// FREDHUB_PRODCOPY to a folder with `passes/*.json` (/api/passes/{id}), `dpu/*.json`
/// (/api/dpu/{id}), `itc.jsonl` (/api/itc/packets rows), plus FREDHUB_WAYSIDES, FREDHUB_LINES,
/// FREDHUB_LOCOS (TSV) and FREDHUB_STATION ("lat,lon"). Prints one line per record.
#[test]
#[ignore]
fn prod_copy() {
    let Ok(dir) = std::env::var("FREDHUB_PRODCOPY") else {
        return;
    };
    let env = |k: &str| std::env::var(k).unwrap();
    let path = std::env::var("FREDHUB_PRODCOPY_DB").unwrap_or(":memory:".into());
    let mut d = Db::open(&path, 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    d.import_waysides(
        &std::fs::read_to_string(env("FREDHUB_WAYSIDES")).unwrap(),
        1,
    )
    .unwrap();
    d.import_lines(&std::fs::read_to_string(env("FREDHUB_LINES")).unwrap(), 1)
        .unwrap();
    d.import_locos(&std::fs::read_to_string(env("FREDHUB_LOCOS")).unwrap(), 1)
        .unwrap();
    let mut frames: Vec<(i64, Value)> = Vec::new();
    for e in std::fs::read_dir(format!("{dir}/passes")).unwrap() {
        let v: Value = serde_json::from_slice(&std::fs::read(e.unwrap().path()).unwrap()).unwrap();
        for f in v["frames"].as_array().unwrap() {
            frames.push((f["ts_ms"].as_i64().unwrap(), f["msg"].clone()));
        }
    }
    frames.sort_by_key(|f| f.0);
    for (ts, m) in frames {
        d.insert(ts, m).unwrap();
    }
    let mut dpu: Vec<(i64, Value)> = Vec::new();
    for e in std::fs::read_dir(format!("{dir}/dpu")).unwrap() {
        let v: Value = serde_json::from_slice(&std::fs::read(e.unwrap().path()).unwrap()).unwrap();
        for m in v["messages"].as_array().unwrap() {
            dpu.push((m["ts_ms"].as_i64().unwrap(), m["msg"].clone()));
        }
    }
    dpu.sort_by_key(|f| f.0);
    for (ts, m) in dpu {
        d.insert_dpu(ts, &m).unwrap();
    }
    let mut rows: Vec<Value> = std::fs::read_to_string(format!("{dir}/itc.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    rows.sort_by_key(|r| r["id"].as_i64());
    for r in &rows {
        let ts = r["ts_ms"].as_i64().unwrap();
        d.insert_itc_packet(r["rx_ms"].as_i64().unwrap_or(ts), ts, r)
            .unwrap();
        if let Some(b) = crate::itc_packet_beacon(r) {
            d.insert_itc_beacon(ts, &b).unwrap();
        }
    }
    let mut cur = 0;
    while let (c, 1..) = d.itc_model_catch_up(cur, 5000, 600_000).unwrap() {
        cur = c;
    }
    let st: Vec<f64> = env("FREDHUB_STATION")
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let db = std::sync::Mutex::new(d);
    let (lo, hi) = (
        rows.iter()
            .filter_map(|r| r["ts_ms"].as_i64())
            .min()
            .unwrap()
            - 6 * 3_600_000,
        rows.iter()
            .filter_map(|r| r["ts_ms"].as_i64())
            .max()
            .unwrap()
            + 3_600_000,
    );
    let t0 = std::time::Instant::now();
    let n = rebuild(&db, lo, hi, 900_000, &[720.0], Some((st[0], st[1]))).unwrap();
    eprintln!(
        "prod copy: {n} records in {:.2} s",
        t0.elapsed().as_secs_f64()
    );
    // cost of keeping the model current (A4): the full last-day rebuild against the fast
    // update of the last 3 h, at the end of the data and across it, and the active trains
    let end = hi - 3_600_000;
    let time = |f: &dyn Fn(i64)| {
        let mut ms = Vec::new();
        for k in 0..6 {
            let now = end - k * 3_600_000;
            let t = std::time::Instant::now();
            f(now);
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        ms.sort_by(f64::total_cmp);
        (ms[ms.len() / 2], ms[ms.len() - 1])
    };
    let st2 = Some((st[0], st[1]));
    let full = time(&|now| {
        rebuild(
            &db,
            now - 86_400_000,
            now + 3_600_000,
            900_000,
            &[720.0],
            st2,
        )
        .unwrap();
    });
    let fast = time(&|now| {
        rebuild_window(
            &db,
            now - 3 * 3_600_000,
            now + 3_600_000,
            3 * 3_600_000,
            900_000,
            &[720.0],
            st2,
        )
        .unwrap();
    });
    let live = time(&|now| {
        db.lock()
            .unwrap()
            .live_now(now, st2, None, crate::active::APPROACH_MAX_MI)
            .unwrap();
    });
    eprintln!(
        "prod copy cost (median / max ms): full day {:.0} / {:.0}, fast 3 h {:.0} / {:.0}, active list {:.1} / {:.1}",
        full.0, full.1, fast.0, fast.1, live.0, live.1
    );
    // the active trains over the data, every 30 s, each from the records built with what
    // had been heard by then: how many at once, and how many train messages
    let mut prev = std::collections::BTreeMap::new();
    let (mut n_ev, mut n_max, mut steps) = (0usize, 0usize, 0usize);
    let all = db
        .lock()
        .unwrap()
        .train_inputs(lo, end, 0, 900_000, &[720.0], st2)
        .unwrap();
    let geo = crate::active::Geo::new(all.lines.clone(), all.waysides.clone(), st2);
    let mut t = lo + 6 * 3_600_000;
    while t < end {
        let recs: Vec<Value> = build(&all.until(t))
            .into_iter()
            .map(|mut r| {
                // ids as the store would keep them: by the first part
                r["id"] = json!(r["parts"][0].as_str().map(|k| k.len() as i64 * 1_000_003
                    + k.bytes()
                        .fold(0i64, |h, b| h.wrapping_mul(31).wrapping_add(b as i64))));
                r
            })
            .collect();
        let a = crate::active::active(&recs, &geo, t);
        if a.len() > n_max && std::env::var("FREDHUB_PRODCOPY_DEBUG").is_ok() {
            for x in &a {
                eprintln!(
                    "  t={} kind={} state={} src={} ws={} last={}s clear={:?}",
                    hm(t),
                    x["kind"],
                    x["state"],
                    x["sources"],
                    x["waysides"].as_array().map_or(0, |w| w.len()),
                    (t - x["last_ms"].as_i64().unwrap()) / 1000,
                    x["clear_ms"].as_i64().map(hm)
                );
            }
        }
        n_max = n_max.max(a.len());
        n_ev += crate::active::diff(&mut prev, &a).len();
        steps += 1;
        t += 30_000;
    }
    let (w, v): (i64, i64) = {
        let d = db.lock().unwrap();
        (
            d.conn
                .query_row("SELECT COUNT(*) FROM itc_wayside_changes", [], |r| r.get(0))
                .unwrap(),
            d.conn
                .query_row("SELECT COUNT(*) FROM itc_visit_bases", [], |r| r.get(0))
                .unwrap(),
        )
    };
    let hours = (end - lo - 6 * 3_600_000) as f64 / 3_600_000.0;
    eprintln!(
        "prod copy events: {:.1} h, at most {n_max} active trains, {n_ev} train messages ({:.1}/h) over {steps} steps; \
         {w} wayside changes, {v} visit segments in the data",
        hours,
        n_ev as f64 / hours
    );
    let recs = db.lock().unwrap().train_records(0, 1000).unwrap();
    for r in recs.iter().rev() {
        let locos: Vec<String> = r["locos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                format!(
                    "{}{}({})",
                    l["number"].as_str().unwrap_or(""),
                    if l["number"].is_null() {
                        l["radio_id"].as_str().unwrap()
                    } else {
                        ""
                    },
                    &l["confidence"].as_str().unwrap()[..4]
                )
            })
            .collect();
        eprintln!(
            "#{:<3} {:6} {} .. {} head {} dir {:5} unit {:6} ws {:>2} v {:>5} dop {:>5} len {:>5}/{:>5} locos {} dpu {} {:?}",
            r["id"], r["kind"].as_str().unwrap(), hm(r["span"]["start_ms"].as_i64().unwrap()),
            hm(r["span"]["end_ms"].as_i64().unwrap()),
            r["at_station"]["head_ms"].as_i64().map(hm).unwrap_or("-".into()),
            r["direction"]["value"].as_str().unwrap_or("-"), r["unit_addr"].to_string(),
            r["waysides"].as_array().map_or(0, |a| a.len()), r["speeds"]["wayside"]["mph"].to_string(),
            r["speeds"]["doppler"]["mph"].to_string(), r["length"]["block"]["miles"].to_string(),
            r["length"]["eot"]["miles"].to_string(), locos.join(","), r["dpu"]["train_key"],
            r["notes"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect::<Vec<_>>()
        );
    }
}

/// The tuning counts of a set of records (one line): classes, locos_only records that are
/// fragments of a train the same radio is joined to (within 60 min of its span), "fits N"
/// notes, train records that reach the station, and spans stretched by late block clears
/// (the track's last wayside counts a clear more than 30 min after its head).
pub(crate) fn metrics(recs: &[Value]) -> String {
    use std::collections::BTreeMap;
    let class = |r: &Value| crate::train_list::class(r);
    let span = |r: &Value| {
        (
            r["span"]["start_ms"].as_i64().unwrap_or(0),
            r["span"]["end_ms"].as_i64().unwrap_or(0),
        )
    };
    // radio -> spans of the train records it is joined to
    let mut joined: BTreeMap<String, Vec<(i64, i64)>> = BTreeMap::new();
    for r in recs.iter().filter(|r| class(r) == "train") {
        for l in r["locos"].as_array().into_iter().flatten() {
            if let Some(id) = l["radio_id"].as_str() {
                joined.entry(id.into()).or_default().push(span(r));
            }
        }
    }
    let lo: Vec<&Value> = recs.iter().filter(|r| class(r) == "locos_only").collect();
    let frag = lo
        .iter()
        .filter(|r| {
            let (a, b) = span(r);
            r["locos"].as_array().into_iter().flatten().any(|l| {
                joined
                    .get(l["radio_id"].as_str().unwrap_or(""))
                    .is_some_and(|v| {
                        v.iter()
                            .any(|&(x, y)| a <= y + 60 * MIN && b >= x - 60 * MIN)
                    })
            })
        })
        .count();
    let mut fits_recs = 0;
    let mut fits_radios: BTreeMap<String, usize> = BTreeMap::new();
    for r in recs.iter().filter(|r| class(r) == "train") {
        let mut any = false;
        for note in r["notes"].as_array().into_iter().flatten() {
            let t = note.as_str().unwrap_or("");
            if let Some(rest) = t.strip_prefix("locomotive radio ") {
                if let Some((radio, tail)) = rest.split_once(" fits ") {
                    let k: usize = tail
                        .split(' ')
                        .next()
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(0);
                    let e = fits_radios.entry(radio.into()).or_default();
                    *e = (*e).max(k);
                    any = true;
                }
            }
        }
        fits_recs += usize::from(any);
    }
    let fits_max = fits_radios.values().max().copied().unwrap_or(0);
    let trains: Vec<&Value> = recs.iter().filter(|r| class(r) == "train").collect();
    let tracks: Vec<&&Value> = trains.iter().filter(|r| r["waysides"].is_array()).collect();
    let at_st = tracks
        .iter()
        .filter(|r| r["at_station"]["head_ms"].is_i64())
        .count();
    let extrap = tracks
        .iter()
        .filter(|r| r["at_station"]["method"] == "extrapolated")
        .count();
    let (mut stretched, mut late, mut clears) = (0, 0, 0);
    for r in &tracks {
        let ws = r["waysides"].as_array().unwrap();
        // the track's part of the span ends at its last wayside's clear (if used)
        let last = ws.last().unwrap();
        let used = last["clear_rear"].as_bool().unwrap_or(true);
        if let (Some(h), Some(c), true) =
            (last["head_ms"].as_i64(), last["clear_ms"].as_i64(), used)
        {
            if c > h + 30 * MIN {
                stretched += 1;
                if std::env::var("FREDHUB_METRICS_DEBUG").is_ok() {
                    let d: Vec<String> = ws
                        .iter()
                        .map(|w| {
                            format!(
                                "{}{}:{}{}",
                                w["group"],
                                if w["control_point"] == true { "cp" } else { "" },
                                w["clear_ms"].as_i64().map_or("-".into(), |c| {
                                    ((c - w["head_ms"].as_i64().unwrap()) / 1000).to_string()
                                }),
                                if w["clear_rear"] == false { "x" } else { "" }
                            )
                        })
                        .collect();
                    eprintln!("  stretched #{}: {}", r["id"], d.join(" "));
                }
            }
        }
        let d: Vec<f64> = ws
            .iter()
            .filter_map(|w| {
                Some((w["clear_ms"].as_i64()? - w["head_ms"].as_i64()?) as f64 / 1000.0)
            })
            .collect();
        let lim = crate::waysides_page::late_clear_s(&d);
        clears += d.len();
        late += d.iter().filter(|x| **x > lim).count();
    }
    format!(
        "records {} | train {} (tracks {}, at station {}, extrapolated {}) | locos_only {} (fragments {}) | \
         ambiguous: {} records note {} radios, max fits {} | late clears {} of {} | spans stretched {}",
        recs.len(),
        trains.len(),
        tracks.len(),
        at_st,
        extrap,
        lo.len(),
        frag,
        fits_recs,
        fits_radios.len(),
        fits_max,
        late,
        clears,
        stretched
    )
}

/// The tuning counts of a prod-copy database made by `prod_copy` (FREDHUB_PRODCOPY_DB):
/// rebuilds every record over its data with the current rules and prints [`metrics`].
/// FREDHUB_STATION ("lat,lon") as for `prod_copy`.
#[test]
#[ignore]
fn prod_copy_metrics() {
    let (Ok(path), Ok(st)) = (
        std::env::var("FREDHUB_PRODCOPY_DB"),
        std::env::var("FREDHUB_STATION"),
    ) else {
        eprintln!("SKIP: FREDHUB_PRODCOPY_DB or FREDHUB_STATION not set");
        return;
    };
    let st: Vec<f64> = st.split(',').map(|s| s.parse().unwrap()).collect();
    let mut d = Db::open(&path, 120_000).unwrap();
    // a new ITC model version rebuilds the visits from the stored packets first
    let mut cur = d.itc_model_prepare().unwrap();
    while let (c, 1..) = d.itc_model_catch_up(cur, 5000, 600_000).unwrap() {
        cur = c;
    }
    let (lo, hi): (i64, i64) = d
        .conn
        .query_row("SELECT MIN(ts_ms), MAX(ts_ms) FROM itc_packets", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    let q = |sql: &str| -> i64 { d.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    eprintln!(
        "ITC model: {} visits (>= 3 sightings) of {} radios, {} radios without a road number; {} sightings",
        q("SELECT COUNT(*) FROM itc_visits WHERE sightings >= 3"),
        q("SELECT COUNT(DISTINCT radio_id) FROM itc_visits WHERE sightings >= 3"),
        q("SELECT COUNT(DISTINCT radio_id) FROM itc_visits v WHERE sightings >= 3
           AND NOT EXISTS (SELECT 1 FROM itc_locos l WHERE l.radio_id = v.radio_id)"),
        q("SELECT COUNT(*) FROM itc_sightings")
    );
    d.clear_train_records(i64::MIN).unwrap();
    let db = std::sync::Mutex::new(d);
    let t0 = std::time::Instant::now();
    let n = rebuild(
        &db,
        lo - 6 * 3_600_000,
        hi + 3_600_000,
        900_000,
        &[720.0],
        Some((st[0], st[1])),
    )
    .unwrap();
    eprintln!(
        "prod copy: {n} records in {:.2} s",
        t0.elapsed().as_secs_f64()
    );
    let recs = db.lock().unwrap().train_records(0, 100_000).unwrap();
    eprintln!("METRICS prod copy: {}", metrics(&recs));
    if let Ok(out) = std::env::var("FREDHUB_PRODCOPY_RECS") {
        std::fs::write(out, serde_json::to_string(&recs).unwrap()).unwrap();
    }
}

#[test]
fn eot_joins_an_approaching_track_early() {
    // northbound, head at the station at T0; its EOT heard from T0-8 min (head 5 mi out),
    // closest approach 90 s after the head
    let mut full = inputs(vec![]);
    run(&mut full, true, 34.0, T0, 150);
    let mut e = eot(5, T0 + 90_000);
    e.train.start_ms = T0 - 8 * MIN;
    full.eot.push(e);
    // T0-5 min: the track approaches (3 waysides), no closest approach yet: one record
    let recs = build(&full.until(T0 - 5 * MIN));
    assert_eq!(recs.len(), 1, "{recs:#?}");
    let r = &recs[0];
    assert_eq!(r["unit_addr"], 5);
    assert_eq!(r["eot"]["join"], "presence_overlap");
    assert_eq!(r["eot"]["confidence"], "possible");
    assert!(r["eot"]["closest"].is_null());
    assert!(r["none"]["eot"].is_null());
    // after the closest approach the join is confirmed by it, in the same record
    let recs = build(&full.until(T0 + 10 * MIN));
    assert_eq!(recs.len(), 1, "{recs:#?}");
    assert_eq!(recs[0]["eot"]["join"], "closest_approach");
    assert_eq!(recs[0]["eot"]["confidence"], "probable");
    assert_eq!(recs[0]["parts"], r["parts"]);
}

#[test]
fn no_early_join_while_two_trains_approach() {
    // northbound head at the station at T0, southbound at T0+2 min: when the EOT is first heard
    // (T0-8 min) both heads are 5-7 mi out on their sides. Either could own it.
    let mut full = inputs(vec![]);
    run(&mut full, true, 34.0, T0, 150);
    run(&mut full, false, 40.0, T0 + 2 * MIN, 120);
    let mut e = eot(7, T0 + 90_000);
    e.train.start_ms = T0 - 8 * MIN;
    full.eot.push(e);
    let recs = build(&full.until(T0 - 4 * MIN));
    let t = with_track(&recs);
    assert_eq!(t.len(), 2, "{recs:#?}");
    for r in &t {
        assert!(r["unit_addr"].is_null(), "{r:#}");
        assert_eq!(r["none"]["eot"], "ambiguous");
    }
    assert!(recs
        .iter()
        .any(|r| r["unit_addr"] == 7 && r["waysides"].is_null()));
    // its closest approach decides: 90 s after the northbound's head
    let recs = build(&full.until(T0 + 10 * MIN));
    let nb = with_track(&recs)
        .into_iter()
        .find(|r| r["direction"]["value"] == "north")
        .unwrap();
    assert_eq!(nb["unit_addr"], 7);
    assert_eq!(nb["eot"]["join"], "closest_approach");
}

#[test]
fn a_parked_eot_does_not_join_early() {
    let mut full = inputs(vec![]);
    run(&mut full, true, 34.0, T0, 150);
    let mut e = eot(9, T0 + 90_000);
    e.train.start_ms = T0 - 8 * MIN;
    e.train.moving_frames = 0;
    full.eot.push(e);
    let recs = build(&full.until(T0 - 5 * MIN));
    assert_eq!(recs.len(), 2, "{recs:#?}");
}

/// A7 from a made-up line: three waysides imported out of milepost order (one without a
/// position), the station between the first two.
#[test]
fn line_geometry_from_a_made_up_line() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    db.itc_model_prepare().unwrap();
    let st = Some((lat_of(103.0), LON + 0.001));
    assert_eq!(db.line_geometry(st).unwrap()["reason"], "no_line_data");
    db.import_lines(
        "railroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus\tevidence\n\
         802\t999\tnorth\tsouth\tfalling\t104.0=110.0\tinferred\tmade up\n",
        1,
    )
    .unwrap();
    assert_eq!(db.line_geometry(None).unwrap()["reason"], "no_station");
    assert_eq!(
        db.line_geometry(st).unwrap()["reason"],
        "no_wayside_positions"
    );
    // continuous 106 is signed 112 (past the equation 104 = 110)
    let tsv = format!(
        "wiu\tname\tmilepost\tlat\tlon\tposition_error_m\tswitches\tsignals\n\
         780299901203\tCP Made Up\t112.0\t{}\t{LON}\t50\t1\t3\n\
         780299901003\t\t100.0\t{}\t{LON}\t80\t0\t2\n\
         780299901103\t\t102.5\t\t\t\t0\t2\n",
        lat_of(106.0),
        lat_of(100.0)
    );
    db.import_waysides(&tsv, 1).unwrap();
    let g = db.line_geometry(st).unwrap();
    assert_eq!(g["line"]["railroad"], 802);
    assert_eq!(g["line"]["first_signal"], "falling");
    assert_eq!(
        g["line"]["equations"][0],
        json!({"back": 104.0, "ahead": 110.0})
    );
    let s = &g["station"];
    assert!((s["mp_cont"].as_f64().unwrap() - 103.0).abs() < 0.05, "{s}");
    assert!(
        (s["milepost"].as_f64().unwrap() - 103.0).abs() < 0.05,
        "{s}"
    );
    let ws = g["waysides"].as_array().unwrap();
    let mps: Vec<f64> = ws.iter().map(|w| w["mp_cont"].as_f64().unwrap()).collect();
    assert_eq!(mps, vec![100.0, 102.5, 106.0]);
    assert_eq!(ws[2]["milepost"], 112.0);
    assert_eq!(ws[2]["name"], "CP Made Up");
    assert!(ws[1]["lat"].is_null());
    // not heard yet: the imported layout's signals, signal 1 facing falling, the others rising
    let sig = ws[2]["signals"].as_array().unwrap();
    assert_eq!(sig.len(), 3);
    assert_eq!(sig[0]["facing"], "falling");
    assert_eq!(sig[1]["facing"], "rising");
    assert_eq!(sig[2]["facing"], "rising");
    assert!(sig[0]["code"].is_null());
    assert_eq!(g["approach_max_mi"], crate::active::APPROACH_MAX_MI);
    // signal 2 with a direction of its own: only that one changes
    db.import_waysides("wiu\tsignal_directions\n780299901203\t2=falling\n", 2)
        .unwrap();
    let g = db.line_geometry(st).unwrap();
    let w = &g["waysides"][2];
    let facing: Vec<&Value> = (0..3).map(|i| &w["signals"][i]["facing"]).collect();
    assert_eq!(facing, ["falling", "falling", "rising"]);
    assert_eq!(
        w["signal_directions"],
        json!([{"n": 2, "facing": "falling"}])
    );
    assert_eq!(g["waysides"][0]["signals"], ws[0]["signals"]);
}

/// Another made-up line, `ln`, with its waysides where `place` puts their continuous mileposts,
/// and the station of [`inputs`].
fn other_line(ln: i64, place: impl Fn(f64) -> (f64, f64)) -> Inputs {
    let mut o = inputs(vec![]);
    o.lines[0].line = ln;
    for (w, c) in o.waysides.iter_mut().zip(&mut o.changes) {
        let (lat, lon) = place(w.milepost.unwrap());
        (w.lat, w.lon, w.line) = (Some(lat), Some(lon), ln);
        w.wiu = format!("7{RR}{ln}{:03}03", w.group);
        c.wiu = w.wiu.clone();
    }
    o
}

/// Both lines at one station.
fn both(mut a: Inputs, b: Inputs) -> Inputs {
    a.lines.extend(b.lines);
    a.waysides.extend(b.waysides);
    a.changes.extend(b.changes);
    a
}

/// `m` metres east of the first line.
fn east(m: f64) -> impl Fn(f64) -> (f64, f64) {
    move |c| (lat_of(c), LON + m / 85_276.0)
}

/// East to west, across the first line at milepost 106.5 (1/2 mile south of the station).
fn across(c: f64) -> (f64, f64) {
    (lat_of(106.5), LON + (c - 107.0) * M_PER_MILE / 85_276.0)
}

/// (line, milepost to 0.1) of each line the station is on.
fn places(i: &Inputs) -> Vec<(i64, f64)> {
    station_on_lines(i)
        .iter()
        .map(|s| (i.lines[s.line].line, (s.mp * 10.0).round() / 10.0))
        .collect()
}

#[test]
fn the_lines_that_the_station_is_on() {
    let one = inputs(vec![]);
    assert_eq!(places(&one), [(LN, 107.0)]);
    // the nearest line counts at any distance, and past its end
    let mut far = inputs(vec![]);
    far.station = Some((lat_of(150.0), LON + 0.3));
    assert_eq!(places(&far), [(LN, 120.0)]);
    // a second line beside the station, in any order of the import
    let near = other_line(888, east(1500.0));
    assert_eq!(
        places(&both(one.clone(), near.clone())),
        [(LN, 107.0), (888, 107.0)]
    );
    assert_eq!(
        places(&both(near, one.clone())),
        [(LN, 107.0), (888, 107.0)]
    );
    let x = places(&both(one.clone(), other_line(888, across)));
    assert_eq!((x.len(), x[0].0, x[1].0), (2, LN, 888));
    assert!((x[1].1 - 107.0).abs() < 0.3, "{x:?}");
    // too far away, or it ends before the station
    let far = other_line(888, east(6000.0));
    assert_eq!(places(&both(one.clone(), far)), [(LN, 107.0)]);
    let ends = other_line(888, |c| (lat_of(c - 14.0), LON));
    assert_eq!(places(&both(one.clone(), ends)), [(LN, 107.0)]);
    // no line, no positions, no station
    let mut none = one.clone();
    none.lines.clear();
    assert!(places(&none).is_empty());
    let mut none = one.clone();
    none.waysides.iter_mut().for_each(|w| w.lat = None);
    assert!(places(&none).is_empty());
    let mut none = both(one, other_line(888, east(1500.0)));
    none.station = None;
    assert!(places(&none).is_empty());
}

#[test]
fn a_train_on_the_second_line_passes_the_station() {
    for (name, place) in [
        ("beside", Box::new(east(1500.0)) as Box<dyn Fn(f64) -> _>),
        ("across", Box::new(across)),
    ] {
        let mut b = other_line(888, place);
        run(&mut b, true, 34.0, T0, 150);
        let mut inp = both(inputs(vec![]), b);
        inp.eot.push(eot(5, T0 + 90_000));
        let recs = build(&inp);
        assert_eq!(recs.len(), 1, "{name}: {recs:#?}");
        let r = &recs[0];
        assert_eq!(r["line"]["line"], 888, "{name}");
        let head = r["at_station"]["head_ms"].as_i64().unwrap();
        assert!((head - T0).abs() < 40_000, "{name}: {}", head - T0);
        assert_eq!(r["unit_addr"], 5, "{name}");
        assert_eq!(r["eot"]["join"], "closest_approach", "{name}");
        assert!(r["speeds"]["wayside"]["mph"].is_number(), "{name}");
        assert!(r["length"]["block"]["miles"].is_number(), "{name}");
        assert!(r["none"]["at_station"].is_null(), "{name}");
    }
    // on a line that the station is not on: no time at the station, as before
    let mut b = other_line(888, east(6000.0));
    run(&mut b, true, 34.0, T0, 150);
    let recs = build(&both(inputs(vec![]), b));
    assert_eq!(recs[0]["none"]["at_station"], "no_station_on_line");
}

#[test]
fn trains_on_two_lines_at_once() {
    let on_both = |t2: i64| {
        let mut a = inputs(vec![]);
        run(&mut a, true, 34.0, T0, 150);
        let mut b = other_line(888, east(1500.0));
        run(&mut b, true, 34.0, t2, 150);
        both(a, b)
    };
    let line_of_eot = |i: &Inputs| {
        let recs = build(i);
        assert_eq!(with_track(&recs).len(), 2, "{recs:#?}");
        let r = recs.iter().find(|r| r["unit_addr"] == 5).unwrap();
        r["line"]["line"].as_i64()
    };
    // 7 minutes apart: the rear device is the one of the train that passed just before it
    let mut i = on_both(T0 + 7 * MIN);
    i.eot.push(eot(5, T0 + 7 * MIN + 90_000));
    assert_eq!(line_of_eot(&i), Some(888));
    i.eot[0] = eot(5, T0 + 90_000);
    assert_eq!(line_of_eot(&i), Some(LN));
    // at the same time: no guess, and both trains say so
    let mut i = on_both(T0 + 20_000);
    i.eot.push(eot(5, T0 + 90_000));
    assert_eq!(line_of_eot(&i), None);
    let recs = build(&i);
    for r in with_track(&recs) {
        assert_eq!(r["none"]["eot"], "ambiguous");
        assert!(r["at_station"]["head_ms"].is_number());
    }
    // while both are on their way: also no guess
    i.eot[0].train.start_ms = T0 - 8 * MIN;
    let early = i.until(T0 - 4 * MIN);
    assert_eq!(line_of_eot(&early), None);
}

#[test]
fn the_doppler_speed_uses_the_line_of_the_train() {
    let fit = |track_m, mph: f64| trains::Fit {
        track_m,
        result: Ok(trains::Speed {
            speed_ms: mph / 2.236_936,
            speed_mph: mph,
            speed_kmh: mph * 1.609_344,
            closest_ms: T0 + 90_000,
            bursts: 20,
            rms_hz: 1.0,
            ratio: 0.1,
        }),
    };
    let mut e = eot(5, T0 + 90_000);
    e.doppler.json = json!({"none": "line_not_known"});
    e.fits = vec![fit(320.0, 45.0), fit(1100.0, 33.0)];
    let trial = |ln: i64, e: &Eot| {
        let (mut a, mut b) = (inputs(vec![]), other_line(888, east(1500.0)));
        run(if ln == LN { &mut a } else { &mut b }, true, 34.0, T0, 150);
        let mut i = both(a, b);
        i.eot.push(e.clone());
        let r = build(&i).remove(0);
        assert_eq!(r["line"]["line"], ln);
        (r["doppler_trial"]["speed_mph"].as_f64(), r["speed"].clone())
    };
    let not_proven = json!({"none": "not_proven"});
    assert_eq!(trial(LN, &e), (Some(45.0), not_proven.clone()));
    assert_eq!(trial(888, &e), (Some(33.0), not_proven));
    // no track at about the distance of the line: still not known
    e.fits[0].track_m = 2300.0;
    assert_eq!(trial(888, &e).0, Some(33.0));
    e.fits[1].track_m = 100.0;
    assert_eq!(trial(888, &e), (None, json!({"none": "line_not_known"})));
    // alone, its line is not known
    let mut i = both(inputs(vec![]), other_line(888, east(1500.0)));
    i.eot.push(e);
    assert_eq!(build(&i)[0]["speed"]["none"], "line_not_known");
}

/// The API with two lines: the nearest one as before, the other one beside it.
#[test]
fn line_api_with_two_lines() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    db.itc_model_prepare().unwrap();
    let i = both(inputs(vec![]), other_line(888, east(1500.0)));
    let mut tsv = "wiu\tmilepost\tlat\tlon\tswitches\tsignals\n".to_string();
    for w in &i.waysides {
        tsv += &format!(
            "{}\t{}\t{}\t{}\t0\t2\n",
            w.wiu,
            w.milepost.unwrap(),
            w.lat.unwrap(),
            w.lon.unwrap()
        );
    }
    db.import_waysides(&tsv, 1).unwrap();
    let head = "railroad\tline\trising\tfalling\tfirst_signal\n";
    db.import_lines(&format!("{head}802\t999\tnorth\tsouth\tfalling\n"), 1)
        .unwrap();
    let g = db.line_geometry(i.station).unwrap();
    assert_eq!(g["more"], json!([]));
    db.import_lines(&format!("{head}802\t888\teast\twest\tfalling\n"), 1)
        .unwrap();
    let g2 = db.line_geometry(i.station).unwrap();
    assert_eq!(g2["line"], g["line"]);
    assert_eq!(g2["waysides"], g["waysides"]);
    assert_eq!(g2["more"][0]["line"]["line"], 888);
    assert_eq!(g2["more"][0]["waysides"].as_array().unwrap().len(), 11);
    assert_eq!(g2["more"][0]["station"]["milepost"], 107.0);
    let (line, lines) = db.line_info(i.station).unwrap();
    assert_eq!(line["line"], 999);
    for l in lines.as_array().unwrap() {
        assert_eq!(l["station_milepost"], 107.0, "{l}");
    }
    // the Signals page marks the station on either line
    for l in ["802:999", "802:888"] {
        let h = db
            .wayside_history(Some(l), None, i.station, 0, 1, false)
            .unwrap()
            .unwrap();
        assert_eq!(h.line["station_mp_cont"], 107.0, "{l}");
        assert_eq!(h.lines[0]["key"], "802:999");
    }
}

/// Cost of `build` on a busy synthetic day: 48 trains, every 30 min, alternating directions,
/// each with an EOT presence (half without a closest approach yet). Run with --ignored.
#[test]
#[ignore]
fn bench_build_day() {
    let mut inp = inputs(vec![]);
    for k in 0..48 {
        let t = T0 + k * 30 * MIN;
        run(&mut inp, k % 2 == 0, 30.0 + (k % 5) as f64 * 5.0, t, 150);
        let mut e = eot(1000 + k, t + 90_000);
        e.train.start_ms = t - 8 * MIN;
        if k % 2 == 1 {
            e.closest = None;
        }
        inp.eot.push(e);
    }
    let n = 30;
    let t0 = std::time::Instant::now();
    let mut recs = 0;
    for _ in 0..n {
        recs = build(&inp).len();
    }
    eprintln!(
        "BENCH build: {recs} records, {:.2} ms per build",
        t0.elapsed().as_secs_f64() * 1000.0 / n as f64
    );
}

/// One ITC packet of the replay, kept small (the parsed message of every packet at once took
/// hundreds of MB per test): the message is built when it is inserted.
pub(crate) struct ReplayPacket {
    pub ts: i64,
    t: String,
    ty: u8,
    hex: String,
    channel_hz: Value,
    mode: Value,
    len: Value,
}

impl ReplayPacket {
    /// The hub message, `shift_ms` later than heard.
    pub(crate) fn msg(&self, shift_ms: i64) -> Value {
        let bytes: Vec<u8> = (0..self.hex.len() / 2)
            .map(|i| u8::from_str_radix(&self.hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let fields = serde_json::to_value(fredhub_core::itc::link::parse(self.ty, &bytes)).unwrap();
        let time = if shift_ms == 0 {
            json!(self.t)
        } else {
            json!(chrono::DateTime::from_timestamp_millis(self.ts + shift_ms)
                .unwrap()
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        };
        json!({"schema": 1, "type": "itc_packet", "time": time, "channel_hz": self.channel_hz,
               "mode": self.mode, "link_type": self.ty, "len": self.len, "payload": self.hex, "tail": "",
               "rs": [0], "fields": fields})
    }
}

/// The replay's ITC packets, in the order heard.
pub(crate) fn replay_packets(path: &str) -> Vec<ReplayPacket> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let mut r: Value = serde_json::from_str(line).unwrap();
        let (Some(ty), Some(hex)) = (r["type"].as_u64(), r["payload"].as_str()) else {
            continue;
        };
        if r["ok"] != true || ty > 255 {
            continue;
        }
        let t = r["t"].as_str().unwrap().to_owned();
        let ts = chrono::DateTime::parse_from_rfc3339(&t)
            .unwrap()
            .timestamp_millis();
        out.push(ReplayPacket {
            ts,
            t,
            ty: ty as u8,
            hex: hex.to_owned(),
            channel_hz: r["channel_hz"].take(),
            mode: r["mode"].take(),
            len: r["len"].take(),
        });
    }
    out
}

/// The locomotives of each record anchored in [from, to), by the record's first part:
/// radio IDs in handover order.
pub(crate) fn locos_by_record(recs: &[Value], from: i64, to: i64) -> BTreeMap<String, Vec<String>> {
    recs.iter()
        .filter(|r| (from..to).contains(&r["anchor_ms"].as_i64().unwrap_or(0)))
        .filter_map(|r| {
            let key = r["parts"][0].as_str()?.to_owned();
            let mut l: Vec<(i64, String)> = r["locos"]
                .as_array()?
                .iter()
                .map(|l| {
                    (
                        l["handover"]["ms"].as_i64().unwrap_or(i64::MAX),
                        l["radio_id"].as_str().unwrap_or("").to_owned(),
                    )
                })
                .collect();
            l.sort();
            Some((key, l.into_iter().map(|x| x.1).collect()))
        })
        .collect()
}

/// Session 9 saw a train named by one locomotive in "Earlier today" (records of the full
/// update) and by three others on its active card (the fast update). The replay is fed to a
/// hub database as it was heard, and the hub's update sequence runs on it (a full update every
/// 5 minutes, fast ones in between). At every step the stored records that a fast update
/// rewrites must have the locomotives, in handover order, that a full update would give them,
/// and no part may be in two stored records.
#[test]
fn replay_full_and_fast_agree() {
    let (Ok(path), Ok(wf), Ok(lf)) = (
        std::env::var("FREDHUB_ITC_REPLAY"),
        std::env::var("FREDHUB_WAYSIDES"),
        std::env::var("FREDHUB_LINES"),
    ) else {
        eprintln!("SKIP: FREDHUB_ITC_REPLAY, FREDHUB_WAYSIDES or FREDHUB_LINES not set");
        return;
    };
    let exp: Value = serde_json::from_str(
        &std::fs::read_to_string(path.trim_end_matches(".jsonl").to_owned() + ".train.json")
            .unwrap(),
    )
    .unwrap();
    let station = Some((
        exp["station"]["lat"].as_f64().unwrap(),
        exp["station"]["lon"].as_f64().unwrap(),
    ));
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    // the replay several times, each copy after a quiet gap longer than the fast update's
    // look-back (as on prod, where a wayside can be quiet for hours): records far older than
    // the fast window, and waysides whose last change before a train is 9 h old
    let one = replay_packets(&path);
    let len = one.last().unwrap().ts - one[0].ts + 7 * 3_600_000;
    let copies: i64 = std::env::var("FREDHUB_REPLAY_COPIES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    // (time, packet, shift): the message is built when inserted
    let mut pk = Vec::new();
    for c in 0..copies {
        for (i, p) in one.iter().enumerate() {
            pk.push((p.ts + c * len, i, c * len));
        }
    }
    let (first, last) = (pk[0].0, pk.last().unwrap().0);
    let step_ms: i64 = std::env::var("FREDHUB_REPLAY_STEP_S")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .map_or(60_000, |s| s * 1000);
    let (gap, track_m) = (900_000, [720.0]);
    let db = std::sync::Mutex::new(d);
    let mut next = 0;
    let mut t = first + 60_000;
    let mut last_full = i64::MIN / 2;
    let (mut steps, mut with_locos, mut bad) = (0, 0, Vec::new());
    let mut timing: BTreeMap<String, (u32, f64)> = BTreeMap::new();
    while t <= last + 20 * 60_000 {
        {
            let mut d = db.lock().unwrap();
            while next < pk.len() && pk[next].0 <= t {
                let (ts, i, shift) = pk[next];
                let m = one[i].msg(shift);
                d.insert_itc_packet_model(ts, ts, &m, true, 600_000, &mut Vec::new())
                    .unwrap();
                if let Some(b) = crate::itc_packet_beacon(&m) {
                    d.insert_itc_beacon(ts, &b).unwrap();
                }
                next += 1;
            }
        }
        // the hub's loop: a full update every 5 minutes, fast updates in between
        let how = if t - last_full >= 5 * MIN {
            last_full = t;
            Update::Full
        } else {
            Update::Fast
        };
        let t0 = std::time::Instant::now();
        update(&db, how, t, gap, &track_m, station).unwrap();
        let e = timing.entry(format!("{how:?}")).or_insert((0u32, 0f64));
        (e.0, e.1) = (e.0 + 1, e.1 + t0.elapsed().as_secs_f64() * 1000.0);
        let d = db.lock().unwrap();
        // what a full update would say now, against what is stored: the records a fast update
        // rewrites (anchored in its window)
        let (from, to, _) = Update::Fast.window(t);
        let (ffrom, fto, fmargin) = Update::Full.window(t);
        let full_now = build(
            &d.train_inputs(ffrom, fto, fmargin, gap, &track_m, station)
                .unwrap(),
        );
        let want = locos_by_record(&full_now, from, to);
        let stored_recs = d.train_records(0, 1_000_000).unwrap();
        let stored = locos_by_record(&stored_recs, from, to);
        with_locos += stored
            .iter()
            .filter(|(k, l)| k.starts_with("track:") && !l.is_empty())
            .count();
        if stored != want {
            bad.push(format!(
                "{} after {how:?}: stored {stored:?}\n          full  {want:?}",
                hm(t)
            ));
        }
        // no part in two stored records (one train shown twice, with different locomotives)
        let mut seen: BTreeMap<String, i64> = BTreeMap::new();
        for r in &stored_recs {
            for k in r["parts"].as_array().unwrap() {
                let k = k.as_str().unwrap().to_owned();
                if let Some(o) = seen.insert(k.clone(), r["id"].as_i64().unwrap()) {
                    bad.push(format!(
                        "{} after {how:?}: part {k} in records {o} and {}",
                        hm(t),
                        r["id"]
                    ));
                }
            }
        }
        drop(d);
        steps += 1;
        // through a quiet gap in larger steps (the full updates still run every 5 minutes)
        t += match pk.get(next) {
            Some(p) if p.0 - t > 30 * MIN && t - pk[next - 1].0 > 30 * MIN => 5 * MIN,
            _ => step_ms,
        };
    }
    eprintln!(
        "{steps} steps, {with_locos} stored track records with locomotives; {} problems",
        bad.len()
    );
    for (k, (n, ms)) in &timing {
        eprintln!("  {k} update: {n} runs, {:.1} ms per run", ms / *n as f64);
    }
    for b in bad.iter().take(12) {
        eprintln!("  {b}");
    }
    assert!(
        with_locos > 0,
        "no locomotive joined a track: the test proves nothing"
    );
    assert!(bad.is_empty(), "{} problems", bad.len());
}

/// Line data imported while the records are built again: some of them have the old line data, so
/// they are not marked as current, and the next check builds them once more.
#[test]
fn a_line_import_during_a_rebuild_counts() {
    struct Importing(std::sync::Mutex<Db>, std::cell::Cell<bool>);
    impl Store for Importing {
        fn read<T>(&self, f: impl FnOnce(&Db) -> anyhow::Result<T>) -> anyhow::Result<T> {
            if self.1.replace(false) {
                let tsv = "railroad\tline\trising\tfalling\tfirst_signal\n802\t999\tnorth\tsouth\trising\n";
                self.0.lock().unwrap().import_lines(tsv, 1)?;
            }
            f(&self.0.lock().unwrap())
        }
        fn write<T>(&self, f: impl FnOnce(&mut Db) -> anyhow::Result<T>) -> anyhow::Result<T> {
            f(&mut self.0.lock().unwrap())
        }
    }
    let db = Importing(Db::open(":memory:", 120_000).unwrap().into(), true.into());
    let current = || db.0.lock().unwrap().train_model_current().unwrap();
    rebuild_all(&db, T0, 0, 900_000, &[], None).unwrap();
    assert!(!current(), "the import is ignored");
    rebuild_all(&db, T0, 0, 900_000, &[], None).unwrap();
    assert!(current());
}
