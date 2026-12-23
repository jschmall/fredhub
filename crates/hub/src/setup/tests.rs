use super::*;
use crate::tests::state;
use axum::http::HeaderValue;
use clap::{CommandFactory, FromArgMatches};
use std::sync::Arc;

fn parse(argv: &[&str]) -> (Args, BTreeSet<&'static str>) {
    let m = Args::command().get_matches_from([&["fredhub"], argv].concat());
    let a = Args::from_arg_matches(&m).unwrap();
    let k = given_keys(&m, &a);
    (a, k)
}

fn db_with(rows: &[(&str, &str)]) -> Db {
    let mut db = Db::open(":memory:", 120_000).unwrap();
    let rows: Vec<_> = rows
        .iter()
        .map(|(k, v)| (*k, Some(v.to_string())))
        .collect();
    db.save_settings(&rows, 1).unwrap();
    db
}

/// For the state of the other tests: nothing saved, nothing fixed.
pub(crate) fn setup(args: &Args) -> Setup {
    Setup::load(&mut db_with(&[]), args.clone(), &BTreeSet::new()).unwrap()
}

/// A state whose settings come from this command line and these saved rows.
fn st(argv: &[&str], rows: &[(&str, &str)]) -> St {
    let (a, fixed) = parse(argv);
    let mut s = Arc::into_inner(state("")).unwrap();
    let mut db = db_with(rows);
    s.setup = Setup::load(&mut db, a, &fixed).unwrap();
    s.cfg = Config::from_args(&s.setup.args).unwrap();
    s.db = crate::FairMutex::new(db);
    Arc::new(s)
}

async fn post(st: &St, code: Option<&str>, body: Value) -> (StatusCode, String) {
    let mut h = HeaderMap::new();
    if let Some(c) = code {
        h.insert(CODE_HEADER, HeaderValue::from_str(c).unwrap());
    }
    let r = api_post(State(st.clone()), h, body.to_string()).await;
    let status = r.status();
    let b = axum::body::to_bytes(r.into_body(), 10_000).await.unwrap();
    (status, String::from_utf8(b.to_vec()).unwrap())
}

fn saved(st: &St, key: &str) -> Option<String> {
    st.db.lock().unwrap().settings().unwrap().remove(key)
}

#[test]
fn a_given_value_wins_then_the_saved_one_then_the_default() {
    let rows = [
        ("position", "45.5,-100.25"),
        ("station_label", "Hilltop"),
        ("timezone", "America/Denver"),
        ("map", "off"),
        ("speed_units", "kmh"),
    ];
    let s = st(&[], &rows);
    assert_eq!((s.cfg.lat, s.cfg.lon), (Some(45.5), Some(-100.25)));
    assert_eq!(s.cfg.station_label, "Hilltop");
    assert_eq!(s.cfg.timezone, "America/Denver");
    assert!(s.cfg.map_off && !s.cfg.map);
    assert_eq!(s.cfg.speed_units, ["kmh"]);

    let s = st(
        &[
            "--lat",
            "40",
            "--lon=-90",
            "--station-label",
            "my-station",
            "--map",
            "on",
        ],
        &rows,
    );
    assert_eq!((s.cfg.lat, s.cfg.lon), (Some(40.0), Some(-90.0)));
    assert_eq!(s.cfg.station_label, "my-station");
    assert!(s.cfg.map);
    assert_eq!(s.cfg.speed_units, ["kmh"]); // not given: the saved one
    let v = s.setup.json(&s.cfg);
    assert_eq!(
        v["position"],
        json!({"value": {"lat": 40.0, "lon": -90.0}, "source": "env", "fixed": true})
    );
    assert_eq!(
        v["timezone"],
        json!({"value": "America/Denver", "source": "saved", "fixed": false})
    );

    // empty in the compose file: not given
    let s = st(
        &[
            "--lat",
            "",
            "--lon",
            " ",
            "--station-label",
            "",
            "--speed-units",
            "",
        ],
        &rows,
    );
    assert_eq!(
        (s.cfg.lat, s.cfg.station_label.as_str()),
        (Some(45.5), "Hilltop")
    );

    let s = st(&[], &[]);
    let v = s.setup.json(&s.cfg);
    assert_eq!(
        v["station_label"],
        json!({"value": "", "source": "default", "fixed": false})
    );
    assert_eq!(v["position"]["value"], Value::Null);
    assert_eq!(v["map"]["value"], "on");
    assert_eq!(v["speed_units"]["value"], json!(["mph", "kmh"]));
}

