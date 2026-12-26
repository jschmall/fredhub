//! The optional web port (`FREDD_HTTP`): `/metrics`, `/healthz` and `/api/messages`.
//!
//! A small HTTP server on the standard library. It only reads: GET and HEAD, one request for each
//! connection, few connections at a time, and a time limit for each. The decoder never waits for a
//! client: it holds the lock only to store a message, and an answer is made from a copy.

use crate::watchdog::Heartbeat;
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The message types that `/api/messages` can have.
const TYPES: [&str; 6] = ["eot", "hot", "dpu", "probe", "itc", "itc_packet"];
/// Messages to keep of each type: the busy ITC packets do not push out the rare beacons.
const KEEP: usize = 500;
const DEFAULT_LIMIT: usize = 100;
/// Connections at the same time. More are closed without an answer.
const MAX_CONNECTIONS: usize = 16;
/// A request must be complete, and an answer taken, in this time.
const CLIENT_TIME: Duration = Duration::from_secs(10);
const MAX_REQUEST: usize = 8 * 1024;
/// No progress of the decoder for this long: not healthy. A block of samples takes much less.
const STALLED: Duration = Duration::from_secs(15);

/// What the input does, for `/healthz`.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum State {
    Starting,
    Ok,
    Reconnecting,
    Disabled,
}

const STATES: [State; 4] = [
    State::Starting,
    State::Ok,
    State::Reconnecting,
    State::Disabled,
];

struct Kept {
    /// Goes up with each message, also over a restart of fredd: see [`Store::next_id`].
    id: u64,
    line: Arc<str>,
}

#[derive(Default)]
struct OfType {
    total: u64,
    last_s: f64,
    kept: VecDeque<Kept>,
}

#[derive(Default)]
struct Store {
    last_id: u64,
    types: BTreeMap<&'static str, OfType>,
    /// The last stats message of each channel, and when it came (Unix time, s).
    stats: BTreeMap<String, (f64, Value)>,
}

/// The parts of a message that the web port needs.
#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: String,
}

fn unix_s() -> f64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH);
    (t.unwrap_or_default().as_secs_f64() * 1000.0).round() / 1000.0
}

impl Store {
    /// The time in ms, or one more than the last id. So a client that asks for "newer than id"
    /// gets the right messages after a restart of fredd too.
    fn next_id(&mut self, now_s: f64) -> u64 {
        self.last_id = (self.last_id + 1).max((now_s * 1000.0) as u64);
        self.last_id
    }

    fn add(&mut self, line: &str, now_s: f64) {
        let Ok(Head { kind }) = serde_json::from_str(line) else {
            return;
        };
        if kind == "stats" {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                let channel = v["channel"].as_str().unwrap_or_default().to_string();
                self.stats.insert(channel, (now_s, v));
            }
            return;
        }
        let Some(kind) = TYPES.into_iter().find(|t| *t == kind) else {
            return;
        };
        let id = self.next_id(now_s);
        let t = self.types.entry(kind).or_default();
        t.total += 1;
        t.last_s = now_s;
        if t.kept.len() == KEEP {
            t.kept.pop_front();
        }
        t.kept.push_back(Kept {
            id,
            line: line.into(),
        });
    }

    /// The messages in the order in which they came, and the `next` for the following request.
    /// Without `after` the newest `limit`; with it the first `limit` that are newer than `after`.
    fn messages(&self, q: &Query) -> (Vec<Arc<str>>, u64) {
        // an id from the future: the clock went back since then
        let after = q.after.filter(|a| *a <= self.last_id);
        let mut found: Vec<&Kept> = self
            .types
            .iter()
            .filter(|(t, _)| q.types.is_empty() || q.types.contains(t))
            .flat_map(|(_, t)| &t.kept)
            .filter(|k| after.map_or(true, |a| k.id > a))
            .collect();
        found.sort_unstable_by_key(|k| k.id);
        let mut next = self.last_id;
        if found.len() > q.limit {
            if q.after.is_some() {
                found.truncate(q.limit);
                next = found[q.limit - 1].id;
            } else {
                found.drain(..found.len() - q.limit);
            }
        }
        (found.iter().map(|k| k.line.clone()).collect(), next)
    }
}

/// The parameters of `/api/messages`.
#[derive(Debug, PartialEq)]
struct Query {
    types: Vec<&'static str>,
    after: Option<u64>,
    limit: usize,
}

