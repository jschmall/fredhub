use super::*;
use crate::itc::tests::{db, feed, status, wsm_at};

const T0: i64 = 1_700_000_000_000;
const LINES: &str = "railroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus\tevidence\n\
                     802\t999\tnorth\tsouth\tfalling\t\tinferred\tmade up\n";
// made-up waysides of line 999 (groups 10, 12, 14 with mileposts, 16 without) and one of line 998
const WAYSIDES: &str = "wiu\tname\tmilepost\tlat\tlon\tswitches\tsignals\tlayout_status\n\
                        780299901003\tintermediate\t100.0\t45.000\t-120.0\t0\t2\tconfirmed\n\
                        780299901203\tCP Test\t101.0\t45.015\t-120.0\t0\t2\tconfirmed\n\
                        780299901403\t\t102.0\t45.030\t-120.0\t0\t2\tconfirmed\n\
                        780299901603\t\t\t\t\t0\t2\tconfirmed\n\
                        780299802003\t\t50.0\t45.5\t-121.0\t0\t2\tconfirmed\n";
const W: [&str; 4] = [
    "780299901003",
    "780299901203",
    "780299901403",
    "780299901603",
];

/// Signal codes (signal 1 faces south, signal 2 north) at each time: a northbound train passes
/// the three waysides 2 min apart; its block clears behind it 4 min after the head, except at
/// the last wayside, whose signal stays at restricting for 3 h (held by something else).
fn fixture() -> Db {
    let mut d = db();
    d.import_lines(LINES, 1).unwrap();
    d.import_waysides(WAYSIDES, 1).unwrap();
    let ws = |d: &mut Db, ts: i64, wiu: &str, codes: &[u8]| {
        feed(d, ts, 0x34, wsm_at(wiu, &status(&[], codes)));
    };
    for w in W {
        ws(&mut d, T0, w, &[3, 3]);
    }
    ws(&mut d, T0, "780299802003", &[3, 3]);
    let t = T0 + 3_600_000;
    for (k, w) in W[..3].iter().enumerate() {
        let head = t + k as i64 * 120_000;
        ws(&mut d, head, w, &[3, 14]);
        let clear = if k == 2 {
            head + 3 * 3_600_000
        } else {
            head + 240_000
        };
        ws(&mut d, clear, w, &[3, 8]);
        ws(&mut d, clear + 60_000, w, &[3, 3]);
    }
    // a southbound drop at the first wayside later on, and the wayside dark for a while
    ws(&mut d, t + 5 * 3_600_000, W[0], &[15, 3]);
    ws(&mut d, t + 5 * 3_600_000 + 300_000, W[0], &[30, 30]);
    d
}

/// The record of the northbound train, as the model stores it (waysides with head and clear).
fn insert_record(d: &Db) -> i64 {
    let t = T0 + 3_600_000;
    let ws: Vec<Value> = W[..3]
        .iter()
        .enumerate()
        .map(|(k, w)| {
            let head = t + k as i64 * 120_000;
            let clear = if k == 2 {
                head + 3 * 3_600_000
            } else {
                head + 240_000
            };
            json!({"wiu": w, "group": 10 + 2 * k, "name": null, "milepost": 100.0 + k as f64,
                   "head_ms": head, "clear_ms": clear, "signal": 2, "from": 3, "to": 14,
                   "source": "itc", "confidence": "inferred"})
        })
        .collect();
    let rec = json!({"anchor_ms": t + 120_000, "line": {"railroad": 802, "line": 999},
        "direction": {"value": "north"}, "waysides": ws, "unit_addr": 12345,
        "locos": [{"radio_id": "aa0001", "number": "4417", "railroad": "xr"}],
        "sources": ["itc", "eot"]});
    d.conn
        .execute(
            "INSERT INTO train_records (anchor_ms, start_ms, end_ms, keys, record) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![t + 120_000, t, t + 4 * 3_600_000, "track:802-999:1:2:3", rec.to_string()],
        )
        .unwrap();
    d.conn.last_insert_rowid()
}

fn history(d: &Db, line: Option<&str>, since: i64, until: i64) -> Value {
    hv(d.wayside_history(line, None, None, since, until, true))
}

