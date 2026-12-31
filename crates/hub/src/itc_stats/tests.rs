use super::*;

const T0: i64 = 1_700_000_400_000; // on a 10-minute boundary
const MIN: i64 = 60_000;
const CH_A: i64 = 220_712_500;
const CH_B: i64 = 220_437_500;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// An `itc_packet` message with a real payload: the hub parses the fields again from it when
/// it reads a stored packet, so the fields here are what fredd would send.
fn pkt(ts: i64, hz: i64, link_type: i64, payload: &[u8]) -> Value {
    let f = fredhub_core::itc::link::parse(link_type as u8, payload);
    let t = chrono::DateTime::from_timestamp_millis(ts)
        .unwrap()
        .to_rfc3339();
    json!({"schema": 1, "type": "itc_packet", "time": t, "channel_hz": hz, "mode": "FR",
           "link_type": link_type, "len": payload.len() + 2, "payload": hex(payload),
           "fields": serde_json::to_value(&f).unwrap()})
}

// made-up base 48f001 and locomotive radio 49f0a1, documented layouts
fn cntl() -> Vec<u8> {
    vec![
        0x48, 0xf0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49, 0xf0, 0xa1, 0, 0, 0,
    ]
}

fn beacon() -> Vec<u8> {
    let mut p = vec![0x88, 0x48, 0xf0, 0x01];
    p.extend(24_000_000i32.to_be_bytes()); // 40.0
    p.extend((-72_000_000i32).to_be_bytes()); // -120.0
    p.extend([0x66, 0x01, 0x05, 0x30, 1, 2, 3, 4, 5, 6, 0xaa, 0xbb]);
    p
}

fn timing(seq: u8) -> Vec<u8> {
    vec![0x48, 0xf0, 0x01, seq, 0x12, 7, 0x66, 0x34]
}

fn wayside() -> Vec<u8> {
    let a: u64 = 780_299_910_003;
    let mut p = a.to_be_bytes()[3..].to_vec();
    p.extend([0x82, 0x07, 0x4f, 0x7d, 0xef, 0x00]);
    p
}

/// (ts, channel, type, payload) of the fixture: two buckets of traffic and one empty between.
fn fixture() -> Vec<(i64, i64, i64, Vec<u8>)> {
    vec![
        (T0 + MIN, CH_A, 5, cntl()),
        (T0 + 2 * MIN, CH_A, 5, cntl()),
        (T0 + 3 * MIN, CH_A, 2, beacon()),
        (T0 + 4 * MIN, CH_A, 7, timing(1)),
        (T0 + 5 * MIN, CH_B, 0x34, wayside()),
        (T0 + 21 * MIN, CH_B, 0x33, wayside()),
        (T0 + 22 * MIN, CH_A, 5, cntl()),
        (T0 + 23 * MIN, CH_A, 7, timing(2)),
    ]
}

fn store(d: &mut Db, rows: &[(i64, i64, i64, Vec<u8>)]) {
    for (ts, hz, lt, p) in rows {
        d.insert_itc_packet(*ts, *ts, &pkt(*ts, *hz, *lt, p))
            .unwrap();
    }
}

const NOW: i64 = T0 + 25 * MIN;

fn stats(d: &Db) -> Value {
    d.itc_stats(NOW, 1, Some((40.1, -120.0)), 600_000).unwrap()
}

#[test]
fn base_of_each_packet_kind() {
    let d = crate::itc::tests::db();
    let base = |lt: i64, p: &[u8]| packet_base(&d.conn, &pkt(T0, CH_A, lt, p)["fields"]);
    assert_eq!(base(5, &cntl()).as_deref(), Some("48f001"));
    assert_eq!(base(2, &beacon()).as_deref(), Some("48f001"));
    assert_eq!(base(7, &timing(1)).as_deref(), Some("48f001"));
    assert_eq!(base(0x34, &wayside()), None);
}

