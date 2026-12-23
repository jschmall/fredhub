use super::*;
use crate::train_model::tests::{eot, inputs, run, visit, T0};
use crate::train_model::{build, Inputs};
use crate::{dpu, trains};

const MIN: i64 = 60_000;
const H: i64 = 3_600_000;

/// A made-up day: a northbound train with EOT, HOT and a locomotive (head at T0), a southbound
/// track alone (T0+2 h), a parked EOT (T0+5 h), HOT polling an EOT not heard (T0+6 h), a
/// locomotive on no train (T0+8 h) and a DPU train alone (T0+10 h).
pub(crate) fn fixture() -> (Inputs, Vec<Value>) {
    let mut inp = inputs(vec![]);
    run(&mut inp, true, 34.0, T0, 150);
    inp.eot.push(eot(12345, T0 + 100_000));
    inp.visits.push(visit(
        1,
        "49f001",
        "100",
        &[("48f001", T0 - 40 * MIN), ("48f002", T0 + 3 * MIN)],
    ));
    run(&mut inp, false, 40.0, T0 + 2 * H, 120);
    let mut idle = eot(222, T0 + 5 * H);
    idle.train.kind = trains::Kind::Idle;
    idle.train.moving_frames = 0;
    idle.closest = None;
    idle.doppler = Default::default();
    idle.train.min_pressure = Some(0);
    idle.train.max_pressure = Some(2);
    inp.eot.push(idle);
    let mut poll = eot(333, T0 + 6 * H);
    poll.train.kind = trains::Kind::Polling;
    poll.train.eot_frames = 0;
    poll.train.min_pressure = None;
    poll.train.max_pressure = None;
    poll.closest = None;
    poll.doppler = Default::default();
    inp.eot.push(poll);
    inp.visits
        .push(visit(2, "49f002", "200", &[("48f003", T0 + 8 * H)]));
    inp.dpu.push(dpu::Train {
        id: 77,
        station: None,
        freq_hz: 457_950_000,
        train_key: "k1".into(),
        start_ms: T0 + 10 * H,
        end_ms: T0 + 10 * H + 20 * MIN,
        messages: 30,
        units: vec![],
    });
    let recs = build(&inp);
    (inp, recs)
}

fn db() -> Db {
    let mut d = Db::open(":memory:", 120_000).unwrap();
    let (_, recs) = fixture();
    d.store_train_records(T0 - 24 * H, T0 + 24 * H, &recs)
        .unwrap();
    d
}

fn all() -> Query {
    Query {
        since: 0,
        until: i64::MAX,
        limit: 1000,
        ..Default::default()
    }
}

#[test]
fn classes_and_counts() {
    let l = db().train_list(&all()).unwrap();
    let classes: Vec<&str> = l
        .trains
        .iter()
        .map(|r| r["class"].as_str().unwrap())
        .collect();
    // newest first by anchor
    assert_eq!(
        classes,
        [
            "dpu_only",
            "locos_only",
            "polling",
            "idle",
            "train",
            "train"
        ]
    );
    assert_eq!(l.total, 6);
    assert_eq!(
        l.counts,
        BTreeMap::from([
            ("train".into(), 2),
            ("locos_only".into(), 1),
            ("polling".into(), 1),
            ("idle".into(), 1),
            ("dpu_only".into(), 1),
        ])
    );
    let a: Vec<i64> = l
        .trains
        .iter()
        .map(|r| r["anchor_ms"].as_i64().unwrap())
        .collect();
    assert!(a.windows(2).all(|w| w[0] >= w[1]), "{a:?}");
    // the class filter keeps the counts of every class
    let mut q = all();
    q.classes = vec!["train".into(), "idle".into()];
    let l = db().train_list(&q).unwrap();
    assert_eq!(l.total, 3);
    assert_eq!(l.counts["polling"], 1);
    assert!(l
        .trains
        .iter()
        .all(|r| r["class"] == "train" || r["class"] == "idle"));
}

