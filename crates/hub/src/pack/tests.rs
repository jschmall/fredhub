use super::*;
use crate::itc::tests::db;

/// A made-up line: railroad 802 has a code table, line 998 does not exist here.
fn pack() -> Value {
    let v = |value: Value, c: &str| json!({"value": value, "confidence": c, "source": "s1"});
    json!({
        "format": 1, "kind": "line", "revision": 3, "license": "ODbL-1.0",
        "attribution": ["© OpenStreetMap contributors"],
        "railroad": 802, "line": 998, "name": "Example Subdivision",
        "area": [40.0, -100.5, 40.4, -100.0],
        "sources": {"s1": "made up"},
        "rising": v(json!("north"), "confirmed"),
        "falling": v(json!("south"), "confirmed"),
        "first_signal": v(json!("falling"), "inferred"),
        "equations": v(json!([{"back": 120.5, "ahead": 118.25}]), "inferred"),
        "sites": [
            {"wiu": "780299801003", "name": v(json!("CP Example"), "confirmed"), "milepost": v(json!(100.2), "inferred"),
             "position": {"value": [40.1, -100.2], "confidence": "inferred", "source": "s1", "error_m": 60},
             "layout": v(json!({"switches": 1, "signals": 3}), "confirmed"),
             "signal_directions": v(json!([{"n": 2, "facing": "falling"}]), "inferred")},
            {"wiu": "780299801203", "milepost": v(json!(102), "confirmed"), "name": v(json!("Guess"), "unknown")}
        ]
    })
}

fn install(d: &mut Db, p: &Value) -> Result<Value> {
    d.import_pack(&p.to_string(), 5_000, false)
}

fn site(d: &Db, wiu: &str) -> Value {
    d.itc_wayside(wiu, None, 10).unwrap().unwrap()
}

/// All rows of all tables that a pack must not change.
fn local(d: &Db) -> String {
    let mut out = String::new();
    for t in ["itc_waysides", "itc_lines"] {
        let mut st = d
            .conn
            .prepare(&format!("SELECT * FROM {t} ORDER BY 1, 2"))
            .unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for i in 0..n {
                out += &format!("{:?}|", r.get::<_, rusqlite::types::Value>(i).unwrap());
            }
            out += "\n";
        }
    }
    out
}

