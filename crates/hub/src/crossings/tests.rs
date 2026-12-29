use super::*;
use serde_json::json;
use std::io::{Read, Write};

fn row(id: &str, lat: f64, lon: f64, street: &str) -> Value {
    json!({"crossingid": id, "street": street, "highwayname": "LOCAL", "cityname": "EXAMPLE CITY", "railroadcode": "XR",
        "crossingtypecode": "3", "crossingpositioncode": "1", "crossingclosed": "No", "crossingpurposecode": "1",
        "latitude": lat.to_string(), "longitude": lon.to_string(), "latlongsource": "Actual"})
}

#[test]
fn keeps_open_public_crossings_at_grade_with_a_position() {
    let r = row("000001A", 40.6, -100.5, "SW 8TH ST");
    let c = crossing(&r).unwrap();
    assert_eq!(c.id, "000001A");
    assert_eq!(c.street.as_deref(), Some("SW 8th St"));
    assert_eq!(c.city.as_deref(), Some("Example City"));
    assert!(c.road && !c.estimated);
    let with = |k: &str, v: Value| {
        let mut r = r.clone();
        r[k] = v;
        crossing(&r)
    };
    for (k, v) in [
        ("crossingclosed", json!("Yes")),
        ("crossingclosed", Value::Null),
        ("crossingtypecode", json!("2")),
        ("crossingpositioncode", json!("2")),
        ("latitude", Value::Null),
        ("longitude", json!("")),
        ("latitude", json!("NaN")),
    ] {
        assert_eq!(with(k, v.clone()), None, "{k} {v}");
    }
    assert!(!with("crossingpurposecode", json!("3")).unwrap().road);
    assert!(with("latlongsource", json!("Estimated")).unwrap().estimated);
    assert_eq!(with("street", json!(" ")).unwrap().street, None);
}

#[test]
fn street_names_in_normal_letters() {
    for (a, b) in [
        ("E 18TH STREET", "E 18th Street"),
        ("4th aVENUE", "4th Avenue"),
        ("FM1187", "FM1187"),
        ("CO RD 714", "Co Rd 714"),
        ("BEAUMONT /  WALL-MAIN st", "Beaumont / Wall-Main St"),
        ("us 30", "US 30"),
    ] {
        assert_eq!(tidy(a).as_deref(), Some(b));
    }
    for a in ["", "  ", "UNKNOWN", "n/a", "-"] {
        assert_eq!(tidy(a), None, "{a}");
    }
}

#[test]
fn boxes_around_the_station_and_along_the_line() {
    // the station alone: rounded outward, so that the box does not tell where it is
    let a = areas(40.61, -100.52, 25_000.0, &[]);
    assert_eq!(a.len(), 1);
    assert_eq!(
        a[0],
        Area {
            n: 40.9,
            w: -100.9,
            s: 40.3,
            e: -100.2
        }
    );
    assert_eq!(
        areas(40.58, -100.58, 25_000.0, &[]),
        a,
        "the same box for a place 6 km away"
    );
    // a line inside the box needs no more
    let near = [[40.5, -100.5], [40.7, -100.5]];
    assert_eq!(areas(40.61, -100.52, 25_000.0, &near).len(), 1);
    // a long line: small boxes that cover each point of it, and the ways between them
    let line: Vec<[f64; 2]> = (0..=40).map(|i| [40.0 + 0.05 * i as f64, -100.5]).collect();
    let a = areas(40.61, -100.52, 25_000.0, &line);
    assert!(a.len() > 3 && a.len() < 12, "{a:?}");
    for k in 0..=400 {
        let p = [40.0 + 0.005 * k as f64, -100.5];
        let here = Area::around(&[p], 1_900.0, 1e-4);
        assert!(
            a.iter()
                .any(|b| b.n >= p[0] && b.s <= p[0] && b.w <= here.w && b.e >= here.e),
            "{p:?}"
        );
    }
    assert!(a[1..].iter().all(|b| b.n - b.s < 0.35), "{a:?}");
}

/// A server on this computer that gives these answers (status, body), one for each request.
pub(crate) fn server(
    answers: Vec<(u16, String)>,
) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/crossings.json", l.local_addr().unwrap());
    let h = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for (status, body) in answers {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut b = [0; 1024];
            while !buf.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut b).unwrap();
                buf.extend_from_slice(&b[..n]);
            }
            let text = String::from_utf8(buf).unwrap();
            asked.push(text.lines().next().unwrap().to_owned());
            write!(
                s,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        asked
    });
    (url, h)
}