impl Query {
    fn parse(query: &str) -> Result<Self, String> {
        let mut q = Query {
            types: Vec::new(),
            after: None,
            limit: DEFAULT_LIMIT,
        };
        for (k, v) in query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| p.split_once('=').unwrap_or((p, "")))
        {
            match k {
                "type" => {
                    for t in v.replace("%2C", ",").replace("%2c", ",").split(',') {
                        let known = TYPES.into_iter().find(|k| *k == t);
                        q.types.push(
                            known.ok_or_else(|| format!("type must be of {}", TYPES.join(", ")))?,
                        );
                    }
                }
                "after" => {
                    q.after = Some(v.parse().map_err(|_| "after must be a number")?);
                }
                "limit" => {
                    let n: usize = v.parse().map_err(|_| "limit must be a number")?;
                    q.limit = n.clamp(1, KEEP);
                }
                _ => return Err("the parameters are type, after and limit".into()),
            }
        }
        Ok(q)
    }
}

/// What the decoder tells the web port.
pub struct Web {
    store: Mutex<Store>,
    state: AtomicU8,
    heartbeat: Heartbeat,
    /// The input can wait for data as long as it likes (files, stdin).
    may_wait: bool,
    started: Instant,
    station: Option<String>,
    name: Option<String>,
}

impl Web {
    pub fn new(
        heartbeat: Heartbeat,
        may_wait: bool,
        station: Option<String>,
        name: Option<String>,
    ) -> Arc<Self> {
        Arc::new(Web {
            store: Mutex::default(),
            state: AtomicU8::new(State::Starting as u8),
            heartbeat,
            may_wait,
            started: Instant::now(),
            station,
            name,
        })
    }

    /// Open the port and answer from threads of its own.
    pub fn listen(self: &Arc<Self>, addr: &str) -> Result<SocketAddr> {
        let listener = TcpListener::bind(addr)
            .with_context(|| format!("FREDD_HTTP: cannot open '{addr}' (example: 0.0.0.0:8081)"))?;
        let local = listener.local_addr()?;
        let web = self.clone();
        std::thread::Builder::new()
            .name("fredd-http".into())
            .spawn(move || web.accept(listener))?;
        Ok(local)
    }

