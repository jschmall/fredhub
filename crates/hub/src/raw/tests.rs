use super::*;
use crate::db::Db;
use serde_json::json;

fn q() -> RawQuery {
    RawQuery::default()
}

fn ids(v: &Value) -> Vec<i64> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_i64().unwrap())
        .collect()
}

fn ok(db: &Db, kind: &str, q: &RawQuery) -> Value {
    query(db, kind, q, 5_000).unwrap().unwrap()
}

fn bad(db: &Db, kind: &str, q: &RawQuery) -> String {
    query(db, kind, q, 5_000).unwrap().unwrap_err()
}

/// Made-up frames: EOT units 11111 (pass 1) and 22222 (pass 2), HOT polls of 11111, all 1 s apart.
fn frames_db() -> Db {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for i in 0..10 {
        let unit = if i < 6 { 11111 } else { 22222 };
        let t = 1_000_000 + i * 1_000;
        db.insert(
            t,
            json!({"schema":1,"type":"eot","station":"test",
            "eot":{"unit_addr":unit,"pressure_psig":80 + i,"motion":true}}),
        )
        .unwrap();
        if i % 3 == 0 {
            db.insert(
                t + 500,
                json!({"schema":1,"type":"hot","station":"test",
                "hot":{"unit_addr":11111,"command":"status_request"}}),
            )
            .unwrap();
        }
    }
    db
}

#[test]
fn frames_newest_first_and_paged_by_id() {
    let db = frames_db();
    let all = ok(&db, "eot", &q());
    assert_eq!(all["kind"], "eot");
    assert_eq!(ids(&all).len(), 10);
    assert!(ids(&all).windows(2).all(|w| w[0] > w[1]), "newest first");
    assert!(all["next_before"].is_null(), "one page");
    assert!(all["items"][0]["msg"]["eot"]["pressure_psig"].as_i64() == Some(89));

    // pages of 4: 4 + 4 + 2, no row twice, none left out
    let mut seen = Vec::new();
    let mut before = None;
    for want in [4, 4, 2] {
        let p = ok(
            &db,
            "eot",
            &RawQuery {
                limit: Some(4),
                before,
                ..q()
            },
        );
        assert_eq!(ids(&p).len(), want);
        seen.extend(ids(&p));
        before = p["next_before"].as_i64();
        if want == 4 {
            assert_eq!(before, ids(&p).last().copied());
        }
    }
    assert!(before.is_none());
    assert_eq!(seen, ids(&all));
}

