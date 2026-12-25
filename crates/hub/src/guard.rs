//! Which web pages may use the hub: the host names that it answers to, the `Origin` of a live
//! socket, and the security headers of the answers.

use crate::St;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the pages load: their own files, map images of the three map servers (`js/map.js`), and the
/// rail map and the ZIP codes of "What can I hear?" (`js/coverage-model.js`). The styles in the HTML that the pages
/// make need `unsafe-inline`; scripts come from files only.
const PAGE_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: https://tile.openstreetmap.org https://basemaps.cartocdn.com https://server.arcgisonline.com; \
connect-src 'self' https://services.arcgis.com https://tigerweb.geo.census.gov; object-src 'none'; base-uri 'none'; form-action 'self'";

/// The name of `host[:port]` in small letters, without the port.
fn name_of(host: &str) -> String {
    let h = host.trim();
    let name = match h.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => h.split(':').next().unwrap_or_default(),
    };
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// `FREDHUB_ALLOWED_HOSTS`: names, separated with commas.
pub fn parse_hosts(s: &str) -> anyhow::Result<Vec<String>> {
    let names = s.split(',').map(str::trim).filter(|n| !n.is_empty());
    names
        .map(|n| {
            anyhow::ensure!(
                !n.contains('/') && !n.contains(char::is_whitespace) && !name_of(n).is_empty(),
                "FREDHUB_ALLOWED_HOSTS: names such as fredhub.example.com, without https://, not {n}"
            );
            Ok(name_of(n))
        })
        .collect()
}

fn get<'a>(h: &'a HeaderMap, key: &str) -> Option<&'a str> {
    h.get(key).and_then(|v| v.to_str().ok())
}

/// Whether the hub answers a request for this `Host`. An attack that points a foreign name at the
/// address of the hub always has a name, so an IP address is always good.
fn host_allowed(host: Option<&str>, allowed: &[String]) -> bool {
    let Some(name) = host.map(name_of) else {
        return true; // no browser leaves it out
    };
    allowed.is_empty()
        || name == "localhost"
        || name.parse::<std::net::IpAddr>().is_ok()
        || allowed.contains(&name)
}

/// Whether a page of this `Origin` may open a live socket: a page of the hub itself. Browsers do not
/// protect sockets like other requests, so any web site could read them. A program that is not a
/// browser sends no `Origin`.
///
/// Only the names must agree and not the ports: some proxies leave the port out. A proxy that changes
/// `Host` can give the first one in `X-Forwarded-Host`, which a page cannot set for a socket.
pub fn origin_allowed(h: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = h.get(header::ORIGIN) else {
        return true;
    };
    let Some((_, host)) = origin.to_str().ok().and_then(|o| o.split_once("://")) else {
        return false; // "null": a file, or a page without rights
    };
    let name = name_of(host);
    let forwarded = get(h, "x-forwarded-host").and_then(|v| v.split(',').next());
    !name.is_empty()
        && (allowed.contains(&name)
            || get(h, "host").map(name_of).as_ref() == Some(&name)
            || forwarded.map(name_of).as_ref() == Some(&name))
}

/// Write `text` to the log, one line a minute at most.
pub fn log_refused(text: impl FnOnce() -> String) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.map_or(true, |t| t.elapsed() >= Duration::from_secs(60)) {
        *last = Some(Instant::now());
        eprintln!("fredhub: {}", text());
    }
}

/// For the log: a header that anyone can send, short and without control characters.
pub fn shown(v: Option<&HeaderValue>) -> String {
    let s = String::from_utf8_lossy(v.map(HeaderValue::as_bytes).unwrap_or_default()).into_owned();
    s.chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect::<String>()
}

/// Around every route.
pub async fn layer(State(st): State<St>, req: Request, next: Next) -> Response {
    let h = req.headers();
    if !host_allowed(get(h, "host"), &st.cfg.allowed_hosts) {
        log_refused(|| {
            format!(
                "request for the name {:?} refused: it is not in FREDHUB_ALLOWED_HOSTS",
                shown(h.get(header::HOST))
            )
        });
        return (
            StatusCode::MISDIRECTED_REQUEST,
            "this name is not in FREDHUB_ALLOWED_HOSTS\n",
        )
            .into_response();
    }
    let page = matches!(req.uri().path(), "/" | "/index.html");
    let mut r = next.run(req).await;
    let out = r.headers_mut();
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if page {
        out.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(PAGE_POLICY),
        );
        // OpenStreetMap wants to know the site that shows its map, so not `no-referrer`
        out.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(v: &[(&'static str, &str)]) -> HeaderMap {
        v.iter()
            .map(|(k, v)| {
                (
                    axum::http::HeaderName::from_static(k),
                    HeaderValue::from_str(v).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn hosts() {
        let list = parse_hosts(" fredhub.example.com, Hub:8083 ,").unwrap();
        assert_eq!(list, ["fredhub.example.com", "hub"]);
        assert!(parse_hosts("https://fredhub.example.com").is_err());
        assert!(parse_hosts("").unwrap().is_empty());
        let ok = |h: &str| host_allowed(Some(h), &list);
        for h in [
            "fredhub.example.com",
            "FREDHUB.example.com:443",
            "fredhub.example.com.",
            "hub:8083",
            "localhost:8080",
            "127.0.0.1:8080",
            "192.0.2.7",
            "[2001:db8::1]:8083",
        ] {
            assert!(ok(h), "{h}");
        }
        for h in [
            "evil.example",
            "evil.example:8083",
            "fredhub.example.com.evil.example",
            "",
        ] {
            assert!(!ok(h), "{h}");
        }
        assert!(host_allowed(None, &list) && host_allowed(Some("evil.example"), &[]));
    }

    #[test]
    fn origins() {
        let ok = |v: &[(&'static str, &str)]| origin_allowed(&headers(v), &[]);
        // no browser
        assert!(ok(&[("host", "hub:8083")]));
        // direct, and behind proxies: the name stays, the port goes, or only X-Forwarded-Host has it
        assert!(ok(&[("host", "hub:8083"), ("origin", "http://hub:8083")]));
        assert!(ok(&[
            ("host", "192.0.2.7:8083"),
            ("origin", "http://192.0.2.7:8083")
        ]));
        assert!(ok(&[
            ("host", "fredhub.example.com"),
            ("origin", "https://fredhub.example.com:8443")
        ]));
        assert!(ok(&[
            ("host", "fredhub:8080"),
            ("x-forwarded-host", "fredhub.example.com"),
            ("origin", "https://fredhub.example.com")
        ]));
        assert!(ok(&[
            ("host", "[2001:db8::1]:8083"),
            ("origin", "http://[2001:db8::1]:8083")
        ]));
        // other sites
        for o in [
            "https://evil.example",
            "null",
            "file://",
            "https://hub.evil.example",
        ] {
            assert!(!ok(&[("host", "hub:8083"), ("origin", o)]), "{o}");
        }
        // a proxy that changes the name and does not tell it: the setting helps
        let h = headers(&[
            ("host", "fredhub:8080"),
            ("origin", "https://fredhub.example.com"),
        ]);
        assert!(!origin_allowed(&h, &[]));
        assert!(origin_allowed(&h, &["fredhub.example.com".into()]));
    }
}