#[test]
fn a_bad_saved_value_gives_the_default_and_the_others_stay() {
    let s = st(
        &[],
        &[
            ("position", "95,-100"),
            ("timezone", "PST; drop"),
            ("map", "maybe"),
            ("speed_units", "knots"),
            ("station_label", "Hilltop"),
            ("other", "x"),
        ],
    );
    assert_eq!((s.cfg.lat, s.cfg.timezone.as_str()), (None, ""));
    assert!(!s.cfg.map_off);
    assert_eq!(s.cfg.speed_units, ["mph", "kmh"]);
    assert_eq!(s.cfg.station_label, "Hilltop");
    assert_eq!(s.setup.json(&s.cfg)["position"]["source"], "default");
    for bad in ["", ",", "45", "45,", "NaN,NaN", "45,-100,3"] {
        assert_eq!(st(&[], &[("position", bad)]).cfg.lat, None, "{bad}");
    }
}

#[test]
fn the_code_is_random_stays_and_is_made_again_when_damaged() {
    let (a, b) = (new_code().unwrap(), new_code().unwrap());
    assert!(valid_code(&a) && valid_code(&b) && a != b, "{a} {b}");
    assert!((ALPHABET.len() as f64).log2() * CODE_LEN as f64 >= 40.0);
    let (args, fixed) = parse(&[]);
    let mut db = db_with(&[]);
    let first = Setup::load(&mut db, args.clone(), &fixed).unwrap().code;
    let again = Setup::load(&mut db, args.clone(), &fixed).unwrap();
    assert_eq!(again.code, first);
    assert_eq!(typed_code(&again.shown_code().to_lowercase()), first);
    let bad = [(CODE_KEY, Some(String::new()))];
    db.save_settings(&bad, 1).unwrap();
    assert!(valid_code(
        &Setup::load(&mut db, args, &fixed).unwrap().code
    ));
}