#[test]
fn frames_by_kind_unit_pass_and_time() {
    let db = frames_db();
    let hot = ok(&db, "hot", &q());
    assert_eq!(ids(&hot).len(), 4);
    assert!(hot["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["msg"]["type"] == "hot"));

    let u = ok(
        &db,
        "eot",
        &RawQuery {
            unit: Some(22222),
            ..q()
        },
    );
    assert_eq!(ids(&u).len(), 4);
    let pass = u["items"][0]["pass_id"].as_i64().unwrap();
    let p = ok(
        &db,
        "eot",
        &RawQuery {
            pass: Some(pass),
            ..q()
        },
    );
    assert_eq!(ids(&p), ids(&u));
    // HOT frames of a pass: the polls of 11111 belong to its pass
    let p1 = ok(
        &db,
        "eot",
        &RawQuery {
            unit: Some(11111),
            limit: Some(1),
            ..q()
        },
    )["items"][0]["pass_id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        ids(&ok(
            &db,
            "hot",
            &RawQuery {
                pass: Some(p1),
                ..q()
            }
        ))
        .len(),
        4
    );

    let t = ok(
        &db,
        "eot",
        &RawQuery {
            since: Some(1_002_000),
            until: Some(1_005_000),
            ..q()
        },
    );
    let ts: Vec<i64> = t["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["ts_ms"].as_i64().unwrap())
        .collect();
    assert_eq!(
        ts,
        [1_004_000, 1_003_000, 1_002_000],
        "since inclusive, until exclusive"
    );
}

#[test]
fn filters_that_do_not_apply_are_refused() {
    let db = frames_db();
    assert!(bad(
        &db,
        "eot",
        &RawQuery {
            link_type: Some("cntl".into()),
            ..q()
        }
    )
    .starts_with("type"));
    assert!(bad(
        &db,
        "itc",
        &RawQuery {
            unit: Some(1),
            ..q()
        }
    )
    .starts_with("unit"));
    assert!(bad(
        &db,
        "probe",
        &RawQuery {
            train: Some(1),
            ..q()
        }
    )
    .starts_with("train"));
    assert!(bad(
        &db,
        "dpu",
        &RawQuery {
            channel: Some("abc".into()),
            ..q()
        }
    )
    .starts_with("channel"));
    assert!(bad(
        &db,
        "itc",
        &RawQuery {
            link_type: Some("nonsense".into()),
            ..q()
        }
    )
    .starts_with("type"));
    assert!(bad(&db, "frames", &q()).starts_with("kind"));
}

#[test]
fn dpu_messages_by_train_addr_and_channel() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let m = |freq: i64, addr: &str, role: &str| {
        json!({"schema":1,"type":"dpu","station":"test","freq_hz":freq,
               "dpu":{"role":role,"kind":"poll","addr":addr,"train_key":"k1","seq":1}})
    };
    let first = db
        .insert_dpu(1_000, &m(452_925_000, "0A01", "lead"))
        .unwrap();
    db.insert_dpu(2_000, &m(452_925_000, "0B02", "remote"))
        .unwrap();
    db.insert_dpu(3_000, &m(457_925_000, "0C03", "lead"))
        .unwrap();
    db.insert_dpu(4_000, &m(452_925_000, "0A01", "lead"))
        .unwrap();
    // 60 s later: a new DPU train on the same key (gap 5 s in these tests)
    let second = db
        .insert_dpu(64_000, &m(452_925_000, "0A01", "lead"))
        .unwrap();

    assert_eq!(ids(&ok(&db, "dpu", &q())).len(), 5);
    let t = ok(
        &db,
        "dpu",
        &RawQuery {
            train: Some(first),
            ..q()
        },
    );
    assert_eq!(
        ids(&t).len(),
        3,
        "the 457 message and the later train are apart"
    );
    assert!(ids(&t).windows(2).all(|w| w[0] > w[1]));
    assert_eq!(t["items"][0]["freq_hz"], 452_925_000);
    let paged = ok(
        &db,
        "dpu",
        &RawQuery {
            train: Some(first),
            limit: Some(2),
            ..q()
        },
    );
    assert_eq!(ids(&paged).len(), 2);
    let rest = ok(
        &db,
        "dpu",
        &RawQuery {
            train: Some(first),
            before: paged["next_before"].as_i64(),
            ..q()
        },
    );
    assert_eq!(ids(&rest), [first]);
    assert_eq!(
        ids(&ok(
            &db,
            "dpu",
            &RawQuery {
                train: Some(second),
                ..q()
            }
        )),
        [second]
    );

    assert_eq!(
        ids(&ok(
            &db,
            "dpu",
            &RawQuery {
                addr: Some("0a01".into()),
                ..q()
            }
        ))
        .len(),
        3
    );
    let ch = ok(
        &db,
        "dpu",
        &RawQuery {
            channel: Some("457.925".into()),
            ..q()
        },
    );
    assert_eq!(ids(&ch).len(), 1);
    assert_eq!(ch["items"][0]["addr"], "0C03");
}

