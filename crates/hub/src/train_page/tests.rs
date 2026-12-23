use super::*;
use crate::train_list::tests::fixture;
use crate::train_model::tests::T0;

const H: i64 = 3_600_000;

fn by_class(recs: &[Value], c: &str) -> Value {
    recs.iter()
        .map(|r| train_list::row(r.clone()))
        .find(|r| r["class"] == c)
        .unwrap_or_else(|| panic!("no {c} record"))
}

#[test]
fn every_value_has_a_value_or_a_reason() {
    let (inp, recs) = fixture();
    assert_eq!(recs.len(), 6);
    for r in &recs {
        let d = detail(r.clone(), &inp.lines, None);
        assert!(
            uncovered(&d).is_empty(),
            "{} record: no value and no reason for {:?}",
            d["class"],
            uncovered(&d)
        );
        assert!(d["join_notes"].is_array());
    }
}

#[test]
fn reasons_per_class() {
    let (inp, recs) = fixture();
    let d = |c: &str| detail(by_class(&recs, c), &inp.lines, None);
    // the northbound train with EOT, HOT and a locomotive (the first record of class train)
    let mut t = recs
        .iter()
        .find(|r| r["unit_addr"] == 12345)
        .unwrap()
        .clone();
    // a block clear not heard (the fixture clears every block)
    t["waysides"].as_array_mut().unwrap().last_mut().unwrap()["clear_ms"] = Value::Null;
    let t = detail(t, &inp.lines, None);
    assert_eq!(t["class"], "train");
    assert_eq!(t["line"]["rising"], "north");
    let ws = t["waysides"].as_array().unwrap();
    assert!(ws.len() >= 8);
    for (i, w) in ws.iter().enumerate() {
        assert_eq!(w["from_aspect"], "clear", "{w}");
        assert_eq!(w["to_aspect"], "stop", "{w}");
        assert!(w["mp_cont"].is_f64(), "{w}");
        if i == 0 {
            assert_eq!(w["none"]["leg"], "first_wayside");
        } else {
            assert!(
                w["leg"]["mph"]
                    .as_f64()
                    .is_some_and(|v| (v - 34.0).abs() < 1.0),
                "{w}"
            );
        }
    }
    let heads: Vec<i64> = ws.iter().map(|w| w["head_ms"].as_i64().unwrap()).collect();
    assert!(heads.windows(2).all(|x| x[0] <= x[1]), "time order");
    assert_eq!(ws.last().unwrap()["none"]["clear"], "no_block_clear_heard");
    assert!(t["at_station"]["station_mp_cont"].as_f64().is_some());

    // a wayside track alone: everything of the EOT says why
    let s = recs
        .iter()
        .map(|r| detail(r.clone(), &inp.lines, None))
        .find(|r| r["class"] == "train" && r["eot"].is_null())
        .unwrap();
    for k in [
        "eot",
        "rear",
        "length_eot",
        "doppler",
        "brake_pipe",
        "transmitters",
        "hot",
    ] {
        assert_eq!(s["none"][k], "no_eot_presence_fits", "{k}");
    }
    assert_eq!(s["none"]["dpu"], "no_dpu");
    assert_eq!(s["none"]["locos"], "no_handover_near_head");

    let idle = d("idle");
    assert_eq!(idle["none"]["rear"], "not_moving");
    assert_eq!(idle["none"]["doppler"], "not_moving");
    assert_eq!(idle["none"]["at_station"], "no_wayside_track");
    assert_eq!(idle["none"]["waysides"], "no_wayside_track");

    let poll = d("polling");
    assert_eq!(poll["none"]["rear"], "no_eot_frames");
    assert_eq!(poll["none"]["brake_pipe"], "no_eot_frames");
    assert_eq!(poll["none"]["transmitters"], "no_eot_frames");

    let locos = d("locos_only");
    assert_eq!(locos["none"]["eot"], "no_eot_presence_fits");
    assert_eq!(locos["none"]["speed_wayside"], "no_wayside_track");
    assert!(locos["none"]["locos"].is_null());

    let dpu = d("dpu_only");
    assert!(dpu["none"]["dpu"].is_null());
    assert_eq!(dpu["none"]["locos"], "not_heard");
    assert_eq!(dpu["none"]["direction"], "not_measured");
    let _ = H;
}

#[test]
fn eot_joined_early_says_so_everywhere() {
    let (inp, recs) = fixture();
    let mut r = recs
        .iter()
        .find(|r| r["unit_addr"] == 12345)
        .unwrap()
        .clone();
    r["eot"]["join"] = json!("presence_overlap");
    r["eot"]["confidence"] = json!("possible");
    r["eot"]["closest"] = Value::Null;
    r["speeds"]["doppler"] = Value::Null;
    r["length"]["eot"] = Value::Null;
    r["speed"] = json!({"none": "no_clear_pass"});
    let d = detail(r, &inp.lines, None);
    for k in ["doppler", "rear", "length_eot"] {
        assert_eq!(d["none"][k], "eot_joined_early", "{k}");
    }
    let n = d["join_notes"].as_array().unwrap();
    let p = n.iter().find(|x| x["kind"] == "eot_possible").unwrap();
    assert_eq!(
        (p["unit"].as_i64(), p["confidence"].as_str()),
        (Some(12345), Some("possible"))
    );
    assert!(uncovered(&d).is_empty());
}

