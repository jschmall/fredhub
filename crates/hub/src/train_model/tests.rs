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
        });
        if let Some(next) = ws.get(i + 1) {
            s[sig] = 8;
            inp.changes.push(Change {
                wiu: w.wiu.clone(),
                ts_ms: at(next) + clear_s * 1000,
                signals: s.clone(),
            });
            s[sig] = 3;
            inp.changes.push(Change {
                wiu: w.wiu.clone(),
                ts_ms: at(next) + clear_s * 1000 + 600_000,
                signals: s,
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
        speed: json!({"none": "no_clear_pass"}),
        closest: Some((closest, "rf_peak", 35.0)),
        speed_ms: None,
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
    let l = line(vec![(288.72, 295.67)]);
    assert_eq!(l.cont(250.0), 250.0);
    assert!((l.cont(296.23) - 289.28).abs() < 1e-9);
    // VP284 -> VP296 across the equation: 5.07 miles, not 12.02
    assert!(((l.cont(296.23) - l.cont(284.21)) - 5.07).abs() < 1e-9);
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

#[test]
fn doppler_far_from_the_wayside_speed_is_flagged() {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    let mut e = eot(9, T0 + 90_000);
    e.speed_ms = Some(45.0); // 100.7 mph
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
    });
    inp.changes.push(Change {
        wiu: w,
        ts_ms: T0 + MIN,
        signals: vec![3, 3],
    });
    assert!(tracks(&inp).is_empty());
    // unknown codes are neither proceed nor occupied
    let w = inp.waysides[4].wiu.clone();
    inp.changes.push(Change {
        wiu: w,
        ts_ms: T0,
        signals: vec![3, 31],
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
        db.train_record_lookup(Some(&part), None)
            .unwrap()
            .map(|x| x.0),
        Some(id)
    );
    assert_eq!(db.train_record_lookup(Some("dpu:999"), None).unwrap(), None);
    assert_eq!(db.train_record_lookup(Some("eot:5"), None).unwrap(), None); // whole parts only
    assert_eq!(db.train_record_lookup(Some("%"), None).unwrap(), None);
    assert_eq!(
        db.train_record_lookup(Some("dpu:999"), Some(T0))
            .unwrap()
            .map(|x| x.0),
        Some(id)
    );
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
            Some(720.0),
            Some(station),
        )
        .unwrap();
    // the EOT side, from the train file (no EOT frames in the replay)
    let e = &exp["eot"];
    let closest = ms(&e["closest"]);
    let mut eot = eot(e["unit_addr"].as_i64().unwrap(), closest);
    eot.train.start_ms = ms(&e["start"]);
    eot.train.end_ms = ms(&e["end"]);
    eot.speed_ms = e["doppler_ms"].as_f64();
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
    let recs = build(&inp);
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
                    "ACT {} id={} kind={} state={} unit={} ws={} locos={} parts={}",
                    hm(t),
                    a["id"],
                    a["kind"],
                    a["state"],
                    a["unit_addr"],
                    a["waysides"].as_array().map_or(0, |w| w.len()),
                    a["locos"].as_array().map_or(0, |w| w.len()),
                    a["parts"]
                );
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
    let n = rebuild(&db, lo, hi, 900_000, Some(720.0), Some((st[0], st[1]))).unwrap();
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
            Some(720.0),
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
            Some(720.0),
            st2,
        )
        .unwrap();
    });
    let live = time(&|now| {
        db.lock().unwrap().live_now(now, st2).unwrap();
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
        .train_inputs(lo, end, 0, 900_000, Some(720.0), st2)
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
