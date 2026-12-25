use super::*;
use crate::itc::tests::{db, feed, status, wsm_at};

const MIN: i64 = 60_000;
const H: i64 = 60 * MIN;
/// The start of a 10-minute bucket.
const T0: i64 = 1_700_000_400_000;
const LINES: &str =
    "railroad\tline\trising\tfalling\tfirst_signal\n802\t999\tnorth\tsouth\tfalling\n";
/// A made-up line: groups 10 to 13; 13 has a mile marker and no position. One site of another line.
const SITES: &str = "wiu\tname\tmilepost\tlat\tlon\tswitches\tsignals\tlayout_status\n\
                     780299901003\tintermediate\t100.0\t45.000\t-120.0\t0\t2\tconfirmed\n\
                     780299901103\tCP Test\t101.0\t45.015\t-120.0\t0\t2\tconfirmed\n\
                     780299901203\t\t102.0\t45.030\t-120.0\t0\t2\tconfirmed\n\
                     780299901303\t\t103.0\t\t\t0\t2\tconfirmed\n\
                     780299802003\t\t50.0\t45.5\t-121.0\t0\t2\tconfirmed\n";
const W: [&str; 4] = [
    "780299901003",
    "780299901103",
    "780299901203",
    "780299901303",
];

fn line_db() -> Db {
    let mut d = db();
    d.import_lines(LINES, 1).unwrap();
    d.import_waysides(SITES, 1).unwrap();
    d
}

/// A record with a wayside track: the front at each site at `heads`.
fn track(line: i64, wius: &[&str], heads: &[i64]) -> Value {
    let ws: Vec<Value> = wius
        .iter()
        .zip(heads)
        .enumerate()
        .map(|(k, (w, h))| {
            json!({"wiu": w, "group": 10 + k, "head_ms": h, "clear_ms": h + 5 * MIN, "clear_rear": true,
                "head_window_s": 0, "head_heard_ms": null})
        })
        .collect();
    let (a, b) = (heads[0], heads[heads.len() - 1]);
    json!({"parts": [format!("track:802-{line}:r:{}:{a}", wius[0])], "waysides": ws,
        "line": {"railroad": 802, "line": line}, "direction": {"value": "north"},
        "locos": [{"radio_id": "aa0001", "number": "4417", "railroad": "xr", "confidence": "probable"}],
        "anchor_ms": a, "span": {"start_ms": a, "end_ms": b + 5 * MIN}})
}

fn eot(unit: i64, kind: &str, a: i64, b: i64) -> Value {
    json!({"parts": [format!("eot:{unit}:{a}")], "unit_addr": unit, "anchor_ms": a, "span": {"start_ms": a, "end_ms": b},
        "eot": {"unit_addr": unit, "kind": kind, "start_ms": a, "end_ms": b, "source": "eot"}})
}

fn store(d: &mut Db, recs: &[Value]) {
    d.store_train_records(0, i64::MAX, recs).unwrap();
}

fn get(d: &Db, line: Option<&str>, since: i64, until: i64) -> Value {
    d.playback(line, None, since, until).unwrap().unwrap()
}

#[test]
fn gaps_of_whole_buckets() {
    let b = |n: i64| T0 + n * BUCKET_MS;
    assert_eq!(
        gaps(&[b(0), b(1), b(2)], b(0), b(3)),
        Vec::<[i64; 2]>::new()
    );
    // two missing buckets are one gap
    assert_eq!(gaps(&[b(0), b(3)], b(0), b(4)), [[b(1), b(3)]]);
    // a bucket that is only partly in the range tells nothing
    assert_eq!(
        gaps(&[b(1)], b(0) + 1, b(2) + 5 * MIN),
        Vec::<[i64; 2]>::new()
    );
    assert_eq!(gaps(&[], b(0), b(2)), [[b(0), b(2)]]);
    assert_eq!(gaps(&[], b(1), b(0)), Vec::<[i64; 2]>::new());
}

#[test]
fn empty_database() {
    let v = get(&db(), None, T0, T0 + H);
    assert!(v["line"].is_null() && v["data_from_ms"].is_null());
    for k in ["lines", "waysides", "trains", "other_lines", "itc_gaps"] {
        assert_eq!(v[k], json!([]), "{k}");
    }
    assert_eq!(v["others"], json!({}));
    assert!(db()
        .playback(Some("802:1"), None, T0, T0 + H)
        .unwrap()
        .is_none());
    assert!(db()
        .playback(Some("x"), None, T0, T0 + H)
        .unwrap()
        .is_none());
}