#[test]
fn join_notes_are_parsed() {
    let r = json!({"notes": [
        "locomotive radio 49f0aa fits 2 trains: not joined",
        "EOT 12345 (closest 22:19:44Z) fits 3 trains: not joined",
        "EOT 777 also fits, less well: not joined",
        "EOT 888 heard while 2 trains approach: not joined",
        "direction: the sources disagree",
        "Doppler speed 61.0 mph disagrees with the wayside speed 47.0 ± 4.0 mph",
        "something new"
    ]});
    let n = join_notes(&r);
    assert_eq!(
        n[0],
        json!({"kind": "loco_ambiguous", "radio_id": "49f0aa", "fits": 2})
    );
    assert_eq!(
        n[1],
        json!({"kind": "eot_ambiguous", "unit": 12345, "fits": 3})
    );
    assert_eq!(n[2], json!({"kind": "eot_also_fits", "unit": 777}));
    assert_eq!(
        n[3],
        json!({"kind": "eot_approach_ambiguous", "unit": 888, "fits": 2})
    );
    assert_eq!(n[4]["kind"], "direction_disagree");
    assert_eq!(n[5]["kind"], "speed_disagree");
    assert_eq!(n[6], json!({"kind": "note", "text": "something new"}));
    // the list's ambiguous-locos reason agrees with the note
    assert!(n.len() == 7);
}

#[test]
fn active_train_carries_its_state() {
    let (inp, recs) = fixture();
    let mut r = recs
        .iter()
        .find(|r| r["unit_addr"] == 12345)
        .unwrap()
        .clone();
    r["waysides"].as_array_mut().unwrap().last_mut().unwrap()["clear_ms"] = Value::Null;
    let a = json!({"id": 1, "state": "passing", "position": {"mp_cont": 109.0, "error_mi": 0.3,
                   "method": "extrapolated", "ms": T0}, "rear_position": {"mp_cont": 107.6},
                   "hidden": null, "locos": []});
    let d = detail(r, &inp.lines, Some(&a));
    assert_eq!(d["active"]["state"], "passing");
    assert_eq!(d["active"]["position"]["method"], "extrapolated");
    assert!(d["active"].get("hidden").is_none());
    assert!(d["active"].get("locos").is_none());
    let last = d["waysides"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["none"]["clear"], "not_yet");
}

/// Records of a live hub (private): `/api/trains/{id}` replies of an older hub in
/// FREDHUB_PROD_RECORDS (`{id}.json`) and its line data in FREDHUB_LINES, run through
/// [`detail`] into FREDHUB_PROD_RECORDS_OUT for `scripts/ui-dev.sh HUB --records DIR`.
/// Prints one line per record and fails on a value with neither a value nor a reason.
#[test]
#[ignore]
fn prod_records_detail() {
    let (Ok(dir), Ok(lf), Ok(out)) = (
        std::env::var("FREDHUB_PROD_RECORDS"),
        std::env::var("FREDHUB_LINES"),
        std::env::var("FREDHUB_PROD_RECORDS_OUT"),
    ) else {
        panic!("set FREDHUB_PROD_RECORDS, FREDHUB_LINES and FREDHUB_PROD_RECORDS_OUT");
    };
    let lines: Vec<Line> = crate::train_model::parse_lines(&std::fs::read_to_string(lf).unwrap())
        .unwrap()
        .into_iter()
        .map(|x| x.0)
        .collect();
    std::fs::create_dir_all(&out).unwrap();
    let mut bad = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        // an empty file: the record went away between the list and the fetch
        let Ok(r) = serde_json::from_str::<Value>(&std::fs::read_to_string(&p).unwrap()) else {
            eprintln!("{}: not a record", p.display());
            continue;
        };
        let d = detail(r, &lines, None);
        let u = uncovered(&d);
        let named = d["waysides"].as_array().map_or(0, |w| {
            w.iter().filter(|w| w["to_aspect"].is_string()).count()
        });
        eprintln!(
            "{} {:<10} ws {:>3} (named {:>3}) none {} notes {}",
            d["id"],
            d["class"].as_str().unwrap_or(""),
            d["waysides"].as_array().map_or(0, |w| w.len()),
            named,
            d["none"],
            d["join_notes"]
        );
        if !u.is_empty() {
            bad.push((d["id"].clone(), u));
        }
        std::fs::write(
            std::path::Path::new(&out).join(p.file_name().unwrap()),
            d.to_string(),
        )
        .unwrap();
    }
    assert!(bad.is_empty(), "no value and no reason: {bad:?}");
}

/// A train's visit is found by its id, also when the radio had many visits after it.
#[test]
fn an_old_visit_is_found() {
    let d = Db::open(":memory:", 120_000).unwrap();
    d.conn.execute_batch("BEGIN").unwrap();
    for i in 1..=1_500i64 {
        for radio in ["49f001", "49f002"] {
            d.conn
                .execute(
                    "INSERT INTO itc_visits (radio_id, start_ms, end_ms, sightings) VALUES (?1, ?2, ?3, 5)",
                    rusqlite::params![radio, i * 10_000, i * 10_000 + 5_000],
                )
                .unwrap();
        }
    }
    d.conn.execute_batch("COMMIT").unwrap();
    let v = d.itc_visit("49f001", 1).unwrap().unwrap();
    assert_eq!(
        (v["id"].as_i64(), v["start_ms"].as_i64()),
        (Some(1), Some(10_000))
    );
    assert_eq!(v["radio_id"], "49f001");
    // the visit of another radio is not this train's
    assert!(d.itc_visit("49f002", 1).unwrap().is_none());
    assert!(d.itc_visit("49f001", 9_999).unwrap().is_none());
}