fn source(url: String, name: &str) -> Source {
    let dir = std::env::temp_dir().join(format!("fredhub-crossings-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Source {
        cache: dir.join("crossings.json"),
        url,
        lat: 40.61,
        lon: -100.52,
        radius_m: 25_000.0,
        corridor: Box::new(Vec::new),
    }
}

#[test]
fn a_busy_server_and_an_answer_that_is_cut_off_are_tried_again() {
    let rows = json!([
        row("000001A", 40.6, -100.5, "MAIN ST"),
        row("000002B", 40.35, -100.85, "FAR ST") // in the box, but more than 25 km away
    ])
    .to_string();
    let cut = rows[..rows.len() / 2].to_owned();
    let count = json!([{"n": "2"}]).to_string();
    let (url, h) = server(vec![
        (503, "{}".into()),
        (200, count),
        (200, cut),
        (200, rows),
    ]);
    let src = source(url, "again");
    let c = src.fetch(vec![], Duration::ZERO).unwrap();
    let ids: Vec<&str> = c.crossings.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["000001A"]);
    assert_eq!(src.load_cache().unwrap().crossings, c.crossings);
    let asked = h.join().unwrap();
    assert!(asked.iter().all(|a| a.contains("within_box")), "{asked:?}");
    // the position itself is in no request
    assert!(!asked
        .iter()
        .any(|a| a.contains("40.61") || a.contains("100.52")));
    std::fs::remove_dir_all(src.cache.parent().unwrap()).unwrap();
}

#[test]
fn an_answer_with_missing_rows_is_an_error_and_changes_no_copy() {
    let one = json!([row("000001A", 40.6, -100.5, "MAIN ST")]).to_string();
    let n = |n: &str| json!([{ "n": n }]).to_string();
    let (url, h) = server(vec![
        (200, n("1")),
        (200, one.clone()),
        (200, n("2")),
        (200, one),
    ]);
    let src = source(url, "missing");
    src.fetch(vec![], Duration::ZERO).unwrap();
    let e = src.fetch(vec![], Duration::ZERO).unwrap_err().to_string();
    assert!(e.contains("not complete: 1 of 2"), "{e}");
    assert_eq!(src.load_cache().unwrap().crossings.len(), 1);
    h.join().unwrap();
    std::fs::remove_dir_all(src.cache.parent().unwrap()).unwrap();
}

#[test]
fn names_a_street_only() {
    let named = |street: &str, purpose: &str| {
        let mut r = row("000001A", 40.6, -100.5, street);
        r["crossingpurposecode"] = json!(purpose);
        crossing(&r).unwrap().named().map(str::to_owned)
    };
    assert_eq!(named("STATION RD", "1").as_deref(), Some("Station Rd"));
    assert_eq!(named("8TH ST", "1").as_deref(), Some("8th St"));
    for (s, p) in [
        ("MAIN ST", "2"),
        ("MAIN ST", "3"),
        ("", "1"),
        ("12", "1"),
        ("PED XING", "1"),
        ("STORE DRIVEWAY", "1"),
        ("CROSS UNDER NUMBER 2", "1"),
    ] {
        assert_eq!(named(s, p), None, "{s} {p}");
    }
}

#[test]
fn an_error_does_not_tell_the_area() {
    let (url, h) = server(vec![(503, "{}".into()); TRIES as usize]);
    let src = source(url.clone(), "error");
    let busy = format!("{:#}", src.fetch(vec![], Duration::ZERO).unwrap_err());
    let asked = h.join().unwrap();
    assert!(asked[0].contains("within_box"), "{asked:?}");
    // the server is gone now
    let gone = format!("{:#}", src.fetch(vec![], Duration::ZERO).unwrap_err());
    assert_eq!(busy, "crossing inventory: status code 503");
    for e in [&busy, &gone] {
        assert!(
            !e.contains("within_box") && !e.contains("40.") && !e.contains("100."),
            "{e}"
        );
    }
    assert!(gone.contains("Connection"), "{gone}");
    std::fs::remove_dir_all(src.cache.parent().unwrap()).unwrap();
}
