use super::*;
use crate::tests::{file_state, state};

/// A hub that receives, and a socket that sends to it.
struct Hub {
    st: St,
    threads: Threads,
    out: UdpSocket,
    dir: std::path::PathBuf,
}

fn hub(name: &str, change: impl FnOnce(&mut crate::AppState)) -> Hub {
    let (dir, st) = file_state(name);
    let mut st = Arc::into_inner(st).unwrap();
    st.live = tokio::sync::broadcast::channel(4096).0;
    st.packets = tokio::sync::broadcast::channel(4096).0;
    change(&mut st);
    let st = Arc::new(st);
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let out = UdpSocket::bind("127.0.0.1:0").unwrap();
    out.connect(sock.local_addr().unwrap()).unwrap();
    let threads = start(sock, &st).unwrap();
    Hub {
        st,
        threads,
        out,
        dir,
    }
}

impl Hub {
    fn send(&self, m: &Value) {
        self.out.send(m.to_string().as_bytes()).unwrap();
    }

    /// Stop as the hub does; the state for the checks.
    fn stop(self) -> St {
        self.threads
            .stop(&self.st.inbox, Instant::now() + Duration::from_secs(20));
        let _ = std::fs::remove_dir_all(&self.dir);
        self.st
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn eot(unit: usize) -> Value {
    json!({"schema": 1, "type": "eot", "station": "my-station",
           "eot": {"unit_addr": unit, "pressure_psig": 80, "motion": true}})
}

fn dpu(seq: usize) -> Value {
    json!({"schema": 1, "type": "dpu", "freq_hz": 457_925_000, "n": seq,
           "dpu": {"role": "lead", "kind": "poll", "addr": "0102", "train_key": "55"}})
}

/// A QSTAT packet of a made-up base and locomotive radio: the first one starts a visit.
fn qstat(radio: usize) -> Value {
    json!({"schema": 1, "type": "itc_packet", "time": chrono::Utc::now().to_rfc3339(),
        "channel_hz": 220_137_500, "mode": "HR", "link_type": 1, "len": 11, "station": "my-station",
        "payload": "00", "fields": {"kind": "qstat", "radios": {"c": "confirmed", "v": [
            {"id": "48f001", "kind": "base", "offset": 0},
            {"id": format!("49{radio:04x}"), "kind": "locomotive", "railroad": "up", "offset": 3}]}}})
}

fn count(st: &St, table: &str) -> i64 {
    let db = st.db.lock().unwrap();
    db.conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

/// While another thread has the database, messages keep the time at which they came, and none is
/// lost: many more than the buffer of the system holds.
#[test]
fn a_busy_database_delays_and_loses_nothing() {
    let h = hub("busy", |_| {});
    let held = h.st.db.lock().unwrap();
    let t0 = now();
    let mut big = eot(7);
    big["pad"] = json!("x".repeat(1_000));
    for i in 0..3_000 {
        h.send(&big);
        if i % 10 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let t1 = now();
    while h.st.inbox.counts().0 < 2_999 {
        assert!(now() - t1 < 5_000, "{:?}", h.st.inbox.counts());
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(1_500));
    drop(held);
    let st = h.stop();
    assert_eq!(count(&st, "frames"), 3_000);
    assert_eq!(st.received.load(Ordering::Relaxed), 3_000);
    let (first, last): (i64, i64) = st
        .db
        .lock()
        .unwrap()
        .conn
        .query_row("SELECT MIN(ts_ms), MAX(ts_ms) FROM frames", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert!(
        first >= t0 && last <= t1 + 500,
        "{} {}",
        first - t0,
        last - t1
    );
}

/// Messages of all kinds are stored and shown in the order in which they came.
#[test]
fn all_kinds_keep_their_order() {
    let h = hub("order", |_| {});
    let mut live = h.st.live.subscribe();
    let mut want = Vec::new();
    for i in 0..300 {
        // runs of ITC packets of different lengths, with the others in between
        let (m, kind) = match i % 7 {
            0 => (eot(1_000 + i), "frame"),
            3 if i % 2 == 0 => (dpu(i), "dpu"),
            5 => (
                json!({"schema": 1, "type": "stats", "station": format!("s{i}"), "uptime_s": i}),
                "decoder",
            ),
            _ => (qstat(i), "loco"),
        };
        want.push(format!("{kind} {i}"));
        h.send(&m);
        if i % 10 == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let st = h.stop();
    let mut got = Vec::new();
    while let Ok(t) = live.try_recv() {
        let v: Value = serde_json::from_str(&t).unwrap();
        let kind = v["kind"].as_str().unwrap_or("frame").to_owned();
        let i = match kind.as_str() {
            "frame" => v["unit_addr"].as_i64().unwrap() - 1_000,
            "dpu" => v["msg"]["n"].as_i64().unwrap(),
            "decoder" => v["stats"]["uptime_s"].as_i64().unwrap(),
            _ => i64::from_str_radix(&v["radio_id"].as_str().unwrap()[2..], 16).unwrap(),
        };
        got.push(format!("{kind} {i}"));
    }
    assert_eq!(got, want);
    // stored in the same order: the visits, with the ids of their packets, by time
    let db = st.db.lock().unwrap();
    let ordered: bool = db
        .conn
        .query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM itc_sightings a JOIN itc_sightings b
               ON a.packet_id < b.packet_id AND a.radio_id > b.radio_id)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(ordered);
}

/// ITC packets wait for others, up to about a second; the other kinds do not wait, and what came
/// before them is shown first.
#[test]
fn only_itc_packets_wait() {
    let h = hub("wait", |_| {});
    let mut live = h.st.live.subscribe();
    let mut next = |most: u64| -> (String, Duration) {
        let t = Instant::now();
        loop {
            if let Ok(m) = live.try_recv() {
                let v: Value = serde_json::from_str(&m).unwrap();
                return (v["kind"].as_str().unwrap_or("frame").into(), t.elapsed());
            }
            assert!(t.elapsed() < Duration::from_millis(most), "nothing came");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    h.send(&eot(1));
    assert_eq!(next(500).0, "frame");
    h.send(&qstat(1));
    h.send(&qstat(2));
    let (kind, t) = next(3_000);
    assert_eq!(kind, "loco");
    assert!(t > Duration::from_millis(700), "{t:?}");
    assert_eq!(next(100).0, "loco");
    h.send(&qstat(3));
    h.send(&dpu(1));
    assert_eq!(next(500).0, "loco");
    assert_eq!(next(100).0, "dpu");
    h.stop();
}

#[test]
fn a_full_inbox_is_counted() {
    let h = hub("full", |st| st.inbox = Inbox::new(50, MAX_BYTES));
    let held = h.st.db.lock().unwrap();
    for i in 0..80 {
        h.send(&eot(i));
        std::thread::sleep(Duration::from_millis(1));
    }
    let t = Instant::now();
    while h.st.inbox.counts().1 < 29 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    // the writer has taken one out and waits with it
    assert_eq!(h.st.inbox.counts(), (50, 29));
    drop(held);
    let st = h.stop();
    assert_eq!(count(&st, "frames"), 51);
    // by size
    let i = Inbox::new(10, 100);
    let d = |n: usize| Item::Datagram {
        rx_ms: 0,
        data: vec![0; n].into(),
    };
    assert!(i.push(d(60)) && !i.push(d(60)) && i.push(d(40)));
    assert!(matches!(i.pop(None), Next::Item(_)));
    assert!(i.push(d(60)));
    i.close();
    assert!(!i.push(d(1)));
    assert_eq!(i.counts(), (2, 2));
}

/// A stop stores what waits: in the inbox, and ITC packets that wait for others.
#[test]
fn a_stop_stores_what_waits() {
    let h = hub("stop", |_| {});
    let s = h.st.clone();
    let held = s.db.lock().unwrap();
    for i in 0..500 {
        h.send(&if i % 5 == 0 { eot(i) } else { qstat(i) });
        if i % 10 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let free = std::thread::scope(|t| {
        let stop = t.spawn(|| h.stop());
        std::thread::sleep(Duration::from_millis(400));
        assert!(!stop.is_finished());
        drop(held);
        stop.join().unwrap()
    });
    assert!(Arc::ptr_eq(&s, &free));
    assert_eq!(count(&s, "frames"), 100);
    assert_eq!(count(&s, "itc_packets"), 400);
}

/// The database refuses one packet: the others of the same commit are stored and shown.
#[test]
fn one_refused_packet_does_not_take_the_others() {
    let st = state("");
    let mut live = st.live.subscribe();
    let sql = "CREATE TEMP TRIGGER t BEFORE INSERT ON main.itc_packets WHEN NEW.len = 99
               BEGIN SELECT RAISE(ABORT, 'refused'); END";
    st.db.lock().unwrap().conn.execute_batch(sql).unwrap();
    let mut items = Vec::new();
    let mut answers = Vec::new();
    for i in 0..5 {
        let mut m = qstat(i);
        if i == 2 {
            m["len"] = json!(99);
        }
        let (stored, done) = tokio::sync::oneshot::channel();
        answers.push(done);
        items.push(ItcItem {
            rx_ms: now(),
            msg: ItcMessage::Packet(m),
            stored: Some(stored),
        });
    }
    crate::store_itc(&st, &mut items);
    let ok: Vec<bool> = answers.iter_mut().map(|a| a.try_recv().unwrap()).collect();
    assert_eq!(ok, [true, true, false, true, true]);
    assert_eq!(count(&st, "itc_packets"), 4);
    assert_eq!(count(&st, "itc_visits"), 4);
    assert_eq!(std::iter::from_fn(|| live.try_recv().ok()).count(), 4);
    assert_eq!(st.received.load(Ordering::Relaxed), 4);
}

/// A message with a `raw` of the wrong type is refused before it is stored, and the messages with it
/// are kept: in the same datagram, and the ITC packets that wait. One that an older version stored
/// does not stop the train updates, which read through their own connection.
#[test]
fn a_bad_raw_field_stops_nothing() {
    use crate::train_model::{rebuild_all, update, Update};
    let h = hub("bad-raw", |_| ());
    assert!(h.st.model_reader.is_some());
    let raw = |unit: usize, raw: Value| {
        let mut m = eot(unit);
        m["raw"] = raw;
        m
    };
    h.st.db
        .lock()
        .unwrap()
        .insert(now(), raw(9, json!(12)))
        .unwrap();
    h.send(&qstat(1));
    let lines = [
        raw(7, json!("01ab")),
        raw(8, json!(12)),
        json!({"schema": 1, "type": "hot", "raw": {}, "hot": {"unit_addr": 8}}),
        qstat(2),
        raw(8, json!([1])),
        raw(7, json!("01ac")),
    ];
    h.out
        .send(lines.map(|l| l.to_string()).join("\n").as_bytes())
        .unwrap();
    h.send(&raw(8, json!(true)));
    h.send(&qstat(3));
    h.send(&dpu(1));
    let (st, dir) = (h.st.clone(), h.dir.clone());
    h.threads
        .stop(&st.inbox, Instant::now() + Duration::from_secs(20));
    assert_eq!(st.rejected.load(Ordering::Relaxed), 4);
    assert_eq!(st.received.load(Ordering::Relaxed), 6);
    assert_eq!(count(&st, "frames"), 3);
    assert_eq!(count(&st, "frames WHERE unit_addr = 8"), 0);
    assert_eq!(count(&st, "itc_packets"), 3);
    assert_eq!(count(&st, "dpu_messages"), 1);

    rebuild_all(&*st, now(), 0, 120_000, None, None).unwrap();
    for how in [Update::Fast, Update::Full] {
        update(&*st, how, now(), 120_000, None, None).unwrap();
    }
    let page = st.read();
    let trains = page.train_records(0, 100).unwrap();
    assert!(trains.iter().any(|t| t["unit_addr"] == 7), "{trains:?}");
    assert_eq!(page.unit_points(7, 0, now()).unwrap().len(), 2);
    assert_eq!(page.unit_points(9, 0, now()).unwrap().len(), 0);
    drop(page);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Numbers of any size, in every field: the message is refused or stored, it never fails in the
/// database, and what is stored can be read.
#[test]
fn very_large_numbers_cause_no_database_error() {
    fn paths(v: &Value, at: String, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => m
                .iter()
                .for_each(|(k, v)| paths(v, format!("{at}/{k}"), out)),
            Value::Array(a) => a
                .iter()
                .enumerate()
                .for_each(|(i, v)| paths(v, format!("{at}/{i}"), out)),
            Value::Number(_) => out.push(at),
            _ => {}
        }
    }
    let time = chrono::Utc::now().to_rfc3339();
    let kinds = [
        json!({"schema": 1, "type": "eot", "station": "s", "level_dbfs": -3.0, "rf_dbfs": -40.0, "bch_corrected": 0,
            "freq_offset_hz": 1.0, "freq_quality": 0.9, "eot": {"unit_addr": 5, "pressure_psig": 80, "motion": true}}),
        json!({"schema": 1, "type": "hot", "bch_corrected": 0, "hot": {"unit_addr": 5, "command": "status_request"}}),
        json!({"schema": 1, "type": "probe", "freq_hz": 457_925_000, "probe_as": "eot", "level_dbfs": -3.0,
            "freq_offset_hz": 1.0, "eot": {"unit_addr": 5}}),
        json!({"schema": 1, "type": "dpu", "freq_hz": 457_925_000, "dpu": {"role": "remote", "kind": "status",
            "addr": "0102", "train_key": "55", "seq": 1, "status": {"brake_pipe_psi": 90.0}}}),
        json!({"schema": 1, "type": "itc", "time": time, "itc": {"kind": "beacon", "base_id": "48f001", "lat": 45.5,
            "lon": -100.25, "channel": 102, "local_channel": 113, "util_raw": 5}}),
        json!({"schema": 1, "type": "itc_packet", "time": time, "channel_hz": 220_137_500, "mode": "HR", "link_type": 1,
            "len": 11, "station": "s", "payload": "00", "rs": [0, 1], "sync_errors": 0, "header_errors": 0,
            "level_dbfs": -40.0, "freq_offset_hz": 1.0, "fields": {"kind": "qstat", "radios": {"c": "confirmed", "v": [
            {"id": "48f001", "kind": "base", "offset": 0}, {"id": "49f001", "kind": "up_loco", "offset": 3}]}}}),
        json!({"schema": 1, "type": "stats", "station": "s", "channel": "itc", "uptime_s": 5, "itc_channels": [
            {"freq_hz": 220_137_500, "packets": 1, "crc_fail": 1, "floor_dbfs": -50.0, "gate_opens": 1, "duty": 0.1}]}),
    ];
    let huge = [
        json!(u64::MAX),
        json!(i64::MAX),
        json!(i64::MIN),
        json!(1e300),
        json!(-1e300),
        json!(-1),
    ];
    let st = state("");
    let (mut failed, mut n) = (Vec::new(), 0);
    for m in &kinds {
        let mut at = Vec::new();
        paths(m, String::new(), &mut at);
        for p in at.iter().filter(|p| *p != "/schema") {
            for x in &huge {
                let mut m = m.clone();
                *m.pointer_mut(p).unwrap() = x.clone();
                let Some(msg) = parse(&m.to_string()) else {
                    continue;
                };
                n += 1;
                let what = format!("{} {p} = {x}", m["type"].as_str().unwrap());
                let ok = match msg {
                    Incoming::Stats(m) => {
                        let r = st.db.lock().unwrap().itc_rx_stats("s", now(), &m);
                        r.is_ok()
                    }
                    Incoming::ItcPacket(m) => {
                        store_itc_one(&st, ItcMessage::Packet(m)) && {
                            let db = st.db.lock().unwrap();
                            db.itc_packets(&crate::itc_store::PacketQuery {
                                limit: 1,
                                ..Default::default()
                            })
                            .is_ok()
                        }
                    }
                    Incoming::ItcBeacon(m) => store_itc_one(&st, ItcMessage::Beacon(m)),
                    other => {
                        let before = st.received.load(Ordering::Relaxed);
                        store(&st, now(), other);
                        st.received.load(Ordering::Relaxed) > before
                    }
                };
                if !ok {
                    failed.push(what);
                }
            }
        }
    }
    assert!(n > 100);
    assert!(failed.is_empty(), "not stored: {failed:#?}");
    // the reads of the pages
    let db = st.db.lock().unwrap();
    db.totals().unwrap();
    db.units(100).unwrap();
    db.passes_between(0, i64::MAX).unwrap();
    db.dpu_since(0).unwrap();
    db.itc_bases().unwrap();
    db.itc_stats(now(), 24, None, 600_000).unwrap();
    assert_eq!(count_in(&db, "frames WHERE unit_addr < 0"), 0);
    drop(db);
    crate::train_model::rebuild_all(&*st, now(), 0, 120_000, None, None).unwrap();
}

fn count_in(db: &crate::db::Db, table: &str) -> i64 {
    db.conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn store_itc_one(st: &St, msg: ItcMessage) -> bool {
    let (stored, mut done) = tokio::sync::oneshot::channel();
    let stored = Some(stored);
    let rx_ms = now();
    crate::store_itc(st, &mut vec![ItcItem { rx_ms, msg, stored }]);
    done.try_recv().unwrap()
}