#[test]
fn buckets_from_a_fixture() {
    let mut d = crate::itc::tests::db();
    store(&mut d, &fixture());
    let v = stats(&d);
    assert_eq!(v["packets"], 8);
    assert_eq!(v["since_ms"], T0 - 40 * MIN);
    // 10-minute buckets from the one holding now - 1 h, empty ones included
    let s = v["series"].as_array().unwrap();
    assert_eq!(s.len(), 7);
    let at = |ms: i64| s.iter().find(|b| b["ms"] == ms).unwrap();
    assert_eq!(
        at(T0)["by_type"],
        json!({"0x02": 1, "0x05": 2, "0x07": 1, "0x34": 1})
    );
    assert_eq!(at(T0)["packets"], 5);
    assert_eq!(at(T0 + 10 * MIN)["packets"], 0);
    assert_eq!(
        at(T0 + 20 * MIN)["by_type"],
        json!({"0x05": 1, "0x07": 1, "0x33": 1})
    );
    // link types with names and shares
    let lt = v["link_types"].as_array().unwrap();
    let cn = lt.iter().find(|t| t["type"] == 5).unwrap();
    assert_eq!(
        (cn["name"].as_str(), cn["packets"].as_i64()),
        (Some("cntl"), Some(3))
    );
    assert_eq!(cn["share"], 0.375);
    assert_eq!(cn["last_ms"], T0 + 22 * MIN);
    // channels: packets, bases heard, last heard, a value per bucket
    let ch = |hz: i64| {
        v["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["freq_hz"] == hz)
            .unwrap()
            .clone()
    };
    assert_eq!(ch(CH_A)["packets"], 6);
    assert_eq!(ch(CH_A)["bases"], json!(["48f001"]));
    assert_eq!(ch(CH_A)["last_ms"], T0 + 23 * MIN);
    assert_eq!(ch(CH_A)["series"], json!([0, 0, 0, 0, 4, 0, 2]));
    assert_eq!(ch(CH_B)["bases"], json!([]));
    assert_eq!(ch(CH_B)["packets"], 2);
    // the base: its link types, the newest base timing and beacon fields
    let b = &v["bases"][0];
    assert_eq!(b["base_id"], "48f001");
    assert_eq!(b["packets"], 6);
    assert_eq!(b["beacons"], 1);
    assert_eq!(b["last_ms"], T0 + 23 * MIN);
    let types: Vec<&str> = b["types"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["beacon", "cntl", "base_timing"]);
    assert_eq!(b["base_timing"]["ms"], T0 + 23 * MIN);
    assert_eq!(b["base_timing"]["fields"]["seq"]["v"], 2);
    assert_eq!(b["base_timing"]["fields"]["offset_ms"]["v"], 28);
    assert_eq!(b["base_timing"]["fields"]["local_channel"]["v"], 0x66);
    assert_eq!(b["beacon"]["last"]["fields"]["lat"]["v"], 40.0);
    assert_eq!(
        b["beacon"]["last"]["fields"]["channels"]["v"],
        json!([1, 2, 3, 4, 5, 6])
    );
    // 0.1 degree of latitude
    assert_eq!(b["distance_mi"], 6.9);
    // no station: no distance
    let v = d.itc_stats(NOW, 1, None, 600_000).unwrap();
    assert!(v["bases"][0]["distance_mi"].is_null());
}

#[test]
fn hours_are_clamped() {
    let d = crate::itc::tests::db();
    assert_eq!(d.itc_stats(NOW, 0, None, 1).unwrap()["hours"], 1);
    assert_eq!(
        d.itc_stats(NOW, 10_000, None, 1).unwrap()["hours"],
        MAX_HOURS
    );
}

fn tmp(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("fredhub-stats-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("hub.sqlite").to_string_lossy().into_owned()
}

#[test]
fn channel_stats_kept_across_a_restart() {
    let path = tmp("restart");
    let before = {
        let mut d = Db::open(&path, 120_000).unwrap();
        d.itc_model_prepare().unwrap();
        store(&mut d, &fixture());
        stats(&d)
    };
    // a new process: the buckets are read back, nothing counted twice
    let mut d = Db::open(&path, 120_000).unwrap();
    let cur = d.itc_stats_prepare().unwrap();
    assert_eq!(d.itc_stats_catch_up(cur, 1000, 0).unwrap().1, 0);
    assert_eq!(stats(&d), before);
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}

#[test]
fn counted_from_stored_packets_once() {
    let path = tmp("catchup");
    let live = {
        let mut d = Db::open(&path, 120_000).unwrap();
        store(&mut d, &fixture());
        stats(&d)
    };
    // as a database that 0.18.0 wrote: packets but no buckets and no cursor
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "DELETE FROM itc_stat_buckets; DELETE FROM itc_model WHERE key = 'stats_cursor';",
        )
        .unwrap();
    }
    let mut d = Db::open(&path, 120_000).unwrap();
    let mut cur = d.itc_stats_prepare().unwrap();
    assert_eq!(cur, 0);
    // a live packet stored before the catch-up is done waits for it (counted once)
    let extra = (T0 + 24 * MIN, CH_A, 5, cntl());
    store(&mut d, std::slice::from_ref(&extra));
    assert_eq!(stats(&d)["packets"], 0);
    let mut reads = 0;
    while let (c, 1..) = d.itc_stats_catch_up(cur, 3, 0).unwrap() {
        cur = c;
        reads += 1;
    }
    assert_eq!(reads, 3);
    let v = stats(&d);
    assert_eq!(v["packets"], 9);
    // after the catch-up, new packets are counted as they are stored
    store(&mut d, &[(T0 + 24 * MIN + 1, CH_A, 5, cntl())]);
    let v2 = stats(&d);
    assert_eq!(v2["packets"], 10);
    // and the series is the live one plus the two CNTL packets
    let mut want = live["series"].clone();
    want[6]["packets"] = json!(5);
    want[6]["by_type"]["0x05"] = json!(3);
    assert_eq!(v2["series"], want);
    // packets older than the catch-up's start are skipped
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch(
        "DELETE FROM itc_stat_buckets; UPDATE itc_model SET value = 0 WHERE key = 'stats_cursor';",
    )
    .unwrap();
    drop(c);
    assert_eq!(d.itc_stats_catch_up(0, 100, T0 + 20 * MIN).unwrap().1, 10);
    assert_eq!(stats(&d)["packets"], 5);
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}