#[test]
fn points_and_rear_are_evidence_only() {
    let mut d = line_db();
    let mut r = track(999, &W, &[T0, T0 + 2 * MIN, T0 + 4 * MIN, T0 + 6 * MIN]);
    // moved by the model between its neighbors; heard late, with no neighbors to place it
    r["waysides"][1]["head_heard_ms"] = json!(T0 + 3 * MIN);
    r["waysides"][1]["head_window_s"] = json!(90);
    r["waysides"][2]["head_window_s"] = json!(9);
    r["waysides"][3]["head_window_s"] = json!(8);
    // not the rear, and a site that is missing from the record
    r["waysides"][1]["clear_rear"] = json!(false);
    r["waysides"][3]["group"] = json!(14);
    store(&mut d, &[r]);
    let v = get(&d, None, T0 - H, T0 + H);
    let t = &v["trains"][0];
    let sure: Vec<&Value> = t["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["sure"])
        .collect();
    assert_eq!(sure, [true, false, false, true]);
    assert_eq!(
        t["points"][3],
        json!({"ms": T0 + 6 * MIN, "wiu": W[3], "sure": true})
    );
    // the clear of the first site is the rear at the second one; the others give none
    assert_eq!(t["rear"], json!([{"ms": T0 + 5 * MIN, "wiu": W[1]}]));
    assert_eq!(
        t["heard"],
        json!([{"source": "itc", "start_ms": T0, "end_ms": T0 + 6 * MIN}])
    );
    assert_eq!(t["lead"]["number"], "4417");
    assert_eq!(v["line"]["key"], "802:999");
    assert_eq!(v["line"]["first_signal"], "falling");
    assert_eq!(v["waysides"][1]["mp_cont"], 101.0);
    assert!(v["waysides"][3]["lat"].is_null());
}

#[test]
fn time_edges() {
    let mut d = line_db();
    store(
        &mut d,
        &[
            track(999, &W[..3], &[T0, T0 + 2 * MIN, T0 + 4 * MIN]),
            eot(5, "train", T0 + H, T0 + 2 * H),
        ],
    );
    let n = |a: i64, b: i64| get(&d, None, a, b)["trains"].as_array().unwrap().len();
    // the last evidence of the track: the rear at the third site, 7 min after the start
    assert_eq!(n(T0 + 7 * MIN, T0 + 10 * MIN), 1);
    // its record goes on until the last clear, but that clear has no next site
    assert_eq!(n(T0 + 7 * MIN + 1, T0 + 10 * MIN), 0);
    assert_eq!(n(T0 - H, T0), 1);
    assert_eq!(n(T0 - H, T0 - 1), 0);
    assert_eq!(n(T0 + 2 * H, T0 + 3 * H), 1);
    assert_eq!(n(T0, T0 + 3 * H), 2);
    // a train that is partly in the range keeps all its points
    let v = get(&d, None, T0 + MIN, T0 + 3 * MIN);
    assert_eq!(v["trains"][0]["points"].as_array().unwrap().len(), 3);
}

#[test]
fn other_lines_and_records_are_counted() {
    let mut d = line_db();
    let mut dpu = json!({"parts": ["dpu:7"], "anchor_ms": T0 + 3, "span": {"start_ms": T0 + 3, "end_ms": T0 + MIN},
        "dpu": {"id": 7, "start_ms": T0 + 3, "end_ms": T0 + MIN}});
    dpu["locos"] = json!([]);
    store(
        &mut d,
        &[
            track(998, &["780299802003", "780299802103"], &[T0, T0 + MIN]),
            eot(5, "train", T0 + 1, T0 + H),
            eot(6, "idle", T0 + 2, T0 + H),
            eot(7, "polling", T0 + 4, T0 + H),
            dpu,
        ],
    );
    let v = get(&d, Some("999"), T0, T0 + H);
    let classes: Vec<&Value> = v["trains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["class"])
        .collect();
    assert_eq!(classes, ["train", "dpu_only"]);
    assert_eq!(v["trains"][0]["points"], json!([]));
    assert_eq!(v["trains"][0]["unit_addr"], 5);
    assert_eq!(v["others"], json!({"idle": 1, "polling": 1}));
    assert_eq!(
        v["other_lines"],
        json!([{"key": "802:998", "label": "line 998", "trains": 1}])
    );
    // that line has no line data: its train has points, and its site no place on a scale
    let v = get(&d, Some("802:998"), T0, T0 + H);
    assert_eq!(v["line"]["line_data"], false);
    assert!(v["waysides"][0]["mp_cont"].is_null() && v["line"]["rising"].is_null());
    assert_eq!(v["trains"].as_array().unwrap().len(), 3);
    assert_eq!(v["other_lines"], json!([]));
}

#[test]
fn signal_states_and_reception_gaps() {
    let mut d = line_db();
    let mut ws = |ts: i64, codes: &[u8]| feed(&mut d, ts, 0x34, wsm_at(W[0], &status(&[], codes)));
    // signal 1 faces south (falling), signal 2 north
    ws(T0, &[3, 3]);
    ws(T0 + 20 * MIN, &[3, 15]);
    ws(T0 + 50 * MIN, &[3, 31]);
    let v = get(&d, None, T0 + 10 * MIN, T0 + H);
    let s = &v["waysides"][0]["states"];
    // the state before the range keeps its own time
    assert_eq!(s[0], json!([T0, "clear", "clear", "clear"]));
    assert_eq!(s[1], json!([T0 + 20 * MIN, "stop", "clear", "stop"]));
    // a code without a known meaning stays unknown
    assert_eq!(s[2][1], "unknown");
    assert_eq!(v["waysides"][1]["states"], json!([]));
    assert_eq!(v["data_from_ms"], T0);
    assert_eq!(
        v["itc_gaps"],
        json!([
            [T0 + 10 * MIN, T0 + 20 * MIN],
            [T0 + 30 * MIN, T0 + 50 * MIN]
        ])
    );
    // a hub that did not run yet at the start of the range: that time is not a gap
    let v = get(&d, None, T0 - 10 * H, T0 + 10 * MIN);
    assert_eq!(v["itc_gaps"], json!([]));
}

#[test]
fn the_answer_has_limits() {
    let mut d = line_db();
    let recs: Vec<Value> = (0..MAX_TRAINS as i64 + 5)
        .map(|i| eot(i, "train", T0 + i, T0 + H + i))
        .collect();
    store(&mut d, &recs);
    let v = get(&d, None, T0, T0 + H);
    assert_eq!(v["trains"].as_array().unwrap().len(), MAX_TRAINS);
    assert_eq!(v["truncated"], json!({"trains": true, "signals": false}));
    // the newest stay
    assert_eq!(v["trains"][0]["unit_addr"], 5);
    for i in 0..MAX_CHANGES as i64 + 3 {
        let code = if i % 2 == 0 { 3 } else { 15 };
        d.conn
            .execute(
                "INSERT INTO itc_wayside_changes (wiu, ts_ms, link_type, status, devices, changed)
                 VALUES (?1, ?2, 52, '', ?3, '[]')",
                params![
                    W[0],
                    T0 + i,
                    format!("[{{\"device\":\"signal\",\"code\":{code},\"aspect\":\"clear\"}}]")
                ],
            )
            .unwrap();
    }
    let v = get(&d, None, T0, T0 + H);
    assert_eq!(v["truncated"]["signals"], true);
    // the same look all the time is one state
    assert_eq!(
        v["waysides"][0]["states"],
        json!([[T0 + 3, null, "clear", "clear"]])
    );
}

#[tokio::test]
async fn route() {
    use crate::{api_playback, PlaybackQuery, Query, State, StatusCode};
    use axum::response::IntoResponse;
    let st = crate::tests::state("");
    let ask = |line: Option<&str>, since: Option<i64>, until: Option<i64>| {
        let q = PlaybackQuery {
            line: line.map(Into::into),
            since,
            until,
        };
        let st = st.clone();
        async move {
            let r = api_playback(State(st), Query(q)).await.into_response();
            let s = r.status();
            let b = axum::body::to_bytes(r.into_body(), 1 << 24).await.unwrap();
            (s, serde_json::from_slice::<Value>(&b).unwrap_or_default())
        }
    };
    let (s, v) = ask(None, Some(0), Some(T0)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["since_ms"], T0 - MAX_RANGE_MS, "a day at most");
    let (_, v) = ask(None, None, None).await;
    assert_eq!(
        v["until_ms"].as_i64().unwrap() - v["since_ms"].as_i64().unwrap(),
        MAX_RANGE_MS
    );
    assert_eq!(
        ask(None, Some(T0 + 1), Some(T0)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        ask(Some("802:1"), None, None).await.0,
        StatusCode::NOT_FOUND
    );
}
