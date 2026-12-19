use super::*;
use crate::train_model::tests::{eot, inputs, run, visit, T0};
use crate::train_model::{build, Visit};

const H: i64 = 3_600_000;

fn insert_visit(d: &Db, v: &Visit) {
    d.conn
        .execute(
            "INSERT INTO itc_visits (id, radio_id, start_ms, end_ms, sightings) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![v.id, v.radio_id, v.start_ms, v.end_ms, v.sightings],
        )
        .unwrap();
    for (k, b) in v.bases.iter().enumerate() {
        let end = v.bases.get(k + 1).map_or(v.end_ms, |n| n.start_ms - 1);
        d.conn
            .execute(
                "INSERT INTO itc_visit_bases (visit_id, seq, base_id, start_ms, end_ms, sightings, via)
                 VALUES (?1, ?2, ?3, ?4, ?5, 10, 3)",
                params![v.id, k as i64, b.base_id, b.start_ms, end],
            )
            .unwrap();
    }
    d.conn
        .execute(
            "INSERT INTO itc_sightings (radio_id, base_id, channel_hz, link_type, first_ms, last_ms, n, packet_id)
             VALUES (?1, ?2, 220000000, 3, ?3, ?4, ?5, 1)",
            params![v.radio_id, v.bases[0].base_id, v.start_ms, v.end_ms, v.sightings],
        )
        .unwrap();
}

fn binding(d: &Db, radio: &str, number: &str, first: i64, last: i64, source: &str) {
    d.conn
        .execute(
            "INSERT INTO itc_locos (radio_id, railroad, number, address, first_ms, last_ms, packets, source)
             VALUES (?1, 'xx', ?2, 'l.xx.xx+' || ?2, ?3, ?4, 7, ?5)",
            params![radio, number, first, last, source],
        )
        .unwrap();
}

fn eot_msg(unit: i64, p: i64) -> Value {
    json!({"schema": 1, "type": "eot", "station": "test",
           "eot": {"unit_addr": unit, "pressure_psig": p, "motion": true}})
}

fn hot_msg(unit: i64) -> Value {
    json!({"schema": 1, "type": "hot", "station": "test", "hot": {"unit_addr": unit}})
}

/// A made-up day around T0:
/// - train A northbound (head at T0) with EOT 12345 and locomotive 49f001 (visit 1, handover);
///   49f001 also has a visit before the train (2), one after it (3), both within the fragment
///   gap, and one 5 h later on no train (4);
/// - train B southbound at T0+2 h (a track alone);
/// - radio 49f0aa near all day (visit 5, one base): both records note it "fits 2 trains";
/// - radio 49f00b heard with no road number (visit 6);
/// - road number 100 was on radio 49f0cc before 49f001 (a reused number).
struct Fx {
    d: Db,
    a: i64,
    b: i64,
    span_a: (i64, i64),
}