#[test]
fn sort_by_anchor_or_end() {
    let d = db();
    // the northbound train: anchored at its head (T0), but its span ends with the EOT (T0+21 min)
    // and the locomotive visit; the southbound one is anchored 2 h later
    let mut q = all();
    q.classes = vec!["train".into()];
    let by_anchor = d.train_list(&q).unwrap();
    let heads: Vec<i64> = by_anchor
        .trains
        .iter()
        .map(|r| r["anchor_ms"].as_i64().unwrap())
        .collect();
    assert!(
        (heads[0] - (T0 + 2 * H)).abs() < 60_000,
        "{}",
        heads[0] - T0
    );
    assert!((heads[1] - T0).abs() < 60_000);
    q.sort = Sort::End;
    let by_end = d.train_list(&q).unwrap();
    let ends: Vec<i64> = by_end
        .trains
        .iter()
        .map(|r| r["span"]["end_ms"].as_i64().unwrap())
        .collect();
    assert!(ends.windows(2).all(|w| w[0] >= w[1]), "{ends:?}");
}

#[test]
fn since_until_is_span_overlap() {
    let d = db();
    // [T0+5h30, T0+8h]: the polling record (T0+5h40..6h20) and the visit (from T0+8h)
    let mut q = all();
    q.since = T0 + 5 * H + 30 * MIN;
    q.until = T0 + 8 * H;
    let l = d.train_list(&q).unwrap();
    let c: Vec<&str> = l
        .trains
        .iter()
        .map(|r| r["class"].as_str().unwrap())
        .collect();
    assert_eq!(c, ["locos_only", "polling"]);
    // a range inside one record's span still finds it
    q.since = T0 + 10 * H + 5 * MIN;
    q.until = T0 + 10 * H + 6 * MIN;
    let l = d.train_list(&q).unwrap();
    assert_eq!(l.total, 1);
    assert_eq!(l.trains[0]["class"], "dpu_only");
    // nothing before the day
    q.since = 0;
    q.until = T0 - 3 * H;
    assert_eq!(d.train_list(&q).unwrap().total, 0);
}

