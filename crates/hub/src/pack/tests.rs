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
            "signal_directions": "inferred", "subdivision": "inferred"})
    );
    assert_eq!(
        w["signal_directions"],
        json!([{"n": 2, "facing": "falling"}])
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
        json!({"milepost": "inferred", "signal_directions": "inferred", "subdivision": "inferred"})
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
    // directions, equations, milepost 2x, name, position, its error, layout, signal directions
    assert_eq!(v["changes"], json!({"new": 0, "changed": 0, "removed": 9}));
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

/// `signal_directions` of a pack: used on `/api/itc/line` and in the wayside history, for a site that
/// was heard and one that was not; the user's own value wins; without the pack all is as before.
#[test]
fn signal_directions_of_a_pack_are_used() {
    let (heard, silent) = ("780299801003", "780299801203");
    let mut d = db();
    d.conn
        .execute_batch(&format!(
            "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss, last_ms, status)
               VALUES ('{heard}', 802, 998, 10, 3, 9, '73807380');
             INSERT INTO itc_wayside_changes (wiu, ts_ms, link_type, status, devices, changed)
               VALUES ('{heard}', 9, 52, '73807380', '[]', '[]');"
        ))
        .unwrap();
    let tx = d.conn.transaction().unwrap();
    crate::itc::redecode_wayside(&tx, heard).unwrap();
    tx.commit().unwrap();
    // the hub's own line, so that there is a rule without the pack too
    d.import_lines(
        "railroad\tline\trising\tfalling\tfirst_signal\n802\t998\tnorth\tsouth\tfalling\n",
        1,
    )
    .unwrap();
    // two sites with a position, and the station between them
    let mut p = pack();
    let v = |x: Value| json!({"value": x, "confidence": "inferred", "source": "s1"});
    p["sites"][1]["position"] = v(json!([40.2, -100.2]));
    p["sites"][1]["layout"] = v(json!({"switches": 0, "signals": 2}));
    p["sites"][1]["signal_directions"] =
        v(json!([{"n": 2, "facing": "falling"}, {"n": 1, "facing": "rising"}]));
    let with = |ways: Value| {
        let mut p = p.clone();
        p["sites"][0]["signal_directions"]["value"] = ways;
        p
    };
    let ways = |signals: &Value| -> Vec<String> {
        let s = signals.as_array().unwrap().iter();
        s.map(|s| s["facing"].as_str().unwrap().to_owned())
            .collect()
    };
    let on_line = |d: &Db, wiu: &str| {
        let g = d.line_geometry(Some((40.15, -100.2))).unwrap();
        let w = g["waysides"].as_array().unwrap().iter();
        ways(&w.clone().find(|w| w["wiu"] == wiu).unwrap()["signals"])
    };
    let in_history = |d: &Db| {
        let h = d.wayside_history(Some("802:998"), None, None, 0, 10, false);
        let h = h.unwrap().unwrap().waysides;
        let h: Vec<Value> = h.iter().map(|w| serde_json::to_value(w).unwrap()).collect();
        ways(&h.iter().find(|w| w["wiu"] == heard).unwrap()["signals"])
    };
    let before = in_history(&d);
    assert_eq!(before[..2], ["falling", "rising"]);

    // no exceptions: the rule of the line, as without the value
    install(&mut d, &with(json!([]))).unwrap();
    assert_eq!(on_line(&d, heard), ["falling", "rising", "rising"]);
    let w = site(&d, heard);
    assert_eq!(w["signal_directions"], Value::Null);
    assert_eq!(w["from_pack"]["signal_directions"], Value::Null);
    let n = rebuilds(&d);

    // only the directions of the signals are new: the trains are built again
    let two = json!([{"n": 2, "facing": "falling"}]);
    let c = install(&mut d, &with(two.clone())).unwrap();
    assert_eq!(c["changes"], json!({"new": 1, "changed": 0, "removed": 0}));
    assert_eq!(rebuilds(&d), n + 1);
    assert_eq!(on_line(&d, heard), ["falling", "falling", "rising"]);
    assert_eq!(on_line(&d, silent), ["rising", "falling"]);
    assert_eq!(in_history(&d)[..2], ["falling", "falling"]);
    assert_eq!(site(&d, heard)["signal_directions"], two);
    assert_eq!(d.export_waysides(802, 998).unwrap(), None);

    // the user's own value wins as a whole, and the difference is shown
    d.import_waysides(&format!("wiu\tsignal_directions\n{heard}\t1=rising\n"), 2)
        .unwrap();
    assert_eq!(on_line(&d, heard), ["rising", "rising", "rising"]);
    assert_eq!(in_history(&d)[..2], ["rising", "rising"]);
    assert_eq!(
        site(&d, heard)["from_pack"]["signal_directions"],
        Value::Null
    );
    assert_eq!(
        d.packs().unwrap()[0]["differences"][0],
        json!({"wiu": heard, "name": "CP Example", "value": "signal_directions",
            "local": "1=rising", "pack": "2=falling"})
    );
    let own = d.export_waysides(802, 998).unwrap().unwrap();
    assert!(own.contains("1=rising") && !own.contains("2=falling"));

    // without the own value the pack counts again, and without the pack the rule of the line
    d.import_waysides(&format!("wiu\tsignal_directions\n{heard}\t\n"), 3)
        .unwrap();
    assert_eq!(in_history(&d)[..2], ["falling", "falling"]);
    d.remove_pack(802, 998).unwrap();
    assert_eq!(in_history(&d), before);
    assert!(d.itc_lines().unwrap()[0].exceptions.is_empty());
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

/// The pack that `scripts/data-pack.py` makes from the two files of a line (scripts/test_data_pack.py
/// makes the same file) gives another hub the values that an import of the two files gives.
#[test]
fn a_pack_of_the_script_gives_the_values_of_its_files() {
    let mut files = db();
    let n = files.import_waysides(include_str!("made/waysides.tsv"), 1);
    assert_eq!(n.unwrap(), (4, 4, 0));
    let n = files.import_lines(include_str!("made/lines.tsv"), 1);
    assert_eq!(n.unwrap(), 1);
    let mut other = db();
    let r = other.import_pack(include_str!("made/pack.json"), 1, false);
    let r = r.unwrap();
    assert_eq!((&r["sites"], &r["not_used"]), (&json!(4), &json!(0)));
    // in the hub that has the files, no value is different
    let r = files.import_pack(include_str!("made/pack.json"), 1, true);
    assert_eq!(r.unwrap()["differences"], json!([]));
    let values = |d: &Db| -> Vec<Value> {
        let keys = [
            "wiu",
            "name",
            "subdivision",
            "milepost",
            "lat",
            "lon",
            "position_source",
            "position_error_m",
            "layout",
            "signal_directions",
        ];
        d.itc_waysides()
            .unwrap()
            .iter()
            .map(|w| json!(keys.map(|k| w[k].clone())))
            .collect()
    };
    assert_eq!(values(&other), values(&files));
    let line = |d: &Db| {
        let l = d.itc_lines().unwrap().remove(0);
        format!(
            "{} {} {} {:?} {:?}",
            l.rising, l.falling, l.first_signal_rising, l.equations, l.exceptions
        )
    };
    assert_eq!(line(&other), line(&files));
}

/// The same cases as `test_order` in scripts/test_data_pack.py: change both.
#[test]
fn mileposts_out_of_order_are_refused() {
    let names = ["0", "1", "2", "3", "4"];
    let order = |mps: &[f64], eq: &[(f64, f64)]| {
        let rows: Vec<(&str, f64)> = names.iter().copied().zip(mps.iter().copied()).collect();
        let eq: Vec<Equation> = eq
            .iter()
            .map(|&(back, ahead)| Equation { back, ahead })
            .collect();
        out_of_order(&rows, &eq).map(|[a, b]| (a.0, b.0))
    };
    let twice = [(120.5, 118.25)];
    assert_eq!(order(&[], &[]), None);
    assert_eq!(
        order(&[3.0, 2.0, 1.0], &[]),
        None,
        "the numbers can go down"
    );
    assert_eq!(order(&[1.0, 2.0, 5.0, 4.0, 6.0], &[]), Some(("2", "3")));
    assert_eq!(order(&[9.0, 2.0, 3.0, 4.0], &[]), Some(("0", "1")));
    assert_eq!(order(&[6.0, 5.0, 7.0, 4.0], &[]), Some(("1", "2")));
    // the numbers jump back: 118.25 to 120.5 are there twice
    assert_eq!(order(&[117.0, 119.0, 120.0, 118.5, 121.0], &twice), None);
    assert!(order(&[117.0, 119.0, 120.0, 118.5, 121.0], &[]).is_some());
    assert_eq!(order(&[121.0, 118.5, 120.0, 119.0, 117.0], &twice), None);
    assert!(order(&[117.0, 119.0, 116.0, 121.0], &twice).is_some());
    // a gap in the numbers
    assert_eq!(order(&[129.0, 132.0], &[(130.0, 131.75)]), None);

    let mut d = db();
    let mut p = pack();
    let v = |x: f64, c: &str| json!({"value": x, "confidence": c, "source": "s1"});
    let site = |w: &str, x: f64| json!({"wiu": w, "milepost": v(x, "inferred")});
    p["sites"]
        .as_array_mut()
        .unwrap()
        .extend([site("780299801403", 101.0), site("780299801603", 104.0)]);
    let e = format!("{:#}", install(&mut d, &p).unwrap_err());
    assert!(
        e.contains("not in the order") && e.contains("780299801403 has 101"),
        "{e}"
    );
    assert!(d.packs().unwrap().is_empty());
    // a value that is unknown is not used
    let mut q = p.clone();
    q["sites"][2]["milepost"] = v(101.0, "unknown");
    install(&mut d, &q).unwrap();
    // not every line has its groups in order: the pack can say so
    p["any_order"] = json!(true);
    install(&mut d, &p).unwrap();
}