    fn accept(self: Arc<Self>, listener: TcpListener) {
        let open = Arc::new(AtomicUsize::new(0));
        for conn in listener.incoming() {
            let Ok(conn) = conn else {
                // for example no more file handles: do not spin
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let slot = Slot::take(&open);
            if open.load(Ordering::Relaxed) > MAX_CONNECTIONS {
                continue;
            }
            let web = self.clone();
            // no thread to be had: the connection closes
            let _ = std::thread::Builder::new()
                .name("fredd-http-conn".into())
                .spawn(move || {
                    let _slot = slot;
                    let _ = web.serve(conn);
                });
        }
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A message or a stats message, as it goes to the other outputs.
    pub fn send(&self, line: &str) {
        self.store().add(line, unix_s());
    }

    pub fn set_state(&self, s: State) {
        self.state.store(s as u8, Ordering::Relaxed);
    }

    /// Whether fredd does what it should, and the word for it.
    fn health(&self) -> (bool, &'static str) {
        match STATES[self.state.load(Ordering::Relaxed) as usize] {
            State::Starting => (false, "starting"),
            State::Reconnecting => (false, "reconnecting"),
            State::Disabled => (true, "disabled"),
            State::Ok if !self.may_wait && self.heartbeat.age() > STALLED => (false, "stalled"),
            State::Ok => (true, "ok"),
        }
    }

    fn serve(&self, mut conn: TcpStream) -> std::io::Result<()> {
        let until = Instant::now() + CLIENT_TIME;
        let Some(head) = read_head(&mut conn, until)? else {
            return Ok(());
        };
        let mut words = head.lines().next().unwrap_or_default().split(' ');
        let (method, target) = (
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
        );
        let a = if method == "GET" || method == "HEAD" {
            self.answer(target)
        } else {
            Answer::error("405 Method Not Allowed", "only GET")
        };
        let mut out = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
             X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            a.status,
            a.content_type,
            a.body.len()
        );
        if method != "HEAD" {
            out += &a.body;
        }
        let mut rest = out.as_bytes();
        while !rest.is_empty() {
            conn.set_write_timeout(Some(left(until)?))?;
            let n = conn.write(rest)?;
            if n == 0 {
                break;
            }
            rest = &rest[n..];
        }
        Ok(())
    }

    fn answer(&self, target: &str) -> Answer {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        match path {
            "/metrics" => Answer {
                status: "200 OK",
                content_type: "text/plain; version=0.0.4; charset=utf-8",
                body: self.metrics(),
            },
            "/healthz" => {
                let (good, word) = self.health();
                Answer {
                    status: if good {
                        "200 OK"
                    } else {
                        "503 Service Unavailable"
                    },
                    content_type: "text/plain; charset=utf-8",
                    body: format!("{word}\n"),
                }
            }
            "/api/messages" => match Query::parse(query) {
                Ok(q) => {
                    let (lines, next) = self.store().messages(&q);
                    // the lines are JSON already
                    Answer::json(
                        "200 OK",
                        format!("{{\"next\":{next},\"messages\":[{}]}}\n", lines.join(",")),
                    )
                }
                Err(e) => Answer::error("400 Bad Request", &e),
            },
            _ => Answer::error(
                "404 Not Found",
                "the paths are /metrics, /healthz and /api/messages",
            ),
        }
    }

    fn metrics(&self) -> String {
        let mut m = Metrics::default();
        let (good, _) = self.health();
        let info = [
            ("version", env!("CARGO_PKG_VERSION")),
            ("station", self.station.as_deref().unwrap_or_default()),
            ("name", self.name.as_deref().unwrap_or_default()),
        ];
        m.family("fredd_info", "gauge", "Version and names of this fredd.");
        m.value("fredd_info", &info, 1.0);
        m.family("fredd_healthy", "gauge", "1 = as /healthz with answer 200.");
        m.value("fredd_healthy", &[], good as u8 as f64);
        let on = self.state.load(Ordering::Relaxed) != State::Disabled as u8;
        m.family(
            "fredd_enabled",
            "gauge",
            "1 = decoding, 0 = switched off (FREDD_ENABLED=false).",
        );
        m.value("fredd_enabled", &[], on as u8 as f64);
        m.family("fredd_uptime_seconds", "gauge", "Time since fredd started.");
        m.value(
            "fredd_uptime_seconds",
            &[],
            self.started.elapsed().as_secs() as f64,
        );

        let store = self.store();
        m.family(
            "fredd_messages_total",
            "counter",
            "Messages sent to the outputs, by type.",
        );
        for t in TYPES {
            let n = store.types.get(t).map_or(0, |t| t.total);
            m.value("fredd_messages_total", &[("type", t)], n as f64);
        }
        m.family(
            "fredd_last_message_timestamp_seconds",
            "gauge",
            "Time of the newest message, by type.",
        );
        for (t, of) in &store.types {
            m.value(
                "fredd_last_message_timestamp_seconds",
                &[("type", t)],
                of.last_s,
            );
        }
        // a disabled fredd has a report without a channel
        let channels: Vec<_> = store.stats.iter().filter(|(c, _)| !c.is_empty()).collect();
        m.family(
            "fredd_last_report_timestamp_seconds",
            "gauge",
            "Time of the last status report, from which the next values are.",
        );
        for (c, (at, _)) in &channels {
            m.value(
                "fredd_last_report_timestamp_seconds",
                &[("channel", c)],
                *at,
            );
        }
        for (field, name, kind, help) in FIELDS {
            let values: Vec<_> = channels
                .iter()
                .filter_map(|(c, (_, v))| Some((c, v[field].as_f64()?)))
                .collect();
            if values.is_empty() {
                continue;
            }
            m.family(name, kind, help);
            for (c, v) in values {
                m.value(name, &[("channel", c)], v);
            }
        }
        m.0
    }
}

/// Fields of a stats message and their metrics.
const FIELDS: [(&str, &str, &str, &str); 12] = [
    (
        "realtime",
        "fredd_realtime_ratio",
        "gauge",
        "Seconds of signal for each second in the last interval (1.0 = no gaps).",
    ),
    (
        "power_mean_dbfs",
        "fredd_power_mean_dbfs",
        "gauge",
        "Mean channel power in the last interval.",
    ),
    (
        "power_peak_dbfs",
        "fredd_power_peak_dbfs",
        "gauge",
        "Highest channel power of 10 ms in the last interval.",
    ),
    (
        "frames",
        "fredd_frames_total",
        "counter",
        "Decoded frames or packets.",
    ),
    (
        "syncs",
        "fredd_syncs_total",
        "counter",
        "Start words seen, also from noise.",
    ),
    (
        "bch_failed",
        "fredd_bch_failed_total",
        "counter",
        "Frames that failed the check (EOT, HOT, DPU).",
    ),
    (
        "itc_crc_fail",
        "fredd_itc_crc_failed_total",
        "counter",
        "ITC packets that failed the check.",
    ),
    (
        "itc_offset_hz",
        "fredd_itc_offset_hz",
        "gauge",
        "Mean carrier offset of the last ITC beacons.",
    ),
    (
        "overflows",
        "fredd_overflows_total",
        "counter",
        "Times that samples were lost, 0.1 s or more at a time.",
    ),
    // it can go down a little, so it is no counter
    (
        "lost_s",
        "fredd_lost_seconds",
        "gauge",
        "All the lost time since the start. An estimate.",
    ),
    (
        "reconnects",
        "fredd_reconnects_total",
        "counter",
        "Times that the SDR was closed and opened again.",
    ),
    (
        "cpu_pct",
        "fredd_cpu_percent",
        "gauge",
        "Processor time of this fredd, in percent of one core.",
    ),
];

/// Prometheus text format 0.0.4.
#[derive(Default)]
struct Metrics(String);

impl Metrics {
    fn family(&mut self, name: &str, kind: &str, help: &str) {
        self.0 += &format!("# HELP {name} {help}\n# TYPE {name} {kind}\n");
    }