#[test]
fn search_and_direction() {
    let d = db();
    let find = |s: &str| {
        let mut q = all();
        q.q = Some(s.into());
        let l = d.train_list(&q).unwrap();
        l.trains
            .iter()
            .map(|r| r["class"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(find("100"), ["train"]);
    assert_eq!(find("XX 100"), ["train"]);
    assert_eq!(find("xx100"), ["train"]);
    assert_eq!(find("12345"), ["train"]);
    assert_eq!(find("49f001"), ["train"]);
    assert_eq!(find("49F002"), ["locos_only"]);
    assert_eq!(find("333"), ["polling"]);
    assert!(find("4242").is_empty());
    // partial road numbers: three digits or more
    assert_eq!(find("200"), ["locos_only"]);
    let mut q = all();
    q.dir = Some("South".into());
    let l = d.train_list(&q).unwrap();
    assert_eq!(l.total, 1);
    assert_eq!(l.trains[0]["direction"]["value"], "south");
    // counts follow the search, not the class filter
    q.dir = None;
    q.q = Some("12345".into());
    assert_eq!(d.train_list(&q).unwrap().counts["train"], 1);
}

#[test]
fn paging() {
    let d = db();
    let mut q = all();
    q.limit = 2;
    let p1 = d.train_list(&q).unwrap();
    q.offset = 2;
    let p2 = d.train_list(&q).unwrap();
    q.offset = 6;
    let p4 = d.train_list(&q).unwrap();
    assert_eq!(
        (p1.trains.len(), p2.trains.len(), p4.trains.len()),
        (2, 2, 0)
    );
    assert_eq!(p1.total, 6);
    assert_ne!(p1.trains[0]["id"], p2.trains[0]["id"]);
}

#[test]
fn reasons_for_missing_values() {
    let l = db().train_list(&all()).unwrap();
    let by = |c: &str| {
        l.trains
            .iter()
            .filter(|r| r["class"] == c)
            .collect::<Vec<_>>()
    };
    let trains = by("train");
    let south = trains
        .iter()
        .find(|r| r["direction"]["value"] == "south")
        .unwrap();
    assert_eq!(south["none"]["eot"], "no_eot_presence_fits");
    assert_eq!(south["none"]["locos"], "no_handover_near_head");
    assert_eq!(south["none"]["dpu"], "no_dpu");
    assert!(
        south["none"]["hot"].is_null(),
        "no EOT part: HOT is not asked for"
    );
    let north = trains
        .iter()
        .find(|r| r["direction"]["value"] == "north")
        .unwrap();
    assert_eq!(north["none"]["doppler"], "no_clear_pass");
    assert!(north["none"]["hot"].is_null());
    assert!(north["none"]["locos"].is_null());
    let idle = by("idle")[0];
    assert_eq!(idle["none"]["doppler"], "not_moving");
    let poll = by("polling")[0];
    assert_eq!(poll["none"]["brake_pipe"], "no_eot_frames");
    assert_eq!(poll["none"]["doppler"], "no_eot_frames");
}

#[test]
fn early_joined_eot_keeps_its_presence_times() {
    // northbound, head at the station at T0; EOT heard from T0-8 min, no closest approach yet
    let mut full = inputs(vec![]);
    run(&mut full, true, 34.0, T0, 150);
    let mut e = eot(5, T0 + 90_000);
    e.train.start_ms = T0 - 8 * MIN;
    full.eot.push(e);
    let recs = build(&full.until(T0 - 5 * MIN));
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.store_train_records(T0 - 24 * H, T0 + 24 * H, &recs)
        .unwrap();
    let l = d.train_list(&all()).unwrap();
    assert_eq!(l.total, 1);
    let r = &l.trains[0];
    assert_eq!(r["eot"]["join"], "presence_overlap");
    assert_eq!(r["eot"]["confidence"], "possible");
    assert_eq!(r["eot"]["start_ms"], T0 - 8 * MIN);
    assert_eq!(r["eot"]["end_ms"], T0 - 5 * MIN);
    // the legacy top-level pair is the EOT presence too
    assert_eq!(r["start_ms"], T0 - 8 * MIN);
    assert_eq!(r["end_ms"], T0 - 5 * MIN);
    assert_eq!(r["none"]["doppler"], "eot_joined_early");
    // anchored at the head's (extrapolated) time at the station, never at the EOT
    let want = r["at_station"]["head_ms"]
        .as_i64()
        .or(r["span"]["start_ms"].as_i64());
    assert_eq!(r["anchor_ms"].as_i64(), want);
    assert_eq!(r["class"], "train");
}

#[test]
fn csv_export() {
    let l = db().train_list(&all()).unwrap();
    let c = csv(&l.trains);
    let lines: Vec<&str> = c.lines().collect();
    assert_eq!(lines[0], CSV_HEADER);
    assert_eq!(lines.len(), 7);
    let n = CSV_HEADER.split(',').count();
    let north = lines.iter().find(|l| l.contains(",north,")).unwrap();
    assert!(north.contains(",XX 100,49f001,"), "{north}");
    assert!(
        north.contains(",12345,closest_approach,probable,"),
        "{north}"
    );
    assert!(north.contains(",80,90,"), "{north}");
    // the notes and sources fields need no quoting here; every line has every column
    for l in &lines[1..] {
        assert_eq!(l.split(',').count(), n, "{l}");
    }
    assert_eq!(csv_field("a,\"b\"".into()), "\"a,\"\"b\"\"\"");
}

/// The list on the replay database (private files, see `replay_train`): every record of the
/// 12-10 replay, also the long southbound wayside track that the Live page holds back
/// (`too_far`), sorted, filtered by class, time and search, and as CSV.
#[test]
fn replay_list() {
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
    let pk = crate::train_model::tests::replay_packets(&path);
    for p in &pk {
        let m = p.msg(0);
        d.insert_itc_packet_model(p.ts, p.ts, &m, true, 600_000, &mut Vec::new())
            .unwrap();
        if let Some(b) = crate::itc_packet_beacon(&m) {
            d.insert_itc_beacon(p.ts, &b).unwrap();
        }
    }
    let end = pk.last().unwrap().ts + 20 * MIN;
    let db = std::sync::Mutex::new(d);
    crate::train_model::update(
        &db,
        crate::train_model::Update::Full,
        end,
        900_000,
        &[720.0],
        station,
    )
    .unwrap();
    let d = db.lock().unwrap();
    let mut q = all();
    q.since = pk[0].ts - H;
    q.until = end;
    let l = d.train_list(&q).unwrap();
    eprintln!(
        "{} records, counts {:?}, ambiguous {}",
        l.total, l.counts, l.ambiguous
    );
    for r in &l.trains {
        eprintln!(
            "  {} {} waysides {} locos {} dir {} span {:.1} h",
            r["anchor_ms"],
            r["class"],
            r["waysides"].as_array().map_or(0, |w| w.len()),
            r["locos"].as_array().map_or(0, |w| w.len()),
            r["direction"]["value"],
            (r["span"]["end_ms"].as_i64().unwrap() - r["span"]["start_ms"].as_i64().unwrap())
                as f64
                / H as f64
        );
    }
    assert_eq!(l.total, l.trains.len());
    let a: Vec<i64> = l
        .trains
        .iter()
        .map(|r| r["anchor_ms"].as_i64().unwrap())
        .collect();
    assert!(a.windows(2).all(|w| w[0] >= w[1]));
    // the long southbound track: 38 waysides over about 1.7 h
    let long = l
        .trains
        .iter()
        .find(|r| {
            r["direction"]["value"] == "south"
                && r["waysides"].as_array().is_some_and(|w| w.len() >= 38)
        })
        .expect("the long southbound track is listed");
    let hours = (long["span"]["end_ms"].as_i64().unwrap()
        - long["span"]["start_ms"].as_i64().unwrap()) as f64
        / H as f64;
    assert!(hours > 1.5, "{hours} h");
    assert_eq!(long["class"], "train");
    // class and search
    let mut q2 = q.clone();
    q2.classes = vec!["train".into()];
    let tr = d.train_list(&q2).unwrap();
    assert_eq!(tr.total, l.counts["train"]);
    assert!(tr.trains.iter().all(|r| r["class"] == "train"));
    let mut q3 = q.clone();
    q3.q = Some(exp["loco"].as_str().unwrap().into());
    let hit = d.train_list(&q3).unwrap();
    assert!(hit.total >= 1, "search for the replay's locomotive");
    assert!(hit.trains.iter().all(|r| r["locos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["radio_id"] == exp["radio"])));
    // a range around the replay train's head only
    let head = chrono::DateTime::parse_from_rfc3339(exp["head_at_station"].as_str().unwrap())
        .unwrap()
        .timestamp_millis();
    let mut q4 = q.clone();
    (q4.since, q4.until) = (head - MIN, head + MIN);
    let around = d.train_list(&q4).unwrap();
    assert!(around.total >= 1 && around.total < l.total);
    // CSV: one line per record
    let c = csv(&l.trains);
    assert_eq!(c.lines().count(), l.total + 1);
}

fn shift(v: &mut Value, d: i64) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if (k == "ms" || k.ends_with("_ms"))
                    && x.as_i64().is_some_and(|t| t > 1_000_000_000_000)
                {
                    *x = json!(x.as_i64().unwrap() + d);
                } else {
                    shift(x, d);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| shift(x, d)),
        _ => {}
    }
}

/// A demo database for screenshots (made-up line and units): the fixture day three times,
/// ending 26, 50 and 74 hours before `FREDHUB_DEMO_NOW` (ms), so the hub's full update of the
/// last day leaves them alone. `FREDHUB_DEMO_DB=/src/target/demo.sqlite scripts/cargo.sh test
/// -p fredhub demo_db -- --ignored`.
#[test]
#[ignore]
fn demo_db() {
    let Ok(path) = std::env::var("FREDHUB_DEMO_DB") else {
        eprintln!("SKIP: FREDHUB_DEMO_DB not set");
        return;
    };
    let now: i64 = std::env::var("FREDHUB_DEMO_NOW").unwrap().parse().unwrap();
    let mut d = Db::open(&path, 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    let (inp, recs) = fixture();
    // the made-up line, for its direction names and milepost equations
    for l in &inp.lines {
        d.import_lines(
            &format!(
                "railroad\tline\trising\tfalling\tfirst_signal\n{}\t{}\t{}\t{}\tfalling\n",
                l.railroad, l.line, l.rising, l.falling
            ),
            1,
        )
        .unwrap();
    }
    for (c, back) in [26, 50, 74].into_iter().enumerate() {
        let delta = now - back * H - (T0 + 11 * H);
        let mut rs = recs.clone();
        for r in &mut rs {
            shift(r, delta);
            if let Some(p) = r["parts"].as_array_mut() {
                for k in p {
                    *k = json!(format!("{}#{c}", k.as_str().unwrap()));
                }
            }
        }
        let a = rs
            .iter()
            .filter_map(|r| r["anchor_ms"].as_i64())
            .min()
            .unwrap();
        let b = rs
            .iter()
            .filter_map(|r| r["anchor_ms"].as_i64())
            .max()
            .unwrap();
        d.store_train_records(a, b + 1, &rs).unwrap();
    }
    d.set_train_model_current(d.line_imports().unwrap())
        .unwrap();
}