/// The answer as JSON.
fn hv(h: Result<Option<History>>) -> Value {
    serde_json::to_value(h.unwrap().unwrap()).unwrap()
}

#[test]
fn late_clear_rule() {
    assert_eq!(late_clear_s(&[]), 600.0);
    assert_eq!(late_clear_s(&[100.0, 200.0, 300.0]), 600.0);
    // the median of the sorted delays (index n/2), times 3; negative delays left out
    assert_eq!(late_clear_s(&[500.0, 300.0, 400.0, -50.0]), 1200.0);
    assert_eq!(late_clear_s(&[300.0, 400.0]), 1200.0);
}

#[test]
fn line_choice_and_order() {
    let d = fixture();
    let all = history(&d, None, T0, T0 + 10 * 3_600_000);
    // no station: the line with the most waysides
    assert_eq!(all["line"]["key"], "802:999");
    assert_eq!(all["line"]["line_data"], true);
    assert_eq!(all["line"]["first_signal"], "falling");
    let wius: Vec<&str> = all["waysides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["wiu"].as_str().unwrap())
        .collect();
    // milepost order, the wayside without a milepost last; line 998 not here
    assert_eq!(wius, W.to_vec());
    assert_eq!(all["lines"].as_array().unwrap().len(), 2);
    let other = history(&d, Some("802:998"), T0, T0 + 3_600_000);
    assert_eq!(other["waysides"].as_array().unwrap().len(), 1);
    assert_eq!(other["line"]["line_data"], false);
    // no line data: no facing
    assert!(other["waysides"][0]["signals"][0]["facing"].is_null());
    assert_eq!(
        history(&d, Some("998"), T0, T0 + 1)["line"]["key"],
        "802:998"
    );
    assert!(d
        .wayside_history(Some("802:1"), None, None, T0, T0 + 1, true)
        .unwrap()
        .is_none());
    assert!(d
        .wayside_history(Some("x"), None, None, T0, T0 + 1, true)
        .unwrap()
        .is_none());
    // one wayside alone
    let one = hv(d.wayside_history(None, Some(W[1]), None, T0, T0 + 10 * 3_600_000, true));
    assert_eq!(one["waysides"].as_array().unwrap().len(), 1);
    assert_eq!(one["waysides"][0]["wiu"], W[1]);
    // signals: 1 faces south (falling), 2 north
    assert_eq!(
        all["waysides"][0]["signals"],
        json!([{"n": 1, "facing": "falling"}, {"n": 2, "facing": "rising"}])
    );
    // changes=0: lanes and trains only
    let lean = hv(d.wayside_history(None, None, None, T0, T0 + 10 * 3_600_000, false));
    assert!(lean["waysides"][0].get("history").is_none());
    assert_eq!(
        lean["waysides"][0]["segments"],
        all["waysides"][0]["segments"]
    );
}

#[test]
fn history_matches_the_per_wiu_call() {
    let d = fixture();
    for (since, until) in [
        (0, T0 + 10 * 3_600_000),
        (T0 + 3_600_000 + 60_000, T0 + 3 * 3_600_000),
        (T0 + 4 * 3_600_000, T0 + 4 * 3_600_000 + 1),
    ] {
        let h = history(&d, None, since, until);
        for w in h["waysides"].as_array().unwrap() {
            let wiu = w["wiu"].as_str().unwrap();
            let one = d.itc_wayside(wiu, Some(since), 1000).unwrap().unwrap();
            let want: Vec<Value> = one["history"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["ts_ms"].as_i64().unwrap() <= until)
                .cloned()
                .collect();
            assert_eq!(w["history"], json!(want), "{wiu} {since}..{until}");
            assert_eq!(w["changes"], want.len());
        }
    }
}

/// The lanes: contiguous stretches from since to until, starting at the state before the
/// range, a new stretch exactly at each change of signal codes, each with that change's codes.
#[test]
fn lanes_match_the_change_list() {
    let d = fixture();
    let t = T0 + 3_600_000;
    for (since, until) in [(0, T0 + 10 * 3_600_000), (t + 60_000, t + 2 * 3_600_000)] {
        let h = history(&d, None, since, until);
        for w in h["waysides"].as_array().unwrap() {
            let segs = w["segments"].as_array().unwrap();
            assert_eq!(segs[0]["start_ms"], since);
            assert_eq!(segs.last().unwrap()["end_ms"], until);
            for p in segs.windows(2) {
                assert_eq!(p[0]["end_ms"], p[1]["start_ms"]);
                assert_ne!(p[0]["codes"], p[1]["codes"], "{} merged", w["wiu"]);
            }
            let changes: Vec<&Value> = w["history"].as_array().unwrap().iter().rev().collect();
            let codes = |c: &Value| -> Value {
                c["devices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|d| d["device"] == "signal")
                    .map(|d| d["code"].clone())
                    .collect()
            };
            // every boundary is a change time
            for s in &segs[1..] {
                assert!(changes.iter().any(|c| c["ts_ms"] == s["start_ms"]));
            }
            for c in &changes {
                let ts = c["ts_ms"].as_i64().unwrap();
                let seg = segs
                    .iter()
                    .find(|s| {
                        s["start_ms"].as_i64().unwrap() <= ts
                            && (ts < s["end_ms"].as_i64().unwrap() || s["end_ms"] == until)
                    })
                    .unwrap();
                assert_eq!(seg["codes"], codes(c), "{} at {ts}", w["wiu"]);
            }
            // before the first change in the range: the state before the range
            let first = &segs[0];
            match w["before"].as_object() {
                Some(_) => assert_eq!(first["codes"], codes(&w["before"])),
                None => assert_eq!(first["heard"], false),
            }
        }
    }
    // the passage at the first wayside: north side restricting, south side clear
    let h = history(&d, None, t - 60_000, t + 600_000);
    let s = &h["waysides"][0]["segments"];
    assert_eq!(
        (&s[1]["rising"], &s[1]["falling"], &s[1]["all"]),
        (
            &json!("restricting"),
            &json!("clear"),
            &json!("restricting")
        )
    );
    // dark later; and the wayside without a milepost was never heard after its first state
    let h = history(&d, None, t + 5 * 3_600_000 + 400_000, t + 6 * 3_600_000);
    assert_eq!(h["waysides"][0]["segments"][0]["all"], "dark");
    assert_eq!(h["waysides"][3]["segments"][0]["all"], "clear");
}

#[test]
fn late_block_clears_are_flagged() {
    let d = fixture();
    let id = insert_record(&d);
    let t = T0 + 3_600_000;
    let h = history(&d, None, T0, t + 5 * 3_600_000);
    let p = h["passages"].as_array().unwrap();
    assert_eq!(p.len(), 3);
    let tr = &h["trains"];
    assert_eq!(tr.as_array().unwrap().len(), 1);
    assert_eq!(tr[0]["id"], id);
    assert_eq!(tr[0]["direction"], "north");
    assert_eq!(tr[0]["lead"]["number"], "4417");
    assert_eq!(tr[0]["unit_addr"], 12345);
    // delays 240, 240, 10800 s: median 240, so late beyond max(600, 720) s
    assert_eq!(tr[0]["late_after_s"], 720.0);
    for (k, x) in p.iter().enumerate() {
        assert_eq!(x["record_id"], id);
        assert_eq!(x["wiu"], W[k]);
        assert_eq!(
            (&x["from_aspect"], &x["to_aspect"]),
            (&json!("clear"), &json!("restricting"))
        );
        assert_eq!(x["late"], k == 2, "{k}");
    }
    assert_eq!(p[2]["clear_after_s"], 10_800.0);
    // a range holding only the late clear still lists that wayside's passage
    let h = history(&d, None, t + 3 * 3_600_000, t + 3 * 3_600_000 + 600_000);
    let p = h["passages"].as_array().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((&p[0]["wiu"], &p[0]["late"]), (&json!(W[2]), &json!(true)));
    // a range before the train: none
    let none = history(&d, None, T0, t - 1);
    assert_eq!(
        (&none["passages"], &none["trains"]),
        (&json!([]), &json!([]))
    );
}

#[test]
fn passages_have_the_rear_of_the_model() {
    let d = fixture();
    let id = insert_record(&d);
    let get = || {
        let h = history(&d, None, T0, T0 + 6 * 3_600_000);
        let p = h["passages"].as_array().unwrap();
        assert_eq!(p.len(), 3);
        p.iter()
            .map(|x| {
                let o = x.as_object().unwrap();
                (o["late"].clone(), o["clear_rear"].clone())
            })
            .collect::<Vec<_>>()
    };
    let row = |late: Value, rear: Value| (late, rear);
    // a record from before the model stored it
    assert_eq!(
        get(),
        [
            row(json!(false), Value::Null),
            row(json!(false), Value::Null),
            row(json!(true), Value::Null)
        ]
    );
    // the rear, a rejected clear that is not late, a late one
    let set = |path: &str, v: &str| {
        d.conn
            .execute(
                "UPDATE train_records SET record = json_set(record, ?2, json(?3)) WHERE id = ?1",
                params![id, path, v],
            )
            .unwrap();
    };
    set("$.waysides[0].clear_rear", "true");
    set("$.waysides[1].clear_rear", "false");
    set("$.waysides[2].clear_rear", "false");
    assert_eq!(
        get(),
        [
            row(json!(false), json!(true)),
            row(json!(false), json!(false)),
            row(json!(true), json!(false))
        ]
    );
    // no clear: neither
    set("$.waysides[1].clear_ms", "null");
    assert_eq!(get()[1], row(Value::Null, Value::Null));
}

/// The 12-10 replay (private files): the history call gives every wayside of the station's
/// line the same changes, in the same order, as the per-WIU call; its lanes follow those
/// changes; its passages are the stored records' wayside heads and clears.
#[test]
fn replay_history() {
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
    let mut d = db();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    let pk = crate::train_model::tests::replay_packets(&path);
    for p in &pk {
        d.insert_itc_packet_model(p.ts, p.ts, &p.msg(0), true, 600_000, &mut Vec::new())
            .unwrap();
    }
    let (first, end) = (pk[0].ts, pk.last().unwrap().ts + 20 * MIN);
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
    let t0 = std::time::Instant::now();
    let h = hv(d.wayside_history(None, None, station, first, end, true));
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(h["line"]["station"], true);
    let ws = h["waysides"].as_array().unwrap();
    let mut n = 0;
    for w in ws {
        let wiu = w["wiu"].as_str().unwrap();
        let one = d.itc_wayside(wiu, Some(first), 1000).unwrap().unwrap();
        let want: Vec<Value> = one["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["ts_ms"].as_i64().unwrap() <= end)
            .cloned()
            .collect();
        assert_eq!(w["history"], json!(want), "{wiu}");
        n += want.len();
        let segs = w["segments"].as_array().unwrap();
        for s in &segs[1..] {
            assert!(want.iter().any(|c| c["ts_ms"] == s["start_ms"]), "{wiu}");
        }
    }
    // passages: every head of a stored track on this line in the range
    let wius: HashSet<&str> = ws.iter().map(|w| w["wiu"].as_str().unwrap()).collect();
    let mut want = 0;
    for r in d.train_records(0, 10_000).unwrap() {
        for w in r["waysides"].as_array().into_iter().flatten() {
            let head = w["head_ms"].as_i64();
            if wius.contains(w["wiu"].as_str().unwrap_or(""))
                && head.is_some_and(|h| (first..=end).contains(&h))
            {
                want += 1;
                assert!(h["passages"].as_array().unwrap().iter().any(|p| {
                    p["record_id"] == r["id"]
                        && p["wiu"] == w["wiu"]
                        && p["head_ms"] == w["head_ms"]
                }));
            }
        }
    }
    let late = h["passages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["late"] == true)
        .count();
    eprintln!(
        "replay history: {} waysides, {n} changes, {} passages ({want} heads, {late} late clears), {ms:.1} ms",
        ws.len(),
        h["passages"].as_array().unwrap().len()
    );
    assert!(want > 0, "no train passed: the test proves nothing");
}

/// Cost of the history call on a copy of a hub's wayside data (run with --ignored). The copy is
/// fetched with GETs only: `/api/itc/waysides`, every wayside's `/api/itc/waysides/{wiu}?since=0
/// &limit=1000`, the `train` records of `/api/trains` and `/api/config` (lat, lon), as one JSON
/// file `FREDHUB_PROD_WAYSIDES` (`{now_ms, waysides, history, records, station}`). The copy's
/// changes and records are repeated a day earlier each, back to `FREDHUB_PROD_DAYS` (default 7)
/// days. Prints the time of the call for the last day and for all days, with and without the
/// change lists, against one per-WIU call per wayside; checks the history call against those
/// calls; writes the day's answer to `FREDHUB_PROD_WAYSIDES_OUT/itc/waysides/history.json` for
/// `scripts/ui-dev.sh HUB --api DIR`. `FREDHUB_WAYSIDES` and `FREDHUB_LINES`: the site files.
#[test]
#[ignore]
fn prod_waysides() {
    let (Ok(path), Ok(wf), Ok(lf)) = (
        std::env::var("FREDHUB_PROD_WAYSIDES"),
        std::env::var("FREDHUB_WAYSIDES"),
        std::env::var("FREDHUB_LINES"),
    ) else {
        eprintln!("SKIP: FREDHUB_PROD_WAYSIDES, FREDHUB_WAYSIDES or FREDHUB_LINES not set");
        return;
    };
    let days: i64 = std::env::var("FREDHUB_PROD_DAYS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let p: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let now = p["now_ms"].as_i64().unwrap();
    let station = p["station"][0].as_f64().zip(p["station"][1].as_f64());
    let mut d = db();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    const DAY: i64 = 24 * H;
    let tx = d.conn.transaction().unwrap();
    for w in p["waysides"].as_array().unwrap() {
        tx.execute(
            "INSERT OR IGNORE INTO itc_waysides (wiu, railroad, line, grp, ss, messages, changes) VALUES (?1, ?2, ?3, ?4, ?5, 0, 0)",
            params![w["wiu"].as_str(), w["railroad"].as_i64(), w["line"].as_i64(), w["group"].as_i64(), w["ss"].as_i64()],
        )
        .unwrap();
        tx.execute(
            "UPDATE itc_waysides SET devices = ?2, status = ?3, last_ms = ?4, since_ms = ?5, first_ms = ?6,
                messages = ?7, changes = ?8, link_type = ?9 WHERE wiu = ?1",
            params![w["wiu"].as_str(), w["devices"].to_string(), w["status"].as_str(), w["last_ms"].as_i64(),
                w["since_ms"].as_i64(), w["first_ms"].as_i64(), w["messages"].as_i64(), w["changes"].as_i64(),
                w["link_type"].as_i64()],
        )
        .unwrap();
    }
    for k in 0..days {
        let sh = -k * DAY;
        for (wiu, h) in p["history"].as_object().unwrap() {
            for c in h.as_array().unwrap() {
                tx.execute(
                    "INSERT INTO itc_wayside_changes (wiu, ts_ms, packet_id, link_type, status, devices, changed)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![wiu, c["ts_ms"].as_i64().unwrap() + sh, c["packet_id"].as_i64(), c["link_type"].as_i64(),
                        c["status"].as_str(), c["devices"].to_string(), c["changed"].to_string()],
                )
                .unwrap();
            }
        }
        for r in p["records"].as_array().unwrap() {
            let mut r = r.clone();
            let shift = |v: &mut Value| {
                if let Some(t) = v.as_i64() {
                    *v = json!(t + sh);
                }
            };
            shift(&mut r["anchor_ms"]);
            for w in r["waysides"].as_array_mut().into_iter().flatten() {
                shift(&mut w["head_ms"]);
                shift(&mut w["clear_ms"]);
            }
            let keys: Vec<&str> = r["parts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            let keys = keys.join(" ");
            tx.execute(
                "INSERT INTO train_records (anchor_ms, start_ms, end_ms, keys, record) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![r["anchor_ms"].as_i64(), r["span"]["start_ms"].as_i64().unwrap_or(0) + sh,
                    r["span"]["end_ms"].as_i64().unwrap_or(0) + sh, keys, r.to_string()],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    // each timed call ends in the bytes the handler sends
    let time = |f: &dyn Fn() -> Vec<u8>| {
        let mut t: Vec<f64> = (0..15)
            .map(|_| {
                let t0 = std::time::Instant::now();
                std::hint::black_box(f());
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        t.sort_by(f64::total_cmp);
        (t[t.len() / 2], t[t.len() - 1])
    };
    for (label, since) in [
        ("1 day", now - DAY),
        (&format!("{days} days"), now - days * DAY),
    ] {
        let full = hv(d.wayside_history(None, None, station, since, now, true));
        let n: usize = full["waysides"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["history"].as_array().unwrap().len())
            .sum();
        let bytes = full.to_string().len();
        let lean_bytes = hv(d.wayside_history(None, None, station, since, now, false))
            .to_string()
            .len();
        let call = |changes: bool| {
            serde_json::to_vec(
                &d.wayside_history(None, None, station, since, now, changes)
                    .unwrap()
                    .unwrap(),
            )
            .unwrap()
        };
        let (a, amax) = time(&|| call(true));
        let (b, bmax) = time(&|| call(false));
        let wius: Vec<String> = full["waysides"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["wiu"].as_str().unwrap().to_owned())
            .collect();
        let (c, _) = time(&|| {
            let all: Vec<Vec<u8>> = wius
                .iter()
                .map(|w| {
                    serde_json::to_vec(&d.itc_wayside(w, Some(since), 1000).unwrap().unwrap())
                        .unwrap()
                })
                .collect();
            all.concat()
        });
        let set: HashSet<String> = wius.iter().cloned().collect();
        let (e, _) =
            time(&|| serde_json::to_vec(&d.wayside_passages(&set, since, now).unwrap()).unwrap());
        let n_trains = full["trains"].as_array().unwrap().len();
        let late = full["passages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["late"] == true)
            .count();
        eprintln!("PROD {label}: passages alone {e:.1} ms");
        eprintln!(
            "PROD {label}: {} waysides, {n} changes, {} passages of {n_trains} trains ({late} late clears): history {a:.1} ms (max {amax:.1}, {} kB), \
             changes=0 {b:.1} ms (max {bmax:.1}, {} kB); {} per-WIU calls {c:.1} ms",
            wius.len(),
            full["passages"].as_array().unwrap().len(),
            bytes / 1024,
            lean_bytes / 1024,
            wius.len()
        );
        for w in full["waysides"].as_array().unwrap() {
            let one = d
                .itc_wayside(w["wiu"].as_str().unwrap(), Some(since), 100_000)
                .unwrap()
                .unwrap();
            assert_eq!(w["history"], one["history"], "{}", w["wiu"]);
        }
    }
    if let Ok(out) = std::env::var("FREDHUB_PROD_WAYSIDES_OUT") {
        let dir = std::path::Path::new(&out).join("itc/waysides");
        std::fs::create_dir_all(&dir).unwrap();
        let v = hv(d.wayside_history(None, None, station, now - DAY, now, true));
        std::fs::write(dir.join("history.json"), v.to_string()).unwrap();
        eprintln!("wrote {}", dir.join("history.json").display());
    }
}

#[test]
fn a_signal_with_its_own_direction_moves_to_the_other_half() {
    let mut d = fixture();
    let (a, b) = (T0 + 3_600_000, T0 + 3_600_000 + 60_000);
    let before = history(&d, None, a, b);
    // the fixture's train drops signal 2 of the first site at `a`
    assert_eq!(
        before["waysides"][0]["segments"][0]["rising"],
        "restricting"
    );
    assert_eq!(before["waysides"][0]["segments"][0]["falling"], "clear");
    d.import_waysides(
        &format!("wiu\tsignal_directions\n{}\t1=rising;2=falling\n", W[0]),
        2,
    )
    .unwrap();
    let after = history(&d, None, a, b);
    assert_eq!(
        after["waysides"][0]["signals"],
        json!([{"n": 1, "facing": "rising"}, {"n": 2, "facing": "falling"}])
    );
    assert_eq!(after["waysides"][0]["segments"][0]["rising"], "clear");
    assert_eq!(
        after["waysides"][0]["segments"][0]["falling"],
        "restricting"
    );
    assert_eq!(after["waysides"][1], before["waysides"][1]);
}
