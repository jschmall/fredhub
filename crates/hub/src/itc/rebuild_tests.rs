//! A new model version makes the derived tables again from the stored packets, but most packets
//! are kept for some days only: with the same rules, everything must be as it was before.

use super::*;
use crate::itc_store::parse_fields;
use std::sync::Mutex;

const GAP: i64 = 600_000;
const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;
const T0: i64 = 1_700_006_400_000; // midnight
/// The raw packets from before this were deleted: noon of the 14th day, in the middle of a visit.
const CUT: i64 = T0 + 13 * DAY + DAY / 2;

// made-up radios, road numbers and wayside addresses
const DAILY: u32 = 0x49f0a1; // every day from 11:50 to 12:20
const LONG: u32 = 0x49f0a2; // from 30 h before the cut until 5 h after it
const SOON: u32 = 0x49f0a3; // a visit that ends just before the cut, the next starts soon after it
const BASE: u32 = 0x48f001;
const BASE2: u32 = 0x38aa01; // its prefix is not a base's: learned from its CNTL
const WAYSIDE: u64 = 780_299_901_203; // changes every day
const EDGE: u64 = 780_299_901_303; // changes 40 s before the cut, its burst goes on after it
const GONE: u64 = 780_299_901_403; // heard on the first days only

fn u24(x: u32) -> Vec<u8> {
    x.to_be_bytes()[1..].to_vec()
}

fn cntl(base: u32, loco: u32) -> (i64, Vec<u8>) {
    let mut p = u24(base);
    p.extend([7, 0, 4, 0, 0, 0xc1, 0, 0, 0]);
    p.extend(u24(loco));
    p.push(4);
    (5, p)
}

fn named(loco: u32, number: &str) -> (i64, Vec<u8>) {
    let mut hs = b"$HS,\x03".to_vec();
    hs.extend(u24(loco));
    let a = format!("l.xx.xx+{number}");
    hs.extend([3, a.len() as u8]);
    hs.extend(a.bytes());
    hs.extend([3, 3, 0, 0]);
    let mut p = [u24(loco), u24(BASE)].concat();
    p.extend([0x10, 0, hs.len() as u8 + 12]);
    p.extend([u24(loco), u24(BASE)].concat());
    p.extend([0, 0x10, 0xaa, 0xbb, 0, hs.len() as u8]);
    p.extend(hs);
    (0x70, p)
}

fn signals(wiu: u64, codes: &[u8]) -> (i64, Vec<u8>) {
    let mut p = wiu.to_be_bytes()[3..].to_vec();
    p.extend([0x82, 7, 1]);
    p.extend(unhex(&super::tests::status(&[], codes)));
    (0x34, p)
}

fn put(d: &mut Db, ts: i64, (ty, payload): (i64, Vec<u8>), live: bool) {
    let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
    let msg = json!({"schema": 1, "type": "itc_packet", "channel_hz": 220712500, "mode": "FR",
        "link_type": ty, "len": payload.len() + 2, "payload": hex, "fields": parse_fields(ty, &payload)});
    d.insert_itc_packet_model(ts, ts, &msg, live, GAP, &mut Vec::new())
        .unwrap();
}

/// 20 days of packets, applied as they arrived, without the raw ones that are deleted after 7 days.
fn hub() -> Db {
    hub_until(20)
}