fn rebuilds(d: &Db) -> i64 {
    d.conn
        .query_row(
            "SELECT COALESCE(MAX(value), 0) FROM train_model WHERE key = 'line_imports'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn a_pack_fills_what_is_not_there() {
    let mut d = db();
    let v = install(&mut d, &pack()).unwrap();
    assert_eq!(v["sites"], 2);
    assert_eq!((&v["values"], &v["not_used"]), (&json!(10), &json!(1)));
    assert_eq!(v["replaces"], Value::Null);
    assert_eq!(v["differences"], json!([]));

    let w = site(&d, "780299801003");
    assert_eq!(w["name"], "CP Example");
    assert_eq!(w["subdivision"], "Example Subdivision");
    assert_eq!(
        (&w["milepost"], &w["milepost_c"]),
        (&json!(100.2), &json!("inferred"))
    );
    assert_eq!(
        (&w["lat"], &w["position_source"], &w["position_error_m"]),
        (&json!(40.1), &json!("made up"), &json!(60.0))
    );
    assert_eq!(
        w["layout_override"],
        json!({"switches": 1, "signals": 3, "c": "confirmed"})
    );
    assert_eq!(
        w["from_pack"],
        json!({"name": "confirmed", "milepost": "inferred", "position": "inferred", "layout": "confirmed",
            "subdivision": "inferred"})
    );
    assert_eq!((&w["group"], &w["ss"]), (&json!(10), &json!(3)));
    // a value that the pack calls unknown is not used
    let w = site(&d, "780299801203");
    assert_eq!(w["name"], Value::Null);
    assert_eq!(w["milepost_c"], "confirmed");

    let l = &d.itc_lines().unwrap()[0];
    assert_eq!((l.railroad, l.line, l.rising.as_str()), (802, 998, "north"));
    assert!(!l.first_signal_rising);
    assert_eq!(l.equations, vec![(120.5, 118.25)]);
    // the weakest of the three
    assert_eq!(l.status, "inferred");
    let l = &d.wayside_lines(None).unwrap()[0];
    assert_eq!(l["label"], "Example Subdivision");
    assert_eq!(
        (&l["line_data"], &l["line_pack"]),
        (&json!(true), &json!(true))
    );
    let h = d
        .wayside_history(Some("802:998"), None, None, 0, 10, false)
        .unwrap();
    assert_eq!(h.unwrap().waysides.len(), 2);
    assert_eq!(d.model_waysides().unwrap()[0].switches, Some(1));
    // the hub's own tables have nothing of it, and an export neither
    assert_eq!(local(&d), "");
    assert_eq!(d.export_waysides(802, 998).unwrap(), None);
    assert_eq!(d.export_line(802, 998, true).unwrap(), None);
    // no learning for a line that has a pack
    assert!(d.learned_routes(10).unwrap().is_empty());
    assert_eq!(rebuilds(&d), 1);
}

#[test]
fn local_values_win_one_by_one_and_stay() {
    let mut d = db();
    d.import_waysides(
        "wiu\tname\tmilepost\tlat\tlon\tswitches\tsignals\n\
         780299801003\tMine\t\t40.3\t-100.3\t0\t2\n\
         780299801203\t\t~101.5\t\t\t\t\n",
        1_000,
    )
    .unwrap();
    d.import_lines(
        "railroad\tline\trising\tfalling\tfirst_signal\n802\t998\teast\twest\tfalling\n",
        1_000,
    )
    .unwrap();
    let before = local(&d);
    let v = install(&mut d, &pack()).unwrap();
    assert_eq!(local(&d), before);

    let w = site(&d, "780299801003");
    assert_eq!(w["name"], "Mine");
    assert_eq!(w["milepost"], 100.2);
    // a position is used whole: not the error of the pack with the local place
    assert_eq!(
        (&w["lat"], &w["position_error_m"], &w["position_source"]),
        (&json!(40.3), &Value::Null, &Value::Null)
    );
    assert_eq!(w["layout_override"]["signals"], 2);
    assert_eq!(
        w["from_pack"],
        json!({"milepost": "inferred", "subdivision": "inferred"})
    );
    let w2 = site(&d, "780299801203");
    assert_eq!(
        (&w2["milepost"], &w2["milepost_c"]),
        (&json!(101.5), &json!("inferred"))
    );
    assert_eq!(d.itc_lines().unwrap().len(), 1);
    assert_eq!(d.itc_lines().unwrap()[0].rising, "east");
    assert_eq!(d.wayside_lines(None).unwrap()[0]["line_pack"], false);

    let diff: Vec<String> = v["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            format!(
                "{} {} {}/{}",
                x["wiu"].as_str().unwrap_or("-"),
                x["value"].as_str().unwrap(),
                x["local"],
                x["pack"]
            )
        })
        .collect();
    assert_eq!(
        diff,
        [
            "780299801003 name \"Mine\"/\"CP Example\"",
            "780299801003 position [40.3,-100.3]/[40.1,-100.2]",
            "780299801003 layout \"0,2\"/\"1,3\"",
            "780299801203 milepost 101.5/102.0",
            "- rising \"east\"/\"north\"",
            "- falling \"west\"/\"south\"",
            "- equations \"\"/\"120.5=118.25\"",
        ]
    );
    // deleting the local value gives the one of the pack
    d.import_waysides("wiu\tname\n780299801003\t\n", 2_000)
        .unwrap();
    assert_eq!(site(&d, "780299801003")["name"], "CP Example");
}

#[test]
fn removing_a_pack_leaves_the_hub_as_it_was() {
    let mut d = db();
    d.import_waysides("wiu\tname\n780299801203\tMine\n", 1_000)
        .unwrap();
    let all = |d: &Db| {
        (
            local(d),
            format!("{:?}", d.itc_waysides().unwrap()),
            format!("{:?}", d.itc_lines().unwrap()),
        )
    };
    let before = all(&d);
    install(&mut d, &pack()).unwrap();
    assert_ne!(all(&d).1, before.1);
    assert!(d.remove_pack(802, 997).unwrap().is_none());
    let v = d.remove_pack(802, 998).unwrap().unwrap();
    // directions, equations, milepost 2x, name, position, its error, layout
    assert_eq!(v["changes"], json!({"new": 0, "changed": 0, "removed": 8}));
    assert_eq!(all(&d), before);
    assert!(d.packs().unwrap().is_empty());
    assert_eq!(rebuilds(&d), 2);
}