#[test]
fn probes_by_channel() {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for (i, f) in [457_925_000, 452_925_000, 457_925_000].iter().enumerate() {
        db.insert_probe(
            1_000 * i as i64,
            &json!({"schema":1,"type":"probe","freq_hz":f,
            "probe_as":"eot","inverted":false,"eot":{"unit_addr":100 + i}}),
        )
        .unwrap();
    }
    assert_eq!(ids(&ok(&db, "probe", &q())), [3, 2, 1]);
    assert_eq!(
        ids(&ok(
            &db,
            "probe",
            &RawQuery {
                channel: Some("457925000".into()),
                ..q()
            }
        )),
        [3, 1]
    );
    assert_eq!(
        ids(&ok(
            &db,
            "probe",
            &RawQuery {
                unit: Some(101),
                ..q()
            }
        )),
        [2]
    );
}

/// Made-up ITC packets: CNTL and wayside packets on two channels.
fn itc_db() -> Db {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    for i in 0..12 {
        let (ty, len, payload) = match i % 3 {
            0 => (0x05, 18, "48ff10".to_owned() + &"00".repeat(15)),
            1 => (0x33, 8, "4c2100aa00000000".to_owned()),
            _ => (0x34, 8, "4c2100bb00000000".to_owned()),
        };
        let ch = if i % 2 == 0 { 220_137_500 } else { 220_962_500 };
        let m = json!({"channel_hz": ch, "mode": "FR", "link_type": ty, "len": len, "payload": payload});
        db.insert_itc_packet(10_000 + i * 1_000, 10_000 + i * 1_000, &m)
            .unwrap();
    }
    db
}

