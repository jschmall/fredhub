use super::*;
use crate::crossings::tests::server;
use serde_json::json;

fn row(id: i64, mp: i64, lat: f64, lon: f64) -> Value {
    json!({"attributes": {"OBJECTID": id, "MILEPOST": mp, "LAT": lat, "LON": lon}})
}

fn source(url: String, name: &str) -> Source {
    let dir = std::env::temp_dir().join(format!("fredhub-mileposts-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    Source {
        cache: dir.join("mileposts.json"),
        url,
        lat: 40.61,
        lon: -100.52,
        radius_m: 25_000.0,
        corridor: Box::new(Vec::new),
    }
}

#[test]
fn keeps_rows_with_a_milepost_and_a_position() {
    let m = milepost(&row(7, 0, 40.123_456_78, -100.5)).unwrap();
    assert_eq!((m.0, m.1.mp, m.1.lat), (7, 0, 40.123_457));
    for (k, v) in [
        ("MILEPOST", Value::Null),
        ("MILEPOST", json!(-1)),
        ("LAT", Value::Null),
        ("LON", json!(200.0)),
    ] {
        let mut r = row(7, 12, 40.1, -100.5);
        r["attributes"][k] = v;
        assert_eq!(milepost(&r), None, "{k}");
    }
}

#[test]
fn reads_all_pages_and_keeps_what_is_near() {
    let page = |rows: Vec<Value>| json!({ "features": rows }).to_string();
    let (url, h) = server(vec![
        (200, json!({"count": 3}).to_string()),
        (
            200,
            page(vec![row(1, 100, 40.6, -100.5), row(2, 101, 40.62, -100.5)]),
        ),
        (200, page(vec![row(3, 140, 40.35, -100.85)])), // in the box, but more than 25 km away
    ]);
    let src = source(url, "pages");
    let c = src.fetch(vec![], Duration::ZERO).unwrap();
    let mp: Vec<i64> = c.mileposts.iter().map(|m| m.mp).collect();
    assert_eq!(mp, [100, 101]);
    assert_eq!(src.load_cache().unwrap().mileposts, c.mileposts);
    let asked = h.join().unwrap();
    assert!(asked[2].contains("resultOffset=2"), "{asked:?}");
    // the position itself is in no request
    assert!(!asked
        .iter()
        .any(|a| a.contains("40.61") || a.contains("100.52")));
    std::fs::remove_dir_all(src.cache.parent().unwrap()).unwrap();
}

#[test]
fn an_error_or_missing_rows_change_no_copy() {
    let one = json!({"features": [row(1, 100, 40.6, -100.5)]}).to_string();
    let count = |n: u32| json!({ "count": n }).to_string();
    let (url, h) = server(vec![
        (200, count(1)),
        (200, one.clone()),
        (
            200,
            json!({"error": {"code": 400, "message": "no"}}).to_string(),
        ),
        (200, count(2)),
        (200, one),
        (200, json!({"features": []}).to_string()),
    ]);
    let src = source(url, "missing");
    src.fetch(vec![], Duration::ZERO).unwrap();
    let e = src.fetch(vec![], Duration::ZERO).unwrap_err().to_string();
    assert!(e.contains("400"), "{e}");
    let e = src.fetch(vec![], Duration::ZERO).unwrap_err().to_string();
    assert!(e.contains("not complete: 1 of 2"), "{e}");
    assert_eq!(src.load_cache().unwrap().mileposts.len(), 1);
    h.join().unwrap();
    std::fs::remove_dir_all(src.cache.parent().unwrap()).unwrap();
}