#[test]
fn a_new_revision_replaces_the_old_one() {
    let mut d = db();
    install(&mut d, &pack()).unwrap();
    // the same file again changes no value, so the trains stay
    let v = install(&mut d, &pack()).unwrap();
    assert_eq!(v["changes"], json!({"new": 0, "changed": 0, "removed": 0}));
    assert_eq!(rebuilds(&d), 1);

    let mut p = pack();
    p["revision"] = json!(4);
    p["sites"][0]["milepost"]["value"] = json!(100.4);
    p["sites"].as_array_mut().unwrap().pop();
    p["sites"].as_array_mut().unwrap().push(
        json!({"wiu": "780299801403", "milepost": {"value": 104, "confidence": "inferred", "source": "s1"}}),
    );
    // a check tells the same and changes nothing
    let c = d.import_pack(&p.to_string(), 6_000, true).unwrap();
    assert_eq!(c["installed"], false);
    assert_eq!(c["replaces"], 3);
    assert_eq!(d.packs().unwrap()[0]["revision"], 3);
    assert_eq!(site(&d, "780299801003")["milepost"], 100.2);
    assert_eq!(rebuilds(&d), 1);
    let v = install(&mut d, &p).unwrap();
    assert_eq!(v["changes"], c["changes"]);
    assert_eq!(v["changes"], json!({"new": 1, "changed": 1, "removed": 1}));
    assert_eq!(site(&d, "780299801003")["milepost"], 100.4);
    assert!(d.itc_wayside("780299801203", None, 1).unwrap().is_none());
    assert_eq!(rebuilds(&d), 2);

    let e = install(&mut d, &pack()).unwrap_err().to_string();
    assert!(e.contains("older revision 3"), "{e}");
    let l = d.packs().unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(
        (&l[0]["revision"], &l[0]["license"], &l[0]["sites"]),
        (&json!(4), &json!("ODbL-1.0"), &json!(2))
    );
    assert_eq!(l[0]["sources"], json!({"s1": "made up"}));
}

#[test]
fn a_layout_of_a_pack_reads_the_history_again() {
    let mut d = db();
    let status = "73807380";
    d.conn
        .execute_batch(&format!(
            "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss, last_ms, status)
               VALUES ('780299801003', 802, 998, 10, 3, 9, '{status}');
             INSERT INTO itc_wayside_changes (wiu, ts_ms, link_type, status, devices, changed)
               VALUES ('780299801003', 9, 52, '{status}', '[]', '[]');"
        ))
        .unwrap();
    let state = |d: &Db| {
        let w = site(d, "780299801003");
        (
            w["layout"].clone(),
            w["devices"].clone(),
            w["history"][0]["devices"].clone(),
        )
    };
    // as the hub reads it without a pack
    let tx = d.conn.transaction().unwrap();
    crate::itc::redecode_wayside(&tx, "780299801003").unwrap();
    tx.commit().unwrap();
    let before = state(&d);
    let mut p = pack();
    p["sites"][0]["layout"]["value"] = json!({"switches": 2, "signals": 5});
    install(&mut d, &p).unwrap();
    let with = state(&d);
    assert_eq!(with.0, json!({"switches": 2, "signals": 5}), "{with:?}");
    assert_ne!(with, before);
    d.remove_pack(802, 998).unwrap();
    assert_eq!(state(&d), before);
}