fn fixture() -> Fx {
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
    // the span of train A without the fragments, to place them
    let first = build(&inp);
    let a0 = first
        .iter()
        .find(|r| r["parts"].to_string().contains("eot:12345"))
        .unwrap();
    let (s, e) = (
        a0["span"]["start_ms"].as_i64().unwrap(),
        a0["span"]["end_ms"].as_i64().unwrap(),
    );
    let one = |id, radio: &str, number: &str, at: i64, len: i64| {
        let mut v = visit(id, radio, number, &[("48f003", at)]);
        v.end_ms = at + len;
        v
    };
    inp.visits
        .push(one(2, "49f001", "100", s - 50 * MIN, 20 * MIN)); // ends 30 min before
    inp.visits
        .push(one(3, "49f001", "100", e + 45 * MIN, 10 * MIN)); // starts 45 min after
    inp.visits
        .push(one(4, "49f001", "100", e + 5 * H, 15 * MIN)); // far away
    inp.visits.push(one(5, "49f0aa", "300", T0 - H, 4 * H)); // near all day
    let mut nb = one(6, "49f00b", "", T0 + 6 * H, 10 * MIN);
    nb.loco = None;
    inp.visits.push(nb);
    let mut recs = build(&inp);
    for r in &mut recs {
        if r["parts"].to_string().contains("track:") {
            r["notes"]
                .as_array_mut()
                .unwrap()
                .push(json!("locomotive radio 49f0aa fits 2 trains: not joined"));
        }
    }
    let mut d = Db::open(":memory:", 120_000).unwrap();
    d.store_train_records(T0 - 24 * H, T0 + 24 * H, &recs)
        .unwrap();
    for v in &inp.visits {
        insert_visit(&d, v);
    }
    binding(
        &d,
        "49f0cc",
        "100",
        T0 - 30 * 24 * H,
        T0 - 20 * 24 * H,
        "import",
    );
    binding(&d, "49f001", "100", T0 - 10 * 24 * H, T0 + 6 * H, "live");
    binding(&d, "49f0aa", "300", T0 - 2 * H, T0 + 3 * H, "live");
    for k in 0..4 {
        d.insert(T0 - 5 * MIN + k * MIN, eot_msg(12345, 88 - k))
            .unwrap();
    }
    d.insert(T0 + 30_000, hot_msg(12345)).unwrap();
    d.insert(T0 + 6 * H, hot_msg(333)).unwrap();
    d.insert(T0 + 6 * H + 60_000, hot_msg(333)).unwrap();
    let stored = d.train_list(&crate::train_list::Query {
        since: 0,
        until: i64::MAX,
        limit: 1000,
        ..Default::default()
    });
    let rows = stored.unwrap().trains;
    let id_of = |pat: &str| {
        rows.iter()
            .find(|r| r["parts"].to_string().contains(pat) && r["class"] == "train")
            .map(|r| r["id"].as_i64().unwrap())
            .unwrap()
    };
    let a = id_of("eot:12345");
    let b = rows
        .iter()
        .find(|r| r["class"] == "train" && r["id"].as_i64() != Some(a))
        .map(|r| r["id"].as_i64().unwrap())
        .unwrap();
    Fx {
        d,
        a,
        b,
        span_a: (s, e),
    }
}