fn hub_until(days: i64) -> Db {
    let mut d = super::tests::db();
    let mut all: Vec<(i64, (i64, Vec<u8>))> = Vec::new();
    for day in 0..days {
        let t = T0 + day * DAY + DAY / 2;
        for k in -10..=20 {
            // a handover in the middle
            let base = if k < 3 { BASE } else { BASE2 };
            all.push((t + k * MIN + 7, cntl(base, DAILY)));
            all.push((t + k * MIN + 9, signals(WAYSIDE, &[3, 3])));
        }
        all.push((t - 5 * MIN, named(DAILY, "1001")));
        all.push((t + 5 * MIN, named(DAILY, "1001")));
        // the signal drops as the train passes, sent again and again, and clears
        for s in 0..20 {
            all.push((t + 5 * MIN + 100 + s * 4_000, signals(WAYSIDE, &[3, 15])));
        }
        all.push((t + 12 * MIN + 100, signals(WAYSIDE, &[3, 8])));
        if day < 3 {
            all.push((t, signals(GONE, &[14, 3])));
        }
    }
    for k in 0..35 * 12 {
        all.push((CUT - 30 * 60 * MIN + k * 5 * MIN + 1, cntl(BASE, LONG)));
    }
    all.push((CUT - 29 * 60 * MIN, named(LONG, "1002")));
    for k in 0..10 {
        all.push((CUT - (12 - k) * MIN + 3, cntl(BASE, SOON)));
        all.push((CUT + (9 + k) * MIN + 3, cntl(BASE, SOON)));
    }
    // two CNTL without a radio teach the second base (from the start, as after a rebuild)
    for k in 0..2 {
        let p = [u24(BASE2), vec![6, 0, 0, 0, 0, 0xc0, 0, 0, 0]].concat();
        all.push((T0 + k, (5, p)));
    }
    all.push((T0 + DAY, signals(EDGE, &[3, 3])));
    for s in 0..25 {
        all.push((CUT - 40_000 + s * 4_000, signals(EDGE, &[15, 3])));
    }
    all.retain(|p| p.0 < T0 + days * DAY);
    all.sort_by_key(|p| p.0);
    for (ts, p) in all {
        put(&mut d, ts, p, true);
    }
    d
}

fn rows(d: &Db, sql: &str) -> Vec<String> {
    let mut st = d.conn.prepare(sql).unwrap();
    let n = st.column_count();
    let r = st
        .query_map([], |r| {
            Ok((0..n)
                .map(|i| format!("{:?}", r.get::<_, rusqlite::types::Value>(i).unwrap()))
                .collect::<Vec<_>>()
                .join(" "))
        })
        .unwrap();
    r.collect::<rusqlite::Result<_>>().unwrap()
}

/// Everything the model made, without the ids of the visits.
fn all(d: &Db) -> Vec<(&'static str, Vec<String>)> {
    vec![
        (
            "visits",
            rows(
                d,
                "SELECT radio_id, start_ms, end_ms, sightings, base_id, cand_base, cand_n, cand_ms
                 FROM itc_visits ORDER BY radio_id, start_ms",
            ),
        ),
        (
            "handovers",
            rows(
                d,
                "SELECT radio_id, b.* FROM (SELECT visit_id AS v, seq, base_id, start_ms, end_ms, sightings, via
                   FROM itc_visit_bases) b JOIN itc_visits x ON x.id = b.v ORDER BY radio_id, b.start_ms, seq",
            )
            .iter()
            // (the second value is the visit's id)
            .map(|r| {
                let mut f: Vec<&str> = r.split(' ').collect();
                f.remove(1);
                f.join(" ")
            })
            .collect(),
        ),
        (
            "sightings",
            rows(d, "SELECT * FROM itc_sightings ORDER BY radio_id, first_ms, base_id, link_type"),
        ),
        ("locos", rows(d, "SELECT * FROM itc_locos ORDER BY id")),
        ("waysides", rows(d, "SELECT * FROM itc_waysides ORDER BY wiu")),
        (
            "changes",
            rows(
                d,
                "SELECT wiu, ts_ms, packet_id, link_type, status, devices, changed, prev_ms, burst_n, burst_ms
                 FROM itc_wayside_changes ORDER BY wiu, ts_ms",
            ),
        ),
        ("bases", rows(d, "SELECT * FROM itc_known_bases WHERE n > 1 ORDER BY radio_id")),
    ]
}

fn same(got: &Db, want: &[(&'static str, Vec<String>)], what: &str) {
    let mut bad = Vec::new();
    for ((name, w), (_, g)) in want.iter().zip(all(got)) {
        if *w != g {
            let lost = w.iter().filter(|x| !g.contains(x)).count();
            let new = g.iter().filter(|x| !w.contains(x));
            bad.push(format!(
                "{name}: {} rows before, {} after, {lost} lost or changed, new: {:#?}",
                w.len(),
                g.len(),
                new.take(3).collect::<Vec<_>>()
            ));
        }
    }
    assert!(bad.is_empty(), "{what}: {}", bad.join("\n"));
}

/// The visits by id: (radio, start).
fn ids(d: &Db) -> std::collections::BTreeMap<i64, (String, i64)> {
    d.itc_visits(None, None, None, 1, 10_000)
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["id"].as_i64().unwrap(),
                (
                    v["radio_id"].as_str().unwrap().to_owned(),
                    v["start_ms"].as_i64().unwrap(),
                ),
            )
        })
        .collect()
}

