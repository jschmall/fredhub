use super::*;
use std::net::TcpListener;

/// One packet that a client sent: first byte and the rest.
fn packet(c: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut b = [0];
    c.read_exact(&mut b).ok()?;
    let first = b[0];
    let (mut n, mut shift) = (0usize, 0);
    loop {
        c.read_exact(&mut b).ok()?;
        n |= usize::from(b[0] & 0x7f) << shift;
        shift += 7;
        if b[0] & 0x80 == 0 {
            break;
        }
    }
    let mut rest = vec![0; n];
    c.read_exact(&mut rest).ok()?;
    Some((first, rest))
}

/// (retained, topic, message)
fn message(c: &mut TcpStream) -> (bool, String, String) {
    let (first, b) = packet(c).expect("a message");
    assert_eq!(first & 0xfe, 0x30, "not a message");
    let n = usize::from(b[0]) << 8 | usize::from(b[1]);
    let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
    (first & 1 == 1, text(&b[2..2 + n]), text(&b[2 + n..]))
}

fn accept(l: &TcpListener, code: u8) -> TcpStream {
    let (mut c, _) = l.accept().unwrap();
    c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    assert_eq!(packet(&mut c).unwrap().0, 0x10);
    c.write_all(&[0x20, 2, 0, code]).unwrap();
    c
}

fn broker() -> (TcpListener, Settings) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let s = Settings::new(&l.local_addr().unwrap().to_string(), "", "").unwrap();
    (l, s)
}

fn m(retained: bool, topic: &str, text: &str) -> (bool, String, String) {
    (retained, topic.into(), text.into())
}

#[test]
fn addresses() {
    let ok = |s: &str| Settings::new(s, "", "").map(|s| (s.host, s.port));
    let is = |h: &str, p| Ok((h.to_string(), p));
    assert_eq!(ok("192.0.2.40"), is("192.0.2.40", 1883));
    assert_eq!(ok(" broker:1884 "), is("broker", 1884));
    assert_eq!(ok("mqtt://broker/"), is("broker", 1883));
    assert_eq!(ok("[2001:db8::1]:1884"), is("2001:db8::1", 1884));
    assert_eq!(ok("[2001:db8::1]"), is("2001:db8::1", 1883));
    for bad in [
        "",
        ":1883",
        "a:",
        "a:x",
        "a:0",
        "a:99999",
        "a b",
        "a/b",
        "[::1",
        "[::1]x",
        "2001:db8::1",
        "mqtts://a",
        "u:p@a",
    ] {
        assert!(ok(bad).is_err(), "{bad}");
    }
    assert!(Settings::new("a", "", "secret").is_err());
    let s = Settings::new("a", "me", "secret").unwrap();
    assert!(!format!("{s:?}").contains("secret"));
}

#[test]
fn topics() {
    assert_eq!(topic(" home/fredd/ ").unwrap(), "home/fredd");
    for bad in ["", "/", "/a", "a/#", "a/+/b", "$SYS", "a\nb"] {
        assert!(topic(bad).is_err(), "{bad}");
    }
}

#[test]
fn client_ids_are_short_and_different() {
    let (a, b) = (client_id("fredhub"), client_id("fredhub"));
    assert!(a.starts_with("fredhub") && a.len() == 23, "{a}");
    assert_ne!(a, b);
}

#[test]
fn everything_before_the_connection_is_sent_and_the_end_is_clean() {
    let (l, s) = broker();
    let c = Client::start(s).unwrap();
    for i in 0..500 {
        c.publish("t/e", &i.to_string());
    }
    c.retain("t/state", "old");
    c.retain("t/state", "new");
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let mut b = accept(&l, 0);
        assert_eq!(message(&mut b), m(true, "t/state", "new"));
        for i in 0..500 {
            assert_eq!(message(&mut b), m(false, "t/e", &i.to_string()));
        }
        assert_eq!(packet(&mut b).unwrap().0, 0xe0);
    });
    assert!(c.finish(Duration::from_secs(10)));
    reader.join().unwrap();
}

/// The broker restarts: the states go out again, and the next event is not lost.
#[test]
fn after_a_new_connection() {
    let (l, s) = broker();
    let c = Client::start(s).unwrap();
    c.retain("t/state", "on");
    c.publish("t/e", "1");
    let mut b = accept(&l, 0);
    assert_eq!(message(&mut b), m(true, "t/state", "on"));
    assert_eq!(message(&mut b), m(false, "t/e", "1"));
    // the same state again: nothing to send
    c.retain("t/state", "on");
    drop(b);
    std::thread::sleep(Duration::from_millis(200));
    c.publish("t/e", "2");
    let mut b = accept(&l, 0);
    assert_eq!(message(&mut b), m(true, "t/state", "on"));
    assert_eq!(message(&mut b), m(false, "t/e", "2"));
    assert_eq!(c.dropped(), 0);
}

#[test]
fn a_refused_password_is_tried_again() {
    let (l, s) = broker();
    let c = Client::start(s).unwrap();
    c.publish("t/e", "1");
    drop(accept(&l, 5));
    let mut b = accept(&l, 0);
    assert_eq!(message(&mut b), m(false, "t/e", "1"));
}

#[test]
fn a_full_queue_drops_the_oldest_and_the_end_does_not_hang() {
    // nobody listens there
    let (l, s) = broker();
    drop(l);
    let c = Client::start(s).unwrap();
    let t0 = Instant::now();
    for i in 0..QUEUE + 5 {
        c.publish("t/e", &i.to_string());
    }
    assert_eq!(c.dropped(), 5);
    assert_eq!(c.shared.lock().events[0].2, "5");
    assert!(!c.finish(Duration::from_secs(5)));
    assert!(t0.elapsed() < Duration::from_secs(4), "{:?}", t0.elapsed());
}

#[test]
fn an_old_event_is_not_sent() {
    let (l, s) = broker();
    let c = Client::start(s).unwrap();
    let Some(old) = Instant::now().checked_sub(MAX_AGE + Duration::from_secs(1)) else {
        eprintln!("SKIP: this computer started a moment ago");
        return;
    };
    c.shared
        .lock()
        .events
        .push_back((old, "t/e".into(), "old".into()));
    c.publish("t/e", "new");
    let mut b = accept(&l, 0);
    assert_eq!(message(&mut b), m(false, "t/e", "new"));
    assert_eq!(c.dropped(), 1);
}