fn visit_of(v: &Value, id: i64) -> &Value {
    v["visits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id)
        .unwrap()
}

#[test]
fn fits_note_parses() {
    assert_eq!(
        fits_note("locomotive radio 49f0aa fits 11 trains: not joined"),
        Some(("49f0aa", 11))
    );
    assert_eq!(
        fits_note("EOT 12 (closest 3) fits 2 trains: not joined"),
        None
    );
    assert_eq!(fits_note("locomotive radio x fits many trains"), None);
}

#[test]
fn link_by_radio_and_time() {
    // pure rule: joined beats fragment; the nearest joined train within the gap; else fits
    let tr = |id, s, e| TrainRef {
        id,
        anchor_ms: s,
        start_ms: s,
        end_ms: e,
        direction: None,
        class: "train",
    };
    let mut l = Links {
        trains: vec![tr(1, 0, H), tr(2, 4 * H, 5 * H), tr(3, 10 * H, 11 * H)],
        ..Default::default()
    };
    l.joined.insert("r".into(), vec![(0, 10), (1, 20)]);
    l.fits.insert("r".into(), vec![(2, 4)]);
    assert_eq!(link_visit(&l, "r", 10, 0, 100), Link::Joined(0));
    assert_eq!(
        link_visit(&l, "r", 11, H + 59 * MIN, H + 70 * MIN),
        Link::Fragment {
            train: 0,
            gap_ms: 59 * MIN
        }
    );
    // between two joined trains: the nearer one
    assert_eq!(
        link_visit(&l, "r", 12, 3 * H + 30 * MIN, 3 * H + 35 * MIN),
        Link::Fragment {
            train: 1,
            gap_ms: 25 * MIN
        }
    );
    assert_eq!(link_visit(&l, "r", 13, 7 * H, 8 * H), Link::None);
    assert_eq!(
        link_visit(&l, "r", 14, 10 * H, 10 * H + 5),
        Link::Fits {
            n: 4,
            records: vec![2]
        }
    );
    // another radio's trains are not this radio's
    assert_eq!(link_visit(&l, "q", 11, 0, 100), Link::None);
}

#[test]
fn loco_detail_links_fragments_and_fits() {
    let f = fixture();
    let v =
        f.d.equipment_loco("49f001", 200, T0, 10 * MIN)
            .unwrap()
            .unwrap();
    assert_eq!(visit_of(&v, 1)["link"], "joined");
    assert_eq!(visit_of(&v, 1)["train"]["id"], f.a);
    for id in [2, 3] {
        let x = visit_of(&v, id);
        assert_eq!(x["link"], "fragment", "visit {id}: {x}");
        assert_eq!(x["train"]["id"], f.a);
        assert!(x["gap_s"].as_i64().unwrap() <= 3600);
        // the fragment is still its own locos_only record: the page groups, the model is unchanged
        assert!(x["record_id"].is_i64(), "visit {id} has its record");
    }
    assert_eq!(visit_of(&v, 4)["link"], Value::Null);
    assert!(visit_of(&v, 4)["record_id"].is_i64());
    // one train, not one per visit: the joined visit and the two fragments
    let t = v["trains"].as_array().unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0]["id"], f.a);
    assert_eq!(t[0]["visits_joined"], json!([1]));
    let mut fr: Vec<i64> = t[0]["fragments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_i64().unwrap())
        .collect();
    fr.sort();
    assert_eq!(fr, vec![2, 3]);
    assert_eq!(t[0]["direction"], "north");
    assert!(t[0]["anchor_ms"].is_i64());
    let span = &t[0]["span"];
    assert_eq!(
        (
            span["start_ms"].as_i64().unwrap(),
            span["end_ms"].as_i64().unwrap()
        ),
        f.span_a
    );
    // binding history: the number was on another radio before
    assert_eq!(v["bindings"].as_array().unwrap().len(), 1);
    assert_eq!(v["number_history"][0]["radio_id"], "49f0cc");
    assert_eq!(v["fits"], Value::Null);

    // the radio near all day: fits 2 trains, shown once, no trains
    let w =
        f.d.equipment_loco("49f0aa", 200, T0, 10 * MIN)
            .unwrap()
            .unwrap();
    let x = visit_of(&w, 5);
    assert_eq!(x["link"], "fits");
    assert_eq!(x["fits"]["n"], 2);
    let ids: Vec<i64> = x["fits"]["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&f.a) && ids.contains(&f.b));
    assert_eq!(w["trains"], json!([]));
    assert_eq!(w["fits"], json!({"n": 2, "records": 2}));
}

#[test]
fn loco_list_now_serving_base_trains() {
    let f = fixture();
    // at T0 + 1 min: visit 1 (T0-40 min .. T0+13 min) is open, on train A, served by its first base
    let v = f.d.equipment_locos(T0 + MIN, 10 * MIN).unwrap();
    let row = |v: &Value, r: &str| {
        v["locos"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["radio_id"] == r)
            .unwrap()
            .clone()
    };
    let l = row(&v, "49f001");
    assert_eq!(l["now"]["visit_id"], 1);
    assert_eq!(l["now"]["train"]["id"], f.a);
    assert_eq!(l["serving_base"]["base_id"], "48f001");
    assert_eq!(l["trains"], 1);
    assert_eq!(l["visits"], 4);
    let aa = row(&v, "49f0aa");
    assert_eq!(aa["trains"], 0);
    assert_eq!(aa["fits_notes"], 2);
    assert_eq!(aa["now"]["visit_id"], 5);
    assert!(aa["now"].get("train").is_none());
    // the old binding of number 100 is listed too (one row per binding, as before)
    assert_eq!(row(&v, "49f0cc")["trains"], 0);
    // a fragment visit open: "now" names train A
    let e = f.span_a.1;
    let v = f.d.equipment_locos(e + 50 * MIN, 10 * MIN).unwrap();
    let l = row(&v, "49f001");
    assert_eq!(l["now"]["visit_id"], 3);
    assert_eq!(l["now"]["train"]["id"], f.a);
    // the far visit, 5 h after the train: on no train; later still: not open, last base kept
    let l = row(
        &f.d.equipment_locos(e + 5 * H + 5 * MIN, 10 * MIN).unwrap(),
        "49f001",
    );
    assert_eq!(l["now"]["visit_id"], 4);
    assert!(l["now"].get("train").is_none());
    let l = row(&f.d.equipment_locos(e + 9 * H, 10 * MIN).unwrap(), "49f001");
    assert_eq!(l["now"], Value::Null);
    assert_eq!(l["serving_base"]["base_id"], "48f003");
    assert_eq!(l["serving_base"]["visit_id"], 4);
    // radios without a number
    let wn = v["without_number"].as_array().unwrap();
    assert_eq!(wn.len(), 1);
    assert_eq!(wn[0]["radio_id"], "49f00b");
    assert_eq!(wn[0]["number"], Value::Null);
    assert_eq!(wn[0]["visits"], 1);
}

#[test]
fn units_trains_and_polling() {
    let f = fixture();
    let u = f.d.equipment_units(100).unwrap();
    let row = |a: i64| u.iter().find(|x| x["unit_addr"] == a).unwrap();
    let x = row(12345);
    assert_eq!(x["trains"], 1);
    assert_eq!(x["last_train"]["id"], f.a);
    assert_eq!(x["last_polling_ms"], T0 + 30_000);
    assert_eq!(x["hot_frames"], 1);
    assert_eq!(x["min_pressure"], 85);
    assert_eq!(x["max_pressure"], 88);
    // polled by HOT, never heard: no trains, the polling time
    let p = row(333);
    assert_eq!(p["trains"], 0);
    assert_eq!(p["last_polling_ms"], T0 + 6 * H + 60_000);
    assert_eq!(p["min_pressure"], Value::Null);
    // the unit's records, and the eot: key matched exactly (12345, not 1234 or 123456)
    let r = f.d.unit_records(12345).unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0]["id"], f.a);
    assert!(f.d.unit_records(1234).unwrap().is_empty());
    assert_eq!(f.d.unit_polling(12345).unwrap(), (Some(T0 + 30_000), 1));
}