/// The hub starts with a model of another version.
fn new_version(d: &mut Db) -> i64 {
    d.conn
        .execute(
            "UPDATE itc_model SET value = value - 1 WHERE key = 'version'",
            [],
        )
        .unwrap();
    d.itc_model_prepare().unwrap()
}

/// Read stored packets, `limit` at a time, at most `steps` times.
fn read(d: &mut Db, mut cur: i64, limit: i64, steps: usize) {
    for _ in 0..steps {
        let (c, n) = d.itc_model_catch_up(cur, limit, GAP).unwrap();
        cur = c;
        if n == 0 {
            return;
        }
    }
}

fn rebuild(d: &mut Db) {
    let cur = new_version(d);
    read(d, cur, 500, usize::MAX);
}

#[test]
fn nothing_is_lost_when_raw_packets_are_gone() {
    let mut d = hub();
    d.prune_itc(T0 - 70 * DAY, CUT).unwrap();
    let (want, old) = (all(&d), ids(&d));
    assert_eq!(want[0].1.len(), 20 + 1 + 2);
    rebuild(&mut d);
    same(&d, &want, "one new version");
    let new = ids(&d);
    let top = *old.keys().max().unwrap();
    for (id, v) in &old {
        // the visits from before the first stored packet, and those that cross that time, keep their id
        assert_eq!(v.1 < CUT, new.get(id) == Some(v), "{id} {v:?}");
    }
    // the others get an id that no visit had
    assert!(new.iter().all(|(id, v)| v.1 < CUT || *id > top));
    // and again, also with fewer packets left each time
    rebuild(&mut d);
    same(&d, &want, "a second one");
    for day in 14..20 {
        d.prune_itc(T0 - 70 * DAY, T0 + day * DAY + DAY / 2)
            .unwrap();
        rebuild(&mut d);
        same(&d, &want, "and so on");
    }
}

#[test]
fn nothing_is_lost_with_every_or_no_raw_packet() {
    // all packets are still there
    let mut d = hub();
    let want = all(&d);
    rebuild(&mut d);
    same(&d, &want, "all packets");
    // a young hub: no visits from before the packets
    let mut d = hub_until(2);
    d.prune_itc(0, 0).unwrap();
    let want = all(&d);
    rebuild(&mut d);
    same(&d, &want, "two days");
    // no CNTL, QSTAT or ACK packet is left, and then no packet at all
    let mut d = hub();
    let want = all(&d);
    for cutoff in [0, T0 + 30 * DAY] {
        d.prune_itc(cutoff, T0 + 30 * DAY).unwrap();
        rebuild(&mut d);
        same(&d, &want, "no raw packets");
    }
    // the history has an end too, in the middle of a visit
    for (cutoff, raw) in [(T0 + 5 * DAY + DAY / 2, CUT), (CUT, CUT)] {
        let mut d = hub();
        d.prune_itc(cutoff, raw).unwrap();
        d.prune_itc_model(cutoff).unwrap();
        let want = all(&d);
        rebuild(&mut d);
        same(&d, &want, "the history has an end");
    }
    // a hub that never heard ITC
    let mut d = super::tests::db();
    rebuild(&mut d);
    assert!(all(&d).iter().all(|t| t.1.is_empty()));
}

#[test]
fn a_rebuild_that_stops_goes_on_or_starts_again() {
    let mut d = hub();
    d.prune_itc(T0 - 70 * DAY, CUT).unwrap();
    let want = all(&d);
    for steps in [0, 1, 9, 40, 90] {
        // the hub stops in the middle, and starts again with the same version ...
        let cur = new_version(&mut d);
        read(&mut d, cur, 13, steps);
        let cur = d.itc_model_prepare().unwrap();
        read(&mut d, cur, 500, usize::MAX);
        same(&d, &want, "same version");
        // ... or with the next one
        let cur = new_version(&mut d);
        read(&mut d, cur, 13, steps);
        rebuild(&mut d);
        same(&d, &want, "next version");
    }
}