/// Each change makes the file wrong: it is refused with a text that tells where, and the hub stays
/// as it was, with the installed pack.
#[test]
fn a_wrong_file_changes_nothing() {
    let mut d = db();
    install(&mut d, &pack()).unwrap();
    let all = |d: &Db| {
        format!(
            "{:?}{:?}{:?}",
            d.itc_waysides().unwrap(),
            d.itc_lines().unwrap(),
            d.packs().unwrap()
        )
    };
    let before = all(&d);
    let second = "780299801203";
    let long = "x".repeat(MAX_TEXT + 1);
    let v = |x: Value| json!({"value": x, "confidence": "inferred", "source": "s1"});
    let cases: Vec<(&str, Value, &str)> = vec![
        ("/format", json!(2), "update fredhub"),
        ("/format", json!("1"), "no format number"),
        ("/format", json!(0), "format 0"),
        ("/kind", json!("codes"), "signal codes"),
        ("/kind", json!("other"), "kind"),
        ("/revision", json!(0), "revision"),
        ("/revision", json!(-1), "not correct"),
        ("/railroad", json!(803), "not on railroad 803"),
        ("/railroad", json!(1000), "railroad and line"),
        ("/name", json!(""), "name"),
        ("/name", json!(long), "name"),
        ("/name", json!("<b>x</b>"), "not allowed"),
        ("/name", json!("a\u{202e}b"), "not allowed"),
        ("/license", json!("a\nb"), "license"),
        ("/attribution/0", json!("<script>"), "attribution"),
        ("/sources/s1", json!(""), "sources"),
        ("/area", json!([40.0, -100.5, 39.0, -100.0]), "area"),
        (
            "/area",
            json!([40.0, -100.5, 40.05, -100.0]),
            "not in the area",
        ),
        ("/area", json!([40.0, -100.5]), "not correct"),
        ("/rising/value", json!("south"), "the same"),
        ("/rising/value", json!("<i>"), "one word"),
        ("/rising/confidence", json!("sure"), "not correct"),
        ("/rising/source", json!("s9"), "list of sources"),
        ("/falling", Value::Null, "all three"),
        ("/first_signal/value", json!("up"), "not correct"),
        ("/equations/value/0/ahead", json!(-1), "equations"),
        ("/sites", json!([]), "no signal site"),
        ("/sites/0/wiu", json!(second), "there twice"),
        ("/sites/0/wiu", json!("78029980100"), "12 digits"),
        ("/sites/0/wiu", json!(780299801003i64), "not correct"),
        ("/sites/0/name/value", json!("a\u{7}"), "not allowed"),
        ("/sites/0/milepost/value", json!("100"), "not correct"),
        ("/sites/0/milepost/value", json!(1e9), "milepost"),
        ("/sites/0/position/value", json!([91, 0]), "not in the area"),
        ("/sites/0/position/error_m", json!(-5), "error"),
        ("/sites/0/layout/value/signals", json!(13), "layout"),
        ("/sites/0/layout/value/switches", json!(-1), "not correct"),
        (
            "/sites/0/signal_directions",
            v(json!([{"n": 4, "facing": "rising"}])),
            "1 to 3",
        ),
        (
            "/sites/0/signal_directions",
            v(json!([{"n": 2, "facing": "rising"}, {"n": 2, "facing": "falling"}])),
            "signal 2 is there twice",
        ),
        (
            "/sites/0/signal_directions",
            v(json!([{"n": 2, "facing": "north"}])),
            "not correct",
        ),
    ];
    for (at, value, want) in cases {
        let mut p = pack();
        *p.pointer_mut(at).unwrap() = value.clone();
        let e = format!("{:#}", install(&mut d, &p).unwrap_err());
        assert!(e.contains(want), "{at} = {value}: {e}");
        assert_eq!(all(&d), before, "{at}");
    }
    let good = pack().to_string();
    for (text, want) in [
        ("", "not a JSON file"),
        ("wiu\tname\n", "not a JSON file"),
        ("[]", "no format number"),
        (&good[..good.len() - 1], "not a JSON file"),
        (
            &good.replace(r#"{"s1":"made up"}"#, r#"{"s1":"a","s1":"b"}"#),
            "same source",
        ),
        (
            &good.replace(r#""revision":3"#, r#""revision":3,"revision":4"#),
            "duplicate",
        ),
        (&" ".repeat(MAX_BODY + 1), "larger than"),
    ] {
        let e = format!("{:#}", d.import_pack(text, 1, false).unwrap_err());
        assert!(e.contains(want), "{want}: {e}");
    }
    assert_eq!(all(&d), before);
}

#[test]
fn fields_that_are_not_known_are_ignored_and_the_directions_can_be_missing() {
    let mut d = db();
    let mut p = pack();
    p["later"] = json!({"x": 1});
    p["sites"][0]["later"] = json!(1);
    for k in ["rising", "falling", "first_signal", "equations"] {
        p.as_object_mut().unwrap().remove(k);
    }
    install(&mut d, &p).unwrap();
    assert!(d.itc_lines().unwrap().is_empty());
    // a direction that nobody knows is as if it is not there
    let mut p = pack();
    p["rising"]["confidence"] = json!("unknown");
    install(&mut d, &p).unwrap();
    assert!(d.itc_lines().unwrap().is_empty());
    assert_eq!(d.packs().unwrap()[0]["directions"], Value::Null);
}

/// The readers of the API see the views too, and a second start of the hub changes nothing.
#[test]
fn a_file_is_opened_again() {
    let path = std::env::temp_dir().join(format!("fredhub-pack-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let p = path.to_str().unwrap();
    let mut d = Db::open(p, 120_000).unwrap();
    install(&mut d, &pack()).unwrap();
    drop(d);
    let d = Db::open(p, 120_000).unwrap();
    let r = Db::open_reader(p, 120_000).unwrap().unwrap();
    assert_eq!(site(&r, "780299801003")["name"], "CP Example");
    assert_eq!(r.itc_waysides().unwrap(), d.itc_waysides().unwrap());
    // the views are not in the file: an older version finds only tables
    let n: i64 = d
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'view'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
    drop((d, r));
    let _ = std::fs::remove_file(&path);
}
