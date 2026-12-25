//! `POST /api/place`: the position of a street address in the United States, for the page "What can I
//! hear?". The address service of the U.S. Census Bureau sends no CORS header, so a browser cannot ask
//! it, and the hub does. The hub does not store an address and does not write it to the log.

use crate::{guard, St};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CENSUS_URL: &str = "https://geocoding.geo.census.gov/geocoder/locations/onelineaddress";
const MAX_CHARS: usize = 200;
/// One request at a time, at most one a second: each visitor of the hub can start one.
static TURN: Mutex<Option<Instant>> = Mutex::new(None);
const PAUSE: Duration = Duration::from_secs(1);

/// Do `work` if it is its turn. None: another one runs, or ended just now.
fn in_turn<T>(turn: &Mutex<Option<Instant>>, work: impl FnOnce() -> T) -> Option<T> {
    let mut last = turn.try_lock().ok()?;
    if last.is_some_and(|t| t.elapsed() < PAUSE) {
        return None;
    }
    let r = work();
    *last = Some(Instant::now());
    Some(r)
}

#[derive(Deserialize)]
pub struct Ask {
    address: String,
}

/// The address in one line, if it can be one.
fn clean(s: &str) -> Option<&str> {
    let s = s.trim();
    let ok = !s.is_empty() && s.chars().count() <= MAX_CHARS && !s.chars().any(char::is_control);
    ok.then_some(s)
}

/// The best match in the answer of the service. None: it does not know the address.
fn best(v: &Value) -> anyhow::Result<Option<Value>> {
    let all = v["result"]["addressMatches"].as_array();
    let Some(m) = all
        .ok_or_else(|| anyhow::anyhow!("no list of matches"))?
        .first()
    else {
        return Ok(None);
    };
    let c = &m["coordinates"];
    match (c["y"].as_f64(), c["x"].as_f64()) {
        (Some(lat), Some(lon)) => Ok(Some(
            json!({"lat": lat, "lon": lon, "matched": m["matchedAddress"]}),
        )),
        _ => anyhow::bail!("a match without a position"),
    }
}

fn look_up(url: &str, address: &str) -> anyhow::Result<Option<Value>> {
    let r = ureq::get(url)
        .set("User-Agent", concat!("fredhub/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .query("address", address)
        .query("benchmark", "Public_AR_Current")
        .query("format", "json")
        .call()
        .map_err(crate::crossings::no_address)?;
    best(&r.into_json()?)
}

pub async fn api_place(State(st): State<St>, h: HeaderMap, Json(q): Json<Ask>) -> Response {
    if !guard::origin_allowed(&h, &st.cfg.allowed_hosts) {
        return (StatusCode::FORBIDDEN, "only for the pages of this hub\n").into_response();
    }
    if st.cfg.map_off {
        return (StatusCode::NOT_FOUND, "the map is off\n").into_response();
    }
    let Some(address) = clean(&q.address).map(str::to_owned) else {
        return (StatusCode::BAD_REQUEST, "address: 1 to 200 characters\n").into_response();
    };
    let r =
        tokio::task::spawn_blocking(move || in_turn(&TURN, || look_up(CENSUS_URL, &address))).await;
    match r {
        Ok(Some(Ok(Some(v)))) => Json(v).into_response(),
        Ok(Some(Ok(None))) => (StatusCode::NOT_FOUND, "address not found\n").into_response(),
        Ok(None) => (StatusCode::TOO_MANY_REQUESTS, "busy\n").into_response(),
        Ok(Some(Err(e))) => {
            guard::log_refused(|| format!("address service: {e}"));
            (StatusCode::BAD_GATEWAY, "no answer\n").into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_match_of_the_answer() {
        let v = json!({"result": {"addressMatches": [
            {"coordinates": {"x": -100.0, "y": 40.0}, "matchedAddress": "1 MAIN ST, EXAMPLE CITY"},
            {"coordinates": {"x": -101.0, "y": 41.0}, "matchedAddress": "1 MAIN ST, HILLTOP"}]}});
        let p = best(&v).unwrap().unwrap();
        assert_eq!(p["lat"], 40.0);
        assert_eq!(p["lon"], -100.0);
        assert_eq!(p["matched"], "1 MAIN ST, EXAMPLE CITY");
        let none = json!({"result": {"addressMatches": []}});
        assert!(best(&none).unwrap().is_none());
        assert!(best(&json!({"errors": ["x"]})).is_err());
    }

    #[test]
    fn one_request_at_a_time_and_one_a_second() {
        let turn = Mutex::new(None);
        assert_eq!(in_turn(&turn, || in_turn(&turn, || 1)), Some(None));
        assert_eq!(in_turn(&turn, || 1), None);
        *turn.lock().unwrap() = Instant::now().checked_sub(PAUSE);
        assert_eq!(in_turn(&turn, || 1), Some(1));
    }

    #[test]
    fn an_error_does_not_tell_the_address() {
        let e = look_up("http://127.0.0.1:9/", "1 Main St").unwrap_err();
        assert!(!format!("{e:#}").contains("Main"), "{e:#}");
    }

    #[tokio::test]
    async fn refused_before_a_request_goes_out() {
        let st = crate::tests::state("");
        let ask = |h: HeaderMap, a: &str| {
            let q = Json(Ask { address: a.into() });
            let st = st.clone();
            async move { api_place(State(st), h, q).await.status() }
        };
        let mut other = HeaderMap::new();
        other.insert("host", "hub:8083".parse().unwrap());
        other.insert("origin", "https://evil.example".parse().unwrap());
        assert_eq!(ask(other, "1 Main St").await, StatusCode::FORBIDDEN);
        for a in ["", " ", "a\nb", &"x".repeat(MAX_CHARS + 1)] {
            assert_eq!(ask(HeaderMap::new(), a).await, StatusCode::BAD_REQUEST);
        }
    }
}