#[test]
fn packets_that_arrive_during_a_rebuild_count_once() {
    let end = T0 + 20 * DAY;
    let later = |d: &mut Db, live: bool, i: i64| {
        put(d, end + i * MIN, cntl(BASE, DAILY), live);
        put(d, end + i * MIN + 1, named(DAILY, "1001"), live);
        put(d, end + i * MIN + 2, signals(WAYSIDE, &[3, 8]), live);
    };
    let fill = || {
        let mut d = hub();
        d.prune_itc(T0 - 70 * DAY, CUT).unwrap();
        d
    };
    let mut d = fill();
    (0..20).for_each(|i| later(&mut d, true, i));
    let want = all(&d);

    for again in [false, true] {
        let mut d = fill();
        let mut cur = new_version(&mut d);
        for i in 0..20 {
            read(&mut d, cur, 13, 1);
            cur = d.itc_model_prepare().unwrap();
            later(&mut d, false, i);
            if again && i == 10 {
                cur = new_version(&mut d);
            }
        }
        read(&mut d, cur, 500, usize::MAX);
        same(&d, &want, "during the rebuild");
    }
}

/// The train records point to the visits by id. After a new ITC model they are made again from
/// the time where the ids changed, and no train is there twice.
#[test]
fn the_train_records_follow_the_new_visits() {
    let mut d = hub();
    d.prune_itc(T0 - 70 * DAY, CUT).unwrap();
    // two trains with a rear device: long before the cut, and one just before it
    for t in [T0 + 5 * DAY, CUT - 25 * 60 * MIN, CUT + 3 * DAY] {
        for i in 0..5 {
            let m = json!({"schema": 1, "type": "eot", "station": "test",
                           "eot": {"unit_addr": 7, "pressure_psig": 80, "motion": true}});
            d.insert(t + i * MIN, m).unwrap();
        }
    }
    let db = Mutex::new(d);
    let now = T0 + 20 * DAY;
    // as at the start of the hub
    let start = |db: &Mutex<Db>| {
        if !db.lock().unwrap().train_model_current().unwrap() {
            crate::train_model::rebuild_all(db, now, T0 - 70 * DAY, 900_000, None, None).unwrap();
        }
        assert!(db.lock().unwrap().train_model_current().unwrap());
    };
    // (id, start, kind, radios) of each record; every visit must exist, and be in one record only
    let trains = |db: &Mutex<Db>| {
        let d = db.lock().unwrap();
        let visits = ids(&d);
        let mut seen = std::collections::BTreeSet::new();
        let mut out: Vec<(i64, i64, String)> = Vec::new();
        for r in d.train_records(0, 1000).unwrap() {
            let mut what = r["span"].to_string();
            for p in r["parts"].as_array().unwrap() {
                let p = p.as_str().unwrap();
                assert!(seen.insert(p.to_owned()), "{p} is in two records");
                match p.strip_prefix("visit:") {
                    Some(v) => {
                        let v = visits.get(&v.parse().unwrap());
                        let v = v.unwrap_or_else(|| panic!("{p} does not exist"));
                        what += &format!(" {v:?}");
                    }
                    None => what += &format!(" {p}"),
                }
            }
            out.push((
                r["anchor_ms"].as_i64().unwrap(),
                r["id"].as_i64().unwrap(),
                what,
            ));
        }
        out.sort();
        out
    };
    start(&db);
    let before = trains(&db);
    assert!(before.len() >= 20 + 1 + 3, "{before:#?}");
    for _ in 0..2 {
        rebuild(&mut db.lock().unwrap());
        start(&db);
        let after = trains(&db);
        let bare = |t: &[(i64, i64, String)]| -> Vec<(i64, String)> {
            t.iter().map(|x| (x.0, x.2.clone())).collect()
        };
        assert_eq!(bare(&after), bare(&before));
        // the older records are not touched
        let old = |t: &[(i64, i64, String)]| -> Vec<(i64, i64, String)> {
            t.iter().filter(|x| x.0 < CUT - 3 * DAY).cloned().collect()
        };
        assert!(old(&before).len() >= 11);
        assert_eq!(old(&after), old(&before));
    }
}