/// A9 and A10 on the 12-10 replay: the replay's radio is joined to its train, the train and the
/// EOT unit (frames made from the train file's EOT presence) point at the same record, and
/// every visit link follows the rule.
#[test]
fn replay_equipment() {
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
    }
    let unit = exp["eot"]["unit_addr"].as_i64().unwrap();
    let (es, ee) = (ms(&exp["eot"]["start"]), ms(&exp["eot"]["end"]));
    let mut t = es;
    while t <= ee {
        d.insert(t, eot_msg(unit, 90)).unwrap();
        t += 60_000;
    }
    d.insert(es + 30_000, hot_msg(unit)).unwrap();
    let end = pk.last().unwrap().ts + 20 * MIN;
    let db = std::sync::Mutex::new(d);
    crate::train_model::update(
        &db,
        crate::train_model::Update::Full,
        end,
        900_000,
        Some(720.0),
        station,
    )
    .unwrap();
    let d = db.into_inner().unwrap();
    let radio = exp["radio"].as_str().unwrap().to_ascii_lowercase();
    let v = d
        .equipment_loco(&radio, 1000, end, 600_000)
        .unwrap()
        .unwrap();
    let trains = v["trains"].as_array().unwrap();
    eprintln!(
        "replay radio: {} visits, {} trains, fits {}",
        v["visits"].as_array().unwrap().len(),
        trains.len(),
        v["fits"]
    );
    let head = ms(&exp["head_at_station"]);
    let tr = trains
        .iter()
        .find(|t| (t["anchor_ms"].as_i64().unwrap() - head).abs() < 5 * MIN)
        .expect("the replay train is among the radio's trains");
    assert_eq!(
        tr["direction"].as_str().unwrap().to_ascii_lowercase(),
        exp["direction"].as_str().unwrap().to_ascii_lowercase()
    );
    assert!(!tr["visits_joined"].as_array().unwrap().is_empty());
    let links = d.loco_links(Some(&radio)).unwrap();
    for x in v["visits"].as_array().unwrap() {
        let l = link_visit(
            &links,
            &radio,
            x["id"].as_i64().unwrap(),
            x["start_ms"].as_i64().unwrap(),
            x["end_ms"].as_i64().unwrap(),
        );
        assert_eq!(x["link"], l.json(&links)["link"]);
        if x["link"] == "fragment" {
            assert!(x["gap_s"].as_i64().unwrap() * 1000 <= FRAGMENT_GAP_MS);
        }
    }
    let list = d.equipment_locos(end, 600_000).unwrap();
    let row = list["locos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["radio_id"] == radio.as_str())
        .expect("the replay radio is listed");
    assert!(row["trains"].as_i64().unwrap() >= 1);
    assert!(row["serving_base"]["base_id"].is_string());
    // A10: the EOT unit is listed with its train and polling
    let units = d.equipment_units(100).unwrap();
    let u = units
        .iter()
        .find(|x| x["unit_addr"] == unit)
        .expect("the replay EOT unit is listed");
    assert_eq!(u["last_polling_ms"], es + 30_000);
    assert!(u["records"].as_i64().unwrap() >= 1);
    let recs = d.unit_records(unit).unwrap();
    eprintln!(
        "replay EOT unit: {} records, {} trains",
        u["records"], u["trains"]
    );
    // the locomotive and the EOT unit name the same train record
    assert!(recs.iter().any(|r| r["id"] == tr["id"]));
}