fn rx_msg(packets: i64, crc: i64, floor: f64, duty: f64) -> Value {
    json!({"schema": 1, "type": "stats", "uptime_s": 60, "itc_packets": packets, "itc_crc_fail": crc,
           "itc_offset_hz": 38.5, "itc_offset_beacons": 64, "itc_gate_duty": duty,
           "itc_channels": [{"freq_hz": CH_A, "packets": packets, "crc_fail": crc, "floor_dbfs": floor,
                              "gate_opens": 3, "duty": duty}]})
}

#[test]
fn receiver_counters_per_bucket() {
    let mut d = crate::itc::tests::db();
    d.itc_rx_stats("s1", T0 + MIN, &rx_msg(100, 10, -60.0, 0.4))
        .unwrap();
    d.itc_rx_stats("s1", T0 + 2 * MIN, &rx_msg(150, 12, -62.0, 0.2))
        .unwrap();
    // fredd restarted: the counters start again
    d.itc_rx_stats("s1", T0 + 3 * MIN, &rx_msg(20, 1, -61.0, 0.3))
        .unwrap();
    let v = stats(&d);
    let ch = &v["channels"][0];
    assert_eq!(ch["freq_hz"], CH_A);
    assert_eq!(ch["packets"], 0); // no stored packets
    let rx = &ch["rx"];
    assert_eq!(rx["packets"], 170);
    assert_eq!(rx["crc_fail"], 13);
    assert_eq!(rx["floor_dbfs"], -61.0);
    assert_eq!(rx["duty"], 0.3);
    assert_eq!(rx["crc_fail_share"], 0.071);
    let r = &v["receiver"][0];
    assert_eq!(
        (r["station"].as_str(), r["ms"].as_i64()),
        (Some("s1"), Some(T0 + 3 * MIN))
    );
    assert_eq!(r["offset_hz"], 38.5);
    // a message without ITC channels changes nothing
    d.itc_rx_stats("s1", T0 + 4 * MIN, &json!({"uptime_s": 1}))
        .unwrap();
    assert_eq!(stats(&d)["receiver"][0]["ms"], T0 + 3 * MIN);
}

#[test]
fn buckets_are_pruned_after_eight_days() {
    let mut d = crate::itc::tests::db();
    store(&mut d, &fixture());
    d.itc_rx_stats("s1", T0, &rx_msg(1, 0, -60.0, 0.1)).unwrap();
    assert_eq!(d.prune_itc_stats(T0 + KEEP_MS).unwrap(), 0);
    assert_eq!(d.prune_itc_stats(T0 + KEEP_MS + BUCKET_MS + 1).unwrap(), 5);
}

/// The read-only connection reads while the main connection holds a write transaction open
/// (a train model update), and sees the last committed state.
#[test]
fn reader_is_not_blocked_by_an_open_write() {
    let path = tmp("reader");
    let mut d = Db::open(&path, 120_000).unwrap();
    d.itc_model_prepare().unwrap();
    store(&mut d, &fixture()[..5]);
    let r = Db::open_reader(&path, 120_000).unwrap().unwrap();
    let tx = d.conn.transaction().unwrap();
    tx.execute("DELETE FROM itc_stat_buckets", []).unwrap();
    let t = std::time::Instant::now();
    let v = stats(&r);
    assert!(
        t.elapsed() < std::time::Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(v["packets"], 5);
    tx.commit().unwrap();
    assert_eq!(stats(&r)["packets"], 0);
    // a reader cannot write
    assert!(r.conn.execute("DELETE FROM itc_stat_buckets", []).is_err());
    assert!(Db::open_reader(":memory:", 1).unwrap().is_none());
    let _ = std::fs::remove_dir_all(std::path::Path::new(&path).parent().unwrap());
}

/// A message without its parsed fields (as /api/itc/packets rows with `fields` dropped) is
/// counted with the base read from its payload.
#[test]
fn base_from_the_payload_when_fields_are_missing() {
    let mut d = crate::itc::tests::db();
    let mut m = pkt(T0 + MIN, CH_A, 5, &cntl());
    m.as_object_mut().unwrap().remove("fields");
    d.insert_itc_packet(T0 + MIN, T0 + MIN, &m).unwrap();
    assert_eq!(stats(&d)["bases"][0]["base_id"], "48f001");
}

#[test]
fn a_beacon_with_tag_8a_is_the_newest_beacon_of_its_base() {
    let mut d = crate::itc::tests::db();
    let mut tag_8a = beacon();
    tag_8a[0] = 0x8a;
    store(
        &mut d,
        &[
            (T0 + 3 * MIN, CH_A, 2, beacon()),
            (T0 + 4 * MIN, CH_A, 2, tag_8a),
        ],
    );
    let s = stats(&d);
    let b = &s["bases"][0];
    assert_eq!(b["beacon"]["last"]["ms"], T0 + 4 * MIN);
    assert_eq!(b["beacon"]["last"]["fields"]["lat"]["v"], 40.0);
}