#[test]
fn itc_packets_by_type_channel_time_and_paging() {
    let db = itc_db();
    assert_eq!(ids(&ok(&db, "itc", &q())).len(), 12);
    let cntl = ok(
        &db,
        "itc",
        &RawQuery {
            link_type: Some("0x05".into()),
            ..q()
        },
    );
    assert_eq!(ids(&cntl).len(), 4);
    assert!(cntl["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["link_type"] == 5));
    assert_eq!(
        ids(&ok(
            &db,
            "itc",
            &RawQuery {
                link_type: Some("wayside".into()),
                ..q()
            }
        ))
        .len(),
        8
    );
    assert_eq!(
        ids(&ok(
            &db,
            "itc",
            &RawQuery {
                link_type: Some("cntl".into()),
                ..q()
            }
        ))
        .len(),
        4
    );

    let ch = ok(
        &db,
        "itc",
        &RawQuery {
            channel: Some("220.1375".into()),
            ..q()
        },
    );
    assert_eq!(ids(&ch), [11, 9, 7, 5, 3, 1]);
    // the same channel as Hz and as a channel number
    assert_eq!(
        ids(&ok(
            &db,
            "itc",
            &RawQuery {
                channel: Some("220137500".into()),
                ..q()
            }
        )),
        ids(&ch)
    );
    assert_eq!(
        ids(&ok(
            &db,
            "itc",
            &RawQuery {
                channel: Some("102".into()),
                ..q()
            }
        )),
        ids(&ch)
    );
    let both = ok(
        &db,
        "itc",
        &RawQuery {
            channel: Some("220.1375".into()),
            link_type: Some("5".into()),
            ..q()
        },
    );
    assert_eq!(ids(&both), [7, 1]);

    let t = ok(
        &db,
        "itc",
        &RawQuery {
            since: Some(12_000),
            until: Some(15_000),
            ..q()
        },
    );
    assert_eq!(ids(&t), [5, 4, 3]);
    let p1 = ok(
        &db,
        "itc",
        &RawQuery {
            limit: Some(5),
            ..q()
        },
    );
    let p2 = ok(
        &db,
        "itc",
        &RawQuery {
            limit: Some(5),
            before: p1["next_before"].as_i64(),
            ..q()
        },
    );
    assert_eq!(ids(&p1), [12, 11, 10, 9, 8]);
    assert_eq!(ids(&p2), [7, 6, 5, 4, 3]);
    let id = ok(
        &db,
        "itc",
        &RawQuery {
            id: Some("48FF10".into()),
            ..q()
        },
    );
    assert_eq!(ids(&id).len(), 4, "the id search, case ignored");
}

#[test]
fn channels_and_link_types_parse() {
    assert_eq!(parse_channel("220.1375"), Some(220_137_500));
    assert_eq!(parse_channel("457.9375"), Some(457_937_500));
    assert_eq!(parse_channel("220137500"), Some(220_137_500));
    assert_eq!(parse_channel("102"), Some(220_137_500));
    assert_eq!(parse_channel("5000"), None);
    assert_eq!(parse_channel("x"), None);
    assert_eq!(parse_link_type("0x33"), Some(0x33));
    assert_eq!(parse_link_type("51"), Some(0x33));
    assert_eq!(parse_link_type("CNTL"), Some(0x05));
    assert_eq!(parse_link_type("wayside"), Some(itc_store::ANY_WAYSIDE));
    assert_eq!(parse_link_type("0x100"), None);
    assert_eq!(parse_link_type("raw"), None);
}

fn pk(link_type: i64, channel_hz: i64) -> LivePacket {
    LivePacket {
        link_type,
        channel_hz,
        text: String::new(),
    }
}

#[test]
fn topic_filter() {
    // no topic: no packets, whatever the filters say
    let none = Topics::parse(None, None, None).unwrap();
    assert_eq!(none, Topics::default());
    assert!(!none.wants(&pk(5, 220_137_500)));
    assert!(!Topics::parse(Some("train,wayside"), Some("5"), None)
        .unwrap()
        .wants(&pk(5, 220_137_500)));

    let all = Topics::parse(Some("itc_packet"), None, None).unwrap();
    assert!(all.wants(&pk(5, 220_137_500)) && all.wants(&pk(0x70, 221_000_000)));
    let all2 = Topics::parse(Some(" train , itc_packet "), Some(""), Some(" ")).unwrap();
    assert_eq!(all2, all, "empty filters mean all");

    let cntl = Topics::parse(Some("itc_packet"), Some("0x05"), None).unwrap();
    assert!(cntl.wants(&pk(5, 220_137_500)) && !cntl.wants(&pk(0x33, 220_137_500)));
    let ways = Topics::parse(Some("itc_packet"), Some("wayside,unicast"), None).unwrap();
    assert_eq!(ways.types, Some(vec![0x33, 0x34, 0x70]));
    assert!(ways.wants(&pk(0x34, 1)) && ways.wants(&pk(0x70, 1)) && !ways.wants(&pk(1, 1)));

    let ch = Topics::parse(Some("itc_packet"), Some("5"), Some("220.1375")).unwrap();
    assert!(ch.wants(&pk(5, 220_137_500)));
    assert!(!ch.wants(&pk(5, 220_162_500)) && !ch.wants(&pk(1, 220_137_500)));

    assert!(Topics::parse(Some("itc_packet"), Some("0x05,bogus"), None)
        .unwrap_err()
        .starts_with("type"));
    assert!(Topics::parse(Some("itc_packet"), None, Some("12")).is_ok());
    assert!(Topics::parse(Some("itc_packet"), None, Some("-4"))
        .unwrap_err()
        .starts_with("channel"));
}

/// The topic filter on real volume: FREDHUB_BENCH_DB = a copy of prod's database (the
/// prod-copy recipe). Times the filter over every stored packet and the Raw data queries a
/// page makes (first page of each kind, a type, a channel, an id, 20 pages back).
#[test]
#[ignore]
fn bench_raw_on_copy() {
    let Ok(path) = std::env::var("FREDHUB_BENCH_DB") else {
        eprintln!("SKIP: FREDHUB_BENCH_DB not set");
        return;
    };
    let db = Db::open_reader(&path, 120_000)
        .unwrap()
        .expect("a file database");
    let t0 = std::time::Instant::now();
    let mut st = db
        .conn
        .prepare("SELECT link_type, channel FROM itc_packets")
        .unwrap();
    let pkts: Vec<LivePacket> = st
        .query_map([], |r| {
            let ch: i64 = r.get(1)?;
            Ok(pk(
                r.get(0)?,
                if ch < 100_000 { CH0 + 25_000 * ch } else { ch },
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    eprintln!("loaded {} packets in {:?}", pkts.len(), t0.elapsed());
    let busiest = {
        let mut n = std::collections::HashMap::new();
        for p in &pkts {
            *n.entry(p.channel_hz).or_insert(0) += 1;
        }
        n.into_iter().max_by_key(|x| x.1).map(|x| x.0).unwrap_or(0)
    };
    for (name, t) in [
        (
            "all",
            Topics::parse(Some("itc_packet"), None, None).unwrap(),
        ),
        (
            "cntl",
            Topics::parse(Some("itc_packet"), Some("0x05"), None).unwrap(),
        ),
        (
            "wayside",
            Topics::parse(Some("itc_packet"), Some("wayside"), None).unwrap(),
        ),
        (
            "busiest channel",
            Topics::parse(Some("itc_packet"), None, Some(&busiest.to_string())).unwrap(),
        ),
    ] {
        let t0 = std::time::Instant::now();
        let n = pkts.iter().filter(|p| t.wants(p)).count();
        let e = t0.elapsed();
        eprintln!(
            "topic filter {name}: {n} of {} in {e:?} ({:.1} ns a packet)",
            pkts.len(),
            e.as_nanos() as f64 / pkts.len().max(1) as f64
        );
    }
    let time = |label: &str, kind: &str, q: RawQuery| -> Value {
        let t0 = std::time::Instant::now();
        let v = query(&db, kind, &q, 120_000).unwrap().unwrap();
        eprintln!("raw {label}: {} rows in {:?}", ids(&v).len(), t0.elapsed());
        v
    };
    for k in KINDS {
        time(&format!("{k} first page"), k, q());
    }
    time(
        "itc type 0x05",
        "itc",
        RawQuery {
            link_type: Some("0x05".into()),
            ..q()
        },
    );
    for t in [
        "cntl", "qstat", "ack", "0x33", "0x34", "0x07", "0x01", "0x02", "0x03",
    ] {
        time(
            &format!("itc type {t}"),
            "itc",
            RawQuery {
                link_type: Some(t.into()),
                ..q()
            },
        );
    }
    time(
        "itc type 0x06 (rare)",
        "itc",
        RawQuery {
            link_type: Some("0x06".into()),
            ..q()
        },
    );
    time(
        "itc wayside",
        "itc",
        RawQuery {
            link_type: Some("wayside".into()),
            ..q()
        },
    );
    time(
        "itc busiest channel",
        "itc",
        RawQuery {
            channel: Some(busiest.to_string()),
            ..q()
        },
    );
    time(
        "itc channel + 0x05",
        "itc",
        RawQuery {
            channel: Some(busiest.to_string()),
            link_type: Some("5".into()),
            ..q()
        },
    );
    let first = time("itc first page (for an id)", "itc", q());
    if let Some(p) = first["items"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["link_type"] == 5))
    {
        let base = p["payload"].as_str().unwrap_or("")[..6].to_owned();
        time(
            &format!("itc id {}…", &base[..2]),
            "itc",
            RawQuery {
                id: Some(base),
                ..q()
            },
        );
    }
    let t0 = std::time::Instant::now();
    let mut before = None;
    for _ in 0..20 {
        let v = query(&db, "itc", &RawQuery { before, ..q() }, 120_000)
            .unwrap()
            .unwrap();
        before = v["next_before"].as_i64();
    }
    eprintln!("raw itc 20 pages back: {:?}", t0.elapsed());
    let t0 = std::time::Instant::now();
    let mut before = None;
    for _ in 0..20 {
        let v = query(
            &db,
            "itc",
            &RawQuery {
                before,
                link_type: Some("5".into()),
                ..q()
            },
            120_000,
        )
        .unwrap()
        .unwrap();
        before = v["next_before"].as_i64();
    }
    eprintln!("raw itc type 0x05, 20 pages back: {:?}", t0.elapsed());
}