#[tokio::test]
async fn saving_needs_the_code() {
    let s = st(&[], &[]);
    let body = || json!({"station_label": "Hilltop"});
    for code in [None, Some(""), Some("ABCDE-FGHJK"), Some("ABCDE")] {
        let t0 = std::time::Instant::now();
        assert_eq!(post(&s, code, body()).await.0, StatusCode::UNAUTHORIZED);
        let typed = code.is_some_and(|c| !c.is_empty());
        assert_eq!(t0.elapsed() >= WRONG_CODE_DELAY, typed);
    }
    assert_eq!(saved(&s, "station_label"), None);
    let code = format!(" {} ", s.setup.shown_code().to_lowercase());
    let (status, answer) = post(&s, Some(&code), body()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer.contains(r#""restart":true"#));
    assert_eq!(saved(&s, "station_label").as_deref(), Some("Hilltop"));
    s.restart.notified().await; // asked for
                                // the same again changes nothing: no restart
    assert!(post(&s, Some(&code), body())
        .await
        .1
        .contains(r#""restart":false"#));
    // null and an empty text: the default again
    for v in [Value::Null, json!(" ")] {
        db_label(&s);
        post(&s, Some(&code), json!({"station_label": v})).await;
        assert_eq!(saved(&s, "station_label"), None);
    }
}

fn db_label(s: &St) {
    let v = [("station_label", Some("Hilltop".to_owned()))];
    s.db.lock().unwrap().save_settings(&v, 1).unwrap();
}

#[tokio::test]
async fn bad_values_and_fixed_settings_are_refused_and_nothing_is_stored() {
    let s = st(
        &["--timezone", "America/Denver", "--lat", "40", "--lon=-90"],
        &[],
    );
    let code = s.setup.shown_code();
    for (body, want) in [
        (json!({"timezone": "America/Chicago"}), 409),
        (
            json!({"station_label": "Hilltop", "position": {"lat": 1, "lon": 2}}),
            409,
        ),
        (json!({"ingest_token": "x"}), 400),
        (json!({"setup_code": "x"}), 400),
        (json!({"station_label": "x".repeat(MAX_LABEL + 1)}), 400),
        (json!({"station_label": "a\nb"}), 400),
        (json!({"station_label": 5}), 400),
        (json!({"map": true}), 400),
        (json!({"speed_units": []}), 400),
        (json!({"speed_units": ["knots"]}), 400),
        (
            json!({"station_label": "Hilltop", "speed_units": "mph"}),
            400,
        ),
        (json!([1]), 400),
    ] {
        assert_eq!(
            post(&s, Some(&code), body.clone()).await.0.as_u16(),
            want,
            "{body}"
        );
    }
    let rows = s.db.lock().unwrap().settings().unwrap();
    assert_eq!(rows.keys().collect::<Vec<_>>(), [CODE_KEY]);
    let s = st(&[], &[]);
    let code = s.setup.shown_code();
    for p in [
        json!({"lat": 91, "lon": 0}),
        json!({"lat": 45}),
        json!("45,-100"),
    ] {
        let b = json!({"position": p, "map": "off"});
        assert_eq!(post(&s, Some(&code), b).await.0, StatusCode::BAD_REQUEST);
    }
    let b = json!({"timezone": "PST; drop"});
    assert_eq!(post(&s, Some(&code), b).await.0, StatusCode::BAD_REQUEST);
}

/// A position goes to other servers while the map is on, so the user must have chosen.
#[tokio::test]
async fn a_position_needs_a_map_choice_and_never_turns_the_map_on() {
    let pos = json!({"lat": 45.5, "lon": -100.25});
    let s = st(&[], &[]);
    let code = s.setup.shown_code();
    let (status, text) = post(&s, Some(&code), json!({"position": pos})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(text.contains("map"), "{text}");
    assert_eq!(saved(&s, "position"), None);
    let b = json!({"position": pos, "map": "on"});
    assert_eq!(post(&s, Some(&code), b).await.0, StatusCode::OK);
    assert_eq!(saved(&s, "position").as_deref(), Some("45.5,-100.25"));

    let s = st(&[], &[("map", "off")]);
    let code = s.setup.shown_code();
    assert_eq!(
        post(&s, Some(&code), json!({"position": pos})).await.0,
        StatusCode::OK
    );
    assert_eq!(saved(&s, "map").as_deref(), Some("off"));
    let s = st(&["--map", "off"], &[]);
    let code = s.setup.shown_code();
    assert_eq!(
        post(&s, Some(&code), json!({"position": pos})).await.0,
        StatusCode::OK
    );
    assert_eq!(saved(&s, "map"), None);
}

/// The answers over HTTP: no CORS permission, a small body only, and no answer has the code.
#[tokio::test]
async fn no_answer_has_the_setup_code() {
    let s = st(&["--station-label", "Hilltop"], &[]);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = crate::app(s.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let (code, shown) = (s.setup.code.clone(), s.setup.shown_code());
    tokio::task::spawn_blocking(move || {
        for p in [
            "/api/setup",
            "/api/config",
            "/api/stats",
            "/api/decoders",
            "/metrics",
            "/healthz",
            "/",
        ] {
            let r = ureq::get(&format!("{base}{p}")).call().unwrap();
            assert!(r.header("access-control-allow-origin").is_none());
            let t = r.into_string().unwrap();
            assert!(!t.contains(&code) && !t.contains(&shown), "{p}");
        }
        let status = |r: std::result::Result<ureq::Response, ureq::Error>| match r {
            Ok(r) => (
                r.status(),
                r.header("access-control-allow-origin").is_some(),
            ),
            Err(ureq::Error::Status(c, r)) => {
                (c, r.header("access-control-allow-origin").is_some())
            }
            Err(e) => panic!("{e}"),
        };
        let url = format!("{base}/api/setup");
        assert_eq!(status(ureq::post(&url).send_string("{}")), (401, false));
        assert_eq!(
            status(ureq::post(&url).set(CODE_HEADER, &shown).send_string("{}")),
            (200, false)
        );
        assert_eq!(
            status(
                ureq::post(&url)
                    .set(CODE_HEADER, &shown)
                    .send_string(&" ".repeat(MAX_BODY + 1))
            ),
            (413, false)
        );
        // what a browser asks before it sends the header of another site
        assert_eq!(status(ureq::request("OPTIONS", &url).call()), (405, false));
    })
    .await
    .unwrap();
}

#[test]
fn closing_the_database_leaves_one_file() {
    let dir = std::env::temp_dir().join(format!("fredhub-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hub.sqlite");
    let mut s = Arc::into_inner(state("")).unwrap();
    s.db = crate::FairMutex::new(Db::open(path.to_str().unwrap(), 1).unwrap());
    s.readers = crate::open_readers(path.to_str().unwrap(), 1).unwrap();
    let s = Arc::new(s);
    db_label(&s);
    assert!(dir.join("hub.sqlite-wal").exists());
    // a catch-up takes the lock again right after each batch
    let (job, started) = (s.clone(), std::sync::mpsc::channel());
    std::thread::spawn(move || loop {
        let db = job.db.lock().unwrap();
        let _ = started.0.send(());
        std::thread::sleep(Duration::from_millis(5));
        drop(db);
    });
    started.1.recv().unwrap();
    let t0 = Instant::now();
    close_db(&s, t0 + DB_WAIT);
    assert!(t0.elapsed() < Duration::from_secs(5));
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["hub.sqlite"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Guesses from many connections do not get more tries than one a second.
#[tokio::test]
async fn guesses_wait_for_each_other() {
    let g = std::sync::Arc::new(Guesses::new(Duration::from_millis(50)));
    let t0 = std::time::Instant::now();
    let tries: Vec<_> = (0..WAITING + 5)
        .map(|_| {
            let g = g.clone();
            tokio::spawn(async move { g.check("ABCDE", "FGHJK").await })
        })
        .collect();
    let mut refused = 0;
    for t in tries {
        match t.await.unwrap() {
            Some(ok) => assert!(!ok),
            None => refused += 1,
        }
    }
    assert_eq!(refused, 5);
    assert!(t0.elapsed() >= Duration::from_millis(50 * WAITING as u64));
    assert_eq!(g.check("FGHJK", "FGHJK").await, Some(true));
}

#[tokio::test]
async fn a_save_ends_the_setup_code() {
    let s = st(&[], &[(CODE_KEY, "ABCDEFGHJK")]);
    let code = s.setup.shown_code();
    assert_eq!(code, "ABCDE-FGHJK");
    let body = || json!({"station_label": "Hilltop"});
    let (status, _) = post(&s, Some(&code), body()).await;
    assert_eq!(status, StatusCode::OK);
    // the next start makes another one
    let mut db = s.db.lock().unwrap();
    assert!(!db.settings().unwrap().contains_key(CODE_KEY));
    let (a, fixed) = parse(&[]);
    let next = Setup::load(&mut db, a, &fixed).unwrap();
    assert_ne!(next.shown_code(), code);
    assert_eq!(next.args.station_label, "Hilltop");
}