    fn value(&mut self, name: &str, labels: &[(&str, &str)], v: f64) {
        self.0 += name;
        if !labels.is_empty() {
            let l: Vec<String> = labels
                .iter()
                .map(|(k, v)| {
                    let v = v
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"")
                        .replace('\n', "\\n");
                    format!("{k}=\"{v}\"")
                })
                .collect();
            self.0 += &format!("{{{}}}", l.join(","));
        }
        self.0 += &format!(" {v}\n");
    }
}

struct Answer {
    status: &'static str,
    content_type: &'static str,
    body: String,
}

impl Answer {
    fn json(status: &'static str, body: String) -> Self {
        Answer {
            status,
            content_type: "application/json",
            body,
        }
    }

    fn error(status: &'static str, text: &str) -> Self {
        Self::json(status, format!("{}\n", json!({ "error": text })))
    }
}

/// One of the connections that are open.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Self {
        open.fetch_add(1, Ordering::Relaxed);
        Slot(open.clone())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn left(until: Instant) -> std::io::Result<Duration> {
    let d = until.saturating_duration_since(Instant::now());
    if d.is_zero() {
        return Err(std::io::ErrorKind::TimedOut.into());
    }
    Ok(d)
}

/// The request up to the empty line. `None`: too long, or the client closed the connection.
fn read_head(conn: &mut TcpStream, until: Instant) -> std::io::Result<Option<String>> {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        conn.set_read_timeout(Some(left(until)?))?;
        let n = conn.read(&mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&buf[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(Some(String::from_utf8_lossy(&head).into_owned()));
        }
        if head.len() > MAX_REQUEST {
            return Ok(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web() -> Arc<Web> {
        Web::new(Heartbeat::new(), false, Some("my \"st\"".into()), None)
    }

    fn query(q: &str) -> Query {
        Query::parse(q).unwrap()
    }

    fn numbers(lines: &[Arc<str>]) -> Vec<u64> {
        lines
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap()["n"].as_u64())
            .map(Option::unwrap)
            .collect()
    }

    #[test]
    fn a_client_that_polls_gets_each_message_once() {
        let mut s = Store::default();
        for n in 0..7 {
            let t = if n % 2 == 0 { "eot" } else { "hot" };
            s.add(&format!(r#"{{"type":"{t}","n":{n}}}"#), 1000.0);
        }
        // the newest ones, the oldest of them first
        let (m, next) = s.messages(&query("limit=3"));
        assert_eq!(numbers(&m), [4, 5, 6]);
        assert!(s.messages(&query(&format!("after={next}"))).0.is_empty());
        // more than the limit: `next` goes on without a gap
        let (m, next) = s.messages(&query("after=0&limit=4"));
        assert_eq!(numbers(&m), [0, 1, 2, 3]);
        let (m, next) = s.messages(&query(&format!("after={next}&limit=4")));
        assert_eq!(numbers(&m), [4, 5, 6]);
        // a restart: ids go on, because they start at the time
        let mut s = Store::default();
        s.add(r#"{"type":"eot","n":8}"#, 1001.0);
        let after = query(&format!("type=eot&after={next}"));
        assert_eq!(numbers(&s.messages(&after).0), [8]);
        // the clock went back: all of them, not none
        assert_eq!(numbers(&s.messages(&query("after=99999999")).0), [8]);
        assert_eq!(numbers(&s.messages(&query("type=hot%2Cdpu")).0), [0u64; 0]);
    }

    #[test]
    fn each_type_keeps_its_own_messages() {
        let mut s = Store::default();
        s.add(r#"{"type":"itc","n":1}"#, 1.0);
        for n in 0..KEEP + 9 {
            s.add(&format!(r#"{{"type":"itc_packet","n":{n}}}"#), 1.0);
        }
        s.add("no JSON", 1.0);
        s.add(r#"{"type":"new"}"#, 1.0);
        assert_eq!(numbers(&s.messages(&query("type=itc")).0), [1]);
        let (m, _) = s.messages(&query("type=itc_packet&limit=99999"));
        assert_eq!(m.len(), KEEP);
        assert_eq!(numbers(&m)[0], 9);
        assert_eq!(s.types["itc_packet"].total, KEEP as u64 + 9);
    }

    #[test]
    fn wrong_parameters_are_refused() {
        for q in ["type=x", "type=", "limit=a", "after=-1", "since=3"] {
            assert!(Query::parse(q).is_err(), "{q}");
        }
        assert_eq!(query("limit=0").limit, 1);
    }

    #[test]
    fn metrics_have_the_values_of_the_last_report() {
        let w = web();
        w.set_state(State::Ok);
        w.send(r#"{"type":"stats","channel":"eot","frames":1,"realtime":0.5,"lost_s":null}"#);
        w.send(r#"{"type":"stats","channel":"eot","frames":3,"realtime":0.998,"lost_s":null}"#);
        w.send(r#"{"type":"eot"}"#);
        let m = w.metrics();
        for line in [
            "fredd_frames_total{channel=\"eot\"} 3",
            "fredd_realtime_ratio{channel=\"eot\"} 0.998",
            "fredd_messages_total{type=\"eot\"} 1",
            "fredd_messages_total{type=\"dpu\"} 0",
            "fredd_healthy 1",
        ] {
            assert!(m.lines().any(|l| l == line), "{line} not in {m}");
        }
        assert!(m.contains("station=\"my \\\"st\\\"\""), "{m}");
        assert!(!m.contains("fredd_lost_seconds"), "{m}");
    }

    #[test]
    fn health_follows_the_input() {
        let w = web();
        assert_eq!(w.health(), (false, "starting"));
        w.heartbeat.beat();
        w.set_state(State::Ok);
        assert_eq!(w.health(), (true, "ok"));
        w.set_state(State::Reconnecting);
        assert_eq!(w.health(), (false, "reconnecting"));
        w.set_state(State::Disabled);
        assert_eq!(w.health(), (true, "disabled"));
    }

    #[test]
    fn slow_clients_do_not_stop_others() {
        let w = web();
        let addr = w.listen("127.0.0.1:0").unwrap();
        let ask = |request: &str| {
            let mut c = TcpStream::connect(addr).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            // the server can close a connection over the limit before this is written
            let _ = c.write_all(request.as_bytes());
            let mut s = String::new();
            let _ = c.read_to_string(&mut s);
            s
        };
        let mut silent: Vec<TcpStream> = (0..MAX_CONNECTIONS - 1)
            .map(|_| TcpStream::connect(addr).unwrap())
            .collect();
        let get = "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n";
        assert!(ask(get).starts_with("HTTP/1.1 503 "));
        std::thread::sleep(Duration::from_millis(100));
        // one over the limit gets no answer; when others leave, there is place again
        silent.push(TcpStream::connect(addr).unwrap());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(ask(get), "");
        silent.clear();
        std::thread::sleep(Duration::from_millis(100));
        assert!(ask(get).ends_with("\r\n\r\nstarting\n"));
        assert!(ask("POST /healthz HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405 "));
        let head = ask("HEAD /healthz HTTP/1.1\r\n\r\n");
        assert!(head.contains("Content-Length: 9\r\n") && head.ends_with("\r\n\r\n"));
        assert!(ask("GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404 "));
        assert!(ask("GET /api/messages?limit=x HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400 "));
    }
}