/// Prod-copy check (ignored): load what `/api/itc/locos`, `/api/itc/visits`, `/api/trains`,
/// `/api/units`, `/api/units/{addr}` and `/api/passes/{id}` of a running hub returned (one JSON
/// file, FREDHUB_PROD_EQUIP; the keys are listed in the code below), run the A9/A10 code on it and
/// write its answers to FREDHUB_PROD_EQUIP_OUT as API paths (`itc/locos.json`,
/// `itc/locos/{radio}.json`, `units.json`, `units/{addr}.json`) for `scripts/ui-dev.sh --api`.
/// Record ids stay the hub's, so the Train page links work through the proxy. Prints the busiest
/// radios and the time of each call.
#[test]
#[ignore]
fn prod_equipment() {
    let (Ok(inp), Ok(out)) = (
        std::env::var("FREDHUB_PROD_EQUIP"),
        std::env::var("FREDHUB_PROD_EQUIP_OUT"),
    ) else {
        panic!("set FREDHUB_PROD_EQUIP and FREDHUB_PROD_EQUIP_OUT");
    };
    let p: Value = serde_json::from_str(&std::fs::read_to_string(inp).unwrap()).unwrap();
    let now = p["now_ms"].as_i64().unwrap();
    let d = Db::open(":memory:", 120_000).unwrap();
    let c = &d.conn;
    for b in p["locos"]["locos"].as_array().unwrap() {
        c.execute(
            "INSERT INTO itc_locos (id, radio_id, railroad, number, address, first_ms, last_ms, packets, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![b["id"].as_i64(), b["radio_id"].as_str(), b["railroad"].as_str(), b["number"].as_str(),
                    b["address"].as_str(), b["first_ms"].as_i64(), b["last_ms"].as_i64(), b["packets"].as_i64(),
                    b["source"].as_str()],
        )
        .unwrap();
    }
    for v in p["visits"].as_array().unwrap() {
        c.execute(
            "INSERT INTO itc_visits (id, radio_id, start_ms, end_ms, sightings) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![v["id"].as_i64(), v["radio_id"].as_str(), v["start_ms"].as_i64(), v["end_ms"].as_i64(),
                    v["sightings"].as_i64()],
        )
        .unwrap();
        for (k, b) in v["bases"].as_array().unwrap().iter().enumerate() {
            c.execute(
                "INSERT INTO itc_visit_bases (visit_id, seq, base_id, start_ms, end_ms, sightings, via)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
                params![v["id"].as_i64(), k as i64, b["base_id"].as_str(), b["start_ms"].as_i64(),
                        b["end_ms"].as_i64(), b["sightings"].as_i64()],
            )
            .unwrap();
        }
        c.execute(
            "INSERT INTO itc_sightings (radio_id, base_id, channel_hz, link_type, first_ms, last_ms, n, packet_id)
             VALUES (?1, NULL, 0, 0, ?2, ?3, ?4, 0)",
            params![v["radio_id"].as_str(), v["start_ms"].as_i64(), v["end_ms"].as_i64(), v["sightings"].as_i64()],
        )
        .unwrap();
    }
    for r in p["trains"].as_array().unwrap() {
        let keys = r["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        c.execute(
            "INSERT INTO train_records (id, anchor_ms, start_ms, end_ms, keys, record) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![r["id"].as_i64(), r["anchor_ms"].as_i64(), r["span"]["start_ms"].as_i64(),
                    r["span"]["end_ms"].as_i64(), keys, r.to_string()],
        )
        .unwrap();
    }
    for (_, ps) in p["passes"].as_object().unwrap() {
        for x in ps.as_array().unwrap() {
            c.execute(
                "INSERT INTO passes (id, unit_addr, station, start_ms, end_ms, frames, min_pressure, max_pressure,
                                     last_pressure, moving_frames, hot_frames, clean_frames)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![x["id"].as_i64(), x["unit_addr"].as_i64(), x["station"].as_str(), x["start_ms"].as_i64(),
                        x["end_ms"].as_i64(), x["frames"].as_i64(), x["min_pressure"].as_i64(),
                        x["max_pressure"].as_i64(), x["last_pressure"].as_i64(), x["moving_frames"].as_i64(),
                        x["hot_frames"].as_i64(), x["clean_frames"].as_i64()],
            )
            .unwrap();
        }
    }
    for f in p["hot_frames"].as_array().unwrap() {
        c.execute(
            "INSERT INTO frames (id, ts_ms, unit_addr, pass_id, msg, kind) VALUES (?1, ?2, ?3, ?4, ?5, 'hot')",
            params![f["id"].as_i64(), f["ts_ms"].as_i64(), f["unit_addr"].as_i64(), f["pass_id"].as_i64(),
                    f["msg"].to_string()],
        )
        .unwrap();
    }
    let dir = std::path::Path::new(&out);
    std::fs::create_dir_all(dir.join("itc/locos")).unwrap();
    std::fs::create_dir_all(dir.join("units")).unwrap();
    let w = |p: &str, v: &Value| std::fs::write(dir.join(p), v.to_string()).unwrap();
    let gap = 10 * MIN;
    let t = std::time::Instant::now();
    let list = d.equipment_locos(now, gap).unwrap();
    eprintln!("equipment_locos: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    w("itc/locos.json", &list);
    let mut radios: Vec<String> = list["locos"]
        .as_array()
        .unwrap()
        .iter()
        .chain(list["without_number"].as_array().unwrap())
        .map(|x| x["radio_id"].as_str().unwrap().to_owned())
        .collect();
    radios.sort();
    radios.dedup();
    let mut slow = 0.0f64;
    let mut stats = Vec::new();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for r in &radios {
        let t = std::time::Instant::now();
        let v = d.equipment_loco(r, 1000, now, gap).unwrap().unwrap();
        slow = slow.max(t.elapsed().as_secs_f64() * 1e3);
        let vs = v["visits"].as_array().unwrap();
        let mut k: BTreeMap<String, usize> = BTreeMap::new();
        for x in vs {
            let key = x["link"].as_str().unwrap_or("none").to_owned();
            *k.entry(key.clone()).or_default() += 1;
            if x["record_id"].is_i64() {
                *kinds
                    .entry(format!("locos_only record: {key}"))
                    .or_default() += 1;
            }
        }
        stats.push((
            vs.len(),
            r.clone(),
            v["trains"].as_array().unwrap().len(),
            v["fits"].clone(),
            k,
            v["bindings"].as_array().unwrap().len(),
        ));
        w(&format!("itc/locos/{r}.json"), &v);
    }
    eprintln!(
        "equipment_loco: {} radios, slowest {slow:.1} ms",
        radios.len()
    );
    eprintln!("locos_only records by link: {kinds:?}");
    stats.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (n, r, tr, fits, k, nb) in stats.iter().take(8) {
        eprintln!(
            "busy radio {r}: {n} visits, {tr} trains, fits {fits}, bindings {nb}, links {k:?}"
        );
    }
    let t = std::time::Instant::now();
    let units = d.equipment_units(1000).unwrap();
    eprintln!(
        "equipment_units: {} units, {:.1} ms",
        units.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
    w("units.json", &Value::Array(units.clone()));
    let polled = units
        .iter()
        .filter(|u| u["last_polling_ms"].is_i64())
        .count();
    let with_trains = units
        .iter()
        .filter(|u| u["trains"].as_i64() > Some(0))
        .count();
    eprintln!("units polled (last polled pass fetched): {polled}, with trains: {with_trains}");
    for u in &units {
        let a = u["unit_addr"].as_i64().unwrap();
        let (poll, hot) = d.unit_polling(a).unwrap();
        let passes = &p["passes"][a.to_string()];
        w(
            &format!("units/{a}.json"),
            &json!({"unit_addr": a, "passes": passes,
            "trains": d.unit_records(a).unwrap(), "last_polling_ms": poll, "hot_frames": hot}),
        );
    }
}
