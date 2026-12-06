//! fredhub: receive fredd JSON over UDP, store it, serve a web UI.

mod db;

use anyhow::{Context, Result};
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use clap::Parser;
use db::Db;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::UdpSocket;
use tokio::sync::broadcast;

#[derive(Parser, Debug)]
#[command(name = "fredhub", version, about = "Web hub for fredd EOT frames")]
struct Args {
    /// UDP address to receive fredd JSON on.
    #[arg(long, env = "FREDHUB_UDP", default_value = "0.0.0.0:5550")]
    udp: String,
    /// HTTP listen address.
    #[arg(long, env = "FREDHUB_HTTP", default_value = "0.0.0.0:8080")]
    http: String,
    /// SQLite database path.
    #[arg(long, env = "FREDHUB_DB", default_value = "fredhub.sqlite")]
    db: String,
    /// Seconds between frames of one unit that still count as the same train pass.
    #[arg(long, env = "FREDHUB_PASS_GAP", default_value_t = 120)]
    pass_gap: i64,
    /// Delete passes older than this many days (0 = keep forever).
    #[arg(long, env = "FREDHUB_RETENTION_DAYS", default_value_t = 365)]
    retention_days: i64,
    /// Probe the running hub's /healthz on --http and exit 0 if it answers (container healthcheck).
    #[arg(long)]
    healthcheck: bool,
}

fn healthcheck(http: &str) -> Result<()> {
    use std::io::{Read, Write};
    let port = http.rsplit_once(':').map(|(_, p)| p).unwrap_or("8080");
    let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    anyhow::ensure!(
        resp.starts_with("HTTP/1.0 200") || resp.starts_with("HTTP/1.1 200"),
        "unhealthy: {}",
        resp.lines().next().unwrap_or("")
    );
    Ok(())
}

struct AppState {
    db: Mutex<Db>,
    live: broadcast::Sender<String>,
    received: AtomicU64,
    rejected: AtomicU64,
    /// Latest stats message per decoder (keyed by station, else input), with receive time.
    decoders: Mutex<BTreeMap<String, (i64, Value)>>,
}

type St = Arc<AppState>;

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    if args.healthcheck {
        return healthcheck(&args.http);
    }
    let db = Db::open(&args.db, args.pass_gap * 1000)
        .with_context(|| format!("open database {}", args.db))?;
    let (live, _) = broadcast::channel(256);
    let state: St = Arc::new(AppState {
        db: Mutex::new(db),
        live,
        received: AtomicU64::new(0),
        rejected: AtomicU64::new(0),
        decoders: Mutex::new(BTreeMap::new()),
    });

    let sock = UdpSocket::bind(&args.udp)
        .await
        .with_context(|| format!("bind udp {}", args.udp))?;
    tokio::spawn(ingest(sock, state.clone()));
    if args.retention_days > 0 {
        tokio::spawn(prune_loop(state.clone(), args.retention_days));
    }

    let app = Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../static/index.html")) }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript")],
                    include_str!("../static/app.js"),
                )
            }),
        )
        .route("/api/frames", get(api_frames))
        .route("/api/passes", get(api_passes))
        .route("/api/bursts", get(api_bursts))
        .route("/api/passes/{id}", get(api_pass))
        .route("/api/units", get(api_units))
        .route("/api/units/{addr}", get(api_unit))
        .route("/api/stats", get(api_stats))
        .route("/api/probe", get(api_probe))
        .route("/api/decoders", get(api_decoders))
        .route("/api/live", get(api_live))
        .route("/metrics", get(metrics))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(&args.http)
        .await
        .with_context(|| format!("bind http {}", args.http))?;
    eprintln!(
        "fredhub {}: udp {} http {} db {}",
        env!("CARGO_PKG_VERSION"),
        args.udp,
        args.http,
        args.db
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("signal handler");
    tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
}

/// Accept one datagram = one JSON line (or several newline-separated lines).
async fn ingest(sock: UdpSocket, st: St) {
    let mut buf = vec![0u8; 65536];
    loop {
        let Ok(n) = sock.recv(&mut buf).await else {
            continue;
        };
        for line in String::from_utf8_lossy(&buf[..n])
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            let now = chrono::Utc::now().timestamp_millis();
            match parse(line) {
                Some(Incoming::Frame(msg)) => {
                    let res = st.db.lock().unwrap().insert(now, msg);
                    match res {
                        Ok(frame) => {
                            st.received.fetch_add(1, Ordering::Relaxed);
                            let _ = st
                                .live
                                .send(serde_json::to_string(&frame).unwrap_or_default());
                        }
                        Err(e) => eprintln!("fredhub: db insert failed: {e}"),
                    }
                }
                Some(Incoming::Probe(msg)) => {
                    let res = st.db.lock().unwrap().insert_probe(now, &msg);
                    match res {
                        Ok(_) => {
                            st.received.fetch_add(1, Ordering::Relaxed);
                            let out =
                                serde_json::json!({"kind": "probe", "ts_ms": now, "msg": msg});
                            let _ = st.live.send(out.to_string());
                        }
                        Err(e) => eprintln!("fredhub: db insert failed: {e}"),
                    }
                }
                Some(Incoming::Stats(msg)) => {
                    let key = decoder_key(&msg);
                    let out = serde_json::json!({"kind": "decoder", "key": key, "received_ms": now, "stats": msg});
                    st.decoders.lock().unwrap().insert(key, (now, msg));
                    let _ = st.live.send(out.to_string());
                }
                None => {
                    st.rejected.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

enum Incoming {
    /// A decoded EOT or HOT frame.
    Frame(Value),
    /// A frame found on a fredd probe channel (survey of unknown traffic).
    Probe(Value),
    Stats(Value),
}

/// Decoder name: station (else input), plus the channel when fredd runs several (EOT + HOT).
fn decoder_key(msg: &Value) -> String {
    let base = msg["station"]
        .as_str()
        .or(msg["input"].as_str())
        .unwrap_or("fredd");
    match msg["channel"].as_str() {
        Some(ch) if !ch.is_empty() => format!("{base} {ch}"),
        _ => base.to_string(),
    }
}

/// Accept fredd schema 1 EOT, HOT, probe and stats messages only.
fn parse(line: &str) -> Option<Incoming> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["schema"] != 1 {
        return None;
    }
    match v["type"].as_str()? {
        "eot" if v["eot"]["unit_addr"].is_u64() => Some(Incoming::Frame(v)),
        "hot" if v["hot"]["unit_addr"].is_u64() => Some(Incoming::Frame(v)),
        "probe"
            if v["freq_hz"].is_u64()
                && matches!(v["probe_as"].as_str(), Some(k @ ("eot" | "hot")) if v[k]["unit_addr"].is_u64()) =>
        {
            Some(Incoming::Probe(v))
        }
        "stats" if v["uptime_s"].is_u64() => Some(Incoming::Stats(v)),
        _ => None,
    }
}

async fn prune_loop(st: St, days: i64) {
    loop {
        let cutoff = chrono::Utc::now().timestamp_millis() - days * 86_400_000;
        if let Err(e) = st.db.lock().unwrap().prune(cutoff) {
            eprintln!("fredhub: prune failed: {e}");
        }
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    }
}

struct ApiError(anyhow::Error);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::INTERNAL_SERVER_ERROR, self.0.to_string()).into_response()
    }
}
impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}
type ApiResult<T> = Result<T, ApiError>;

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}
impl Limit {
    fn get(&self, default: i64) -> i64 {
        self.limit.unwrap_or(default).clamp(1, 1000)
    }
}

async fn api_frames(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let frames = st.db.lock().unwrap().recent_frames(q.get(100))?;
    Ok(Json(serde_json::to_value(frames)?))
}

async fn api_passes(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let passes = st.db.lock().unwrap().recent_passes(q.get(50))?;
    Ok(Json(serde_json::to_value(passes)?))
}

#[derive(Deserialize)]
struct PageQuery {
    page: Option<i64>,
    per_page: Option<i64>,
    /// "eot" (default) or "hot".
    kind: Option<String>,
}

/// Live page: the latest unit passes with frames of one kind (EOT or HOT), newest first,
/// each with its newest frames of that kind.
async fn api_bursts(State(st): State<St>, Query(q): Query<PageQuery>) -> ApiResult<Json<Value>> {
    let per_page = q.per_page.unwrap_or(10).clamp(1, 100);
    let page = q.page.unwrap_or(1).max(1);
    let kind = if q.kind.as_deref() == Some("hot") {
        "hot"
    } else {
        "eot"
    };
    let db = st.db.lock().unwrap();
    let total = db.pass_count_kind(kind)?;
    let mut groups = Vec::new();
    for (p, last_ms) in db.passes_page_kind(kind, per_page, (page - 1) * per_page)? {
        let frames = db.pass_frames_kind(p.id, kind, 200)?;
        groups.push(serde_json::json!({ "pass": p, "last_ms": last_ms, "frames": frames }));
    }
    Ok(Json(serde_json::json!({
        "page": page,
        "per_page": per_page,
        "total": total,
        "pages": ((total + per_page - 1) / per_page).max(1),
        "groups": groups,
    })))
}

async fn api_pass(State(st): State<St>, Path(id): Path<i64>) -> ApiResult<Response> {
    let db = st.db.lock().unwrap();
    let Some(pass) = db.pass(id)? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let frames = db.pass_frames(id)?;
    Ok(Json(serde_json::json!({ "pass": pass, "frames": frames })).into_response())
}

async fn api_units(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let units = st.db.lock().unwrap().units(q.get(200))?;
    Ok(Json(serde_json::to_value(units)?))
}

async fn api_unit(
    State(st): State<St>,
    Path(addr): Path<i64>,
    Query(q): Query<Limit>,
) -> ApiResult<Json<Value>> {
    let passes = st.db.lock().unwrap().unit_passes(addr, q.get(100))?;
    Ok(Json(
        serde_json::json!({ "unit_addr": addr, "passes": passes }),
    ))
}

async fn api_stats(State(st): State<St>) -> ApiResult<Json<Value>> {
    let t = st.db.lock().unwrap().totals()?;
    Ok(Json(serde_json::json!({
        "totals": t,
        "received": st.received.load(Ordering::Relaxed),
        "rejected": st.rejected.load(Ordering::Relaxed),
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

/// Newest frames found on fredd probe channels.
async fn api_probe(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let rows = st.db.lock().unwrap().probe_frames(q.get(100))?;
    Ok(Json(Value::Array(rows)))
}

async fn api_decoders(State(st): State<St>) -> Json<Value> {
    let d = st.decoders.lock().unwrap();
    Json(Value::Array(
        d.iter()
            .map(|(k, (ms, v))| serde_json::json!({"key": k, "received_ms": ms, "stats": v}))
            .collect(),
    ))
}

async fn api_live(State(st): State<St>, ws: WebSocketUpgrade) -> Response {
    let rx = st.live.subscribe();
    ws.on_upgrade(move |socket| live(socket, rx))
}

async fn live(mut socket: WebSocket, mut rx: broadcast::Receiver<String>) {
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => if socket.send(WsMessage::Text(text.into())).await.is_err() { break },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(_)) => continue,
                _ => break,
            },
        }
    }
}

async fn metrics(State(st): State<St>) -> ApiResult<Response> {
    let t = st.db.lock().unwrap().totals()?;
    let body = format!(
        "# HELP fredhub_messages_received_total EOT/HOT messages accepted since start.\n\
         # TYPE fredhub_messages_received_total counter\n\
         fredhub_messages_received_total {}\n\
         # HELP fredhub_messages_rejected_total Datagrams that were not valid fredd messages.\n\
         # TYPE fredhub_messages_rejected_total counter\n\
         fredhub_messages_rejected_total {}\n\
         # HELP fredhub_frames Frames stored in the database, by protocol.\n\
         # TYPE fredhub_frames gauge\n\
         fredhub_frames{{type=\"eot\"}} {}\n\
         fredhub_frames{{type=\"hot\"}} {}\n\
         fredhub_frames{{type=\"probe\"}} {}\n\
         # HELP fredhub_passes Train passes stored in the database.\n\
         # TYPE fredhub_passes gauge\n\
         fredhub_passes {}\n\
         # HELP fredhub_units Distinct EOT units stored in the database.\n\
         # TYPE fredhub_units gauge\n\
         fredhub_units {}\n\
         # HELP fredhub_last_frame_timestamp_seconds Time the newest frame was received.\n\
         # TYPE fredhub_last_frame_timestamp_seconds gauge\n\
         fredhub_last_frame_timestamp_seconds {}\n",
        st.received.load(Ordering::Relaxed),
        st.rejected.load(Ordering::Relaxed),
        t.frames,
        t.hot_frames,
        t.probe_frames,
        t.passes,
        t.units,
        t.last_frame_ms.map(|m| m as f64 / 1000.0).unwrap_or(0.0),
    );
    let body = body + &decoder_metrics(&st.decoders.lock().unwrap());
    Ok(([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response())
}

/// Per-decoder gauges from the latest stats message of each fredd.
fn decoder_metrics(decoders: &BTreeMap<String, (i64, Value)>) -> String {
    const FIELDS: [(&str, &str, &str); 8] = [
        (
            "realtime",
            "fredhub_decoder_realtime_ratio",
            "Seconds of signal per second in the last interval (1.0 = no gaps).",
        ),
        (
            "power_mean_dbfs",
            "fredhub_decoder_power_mean_dbfs",
            "Mean channel power in the last interval.",
        ),
        (
            "power_peak_dbfs",
            "fredhub_decoder_power_peak_dbfs",
            "Peak 10 ms channel power in the last interval.",
        ),
        (
            "frames",
            "fredhub_decoder_frames",
            "Frames decoded since the decoder started.",
        ),
        (
            "syncs",
            "fredhub_decoder_syncs",
            "Sync words seen since the decoder started.",
        ),
        (
            "bch_failed",
            "fredhub_decoder_bch_failed",
            "Frames that failed the BCH check since the decoder started.",
        ),
        (
            "overflows",
            "fredhub_decoder_overflows",
            "SDR overflows (lost samples) since the decoder started.",
        ),
        (
            "uptime_s",
            "fredhub_decoder_uptime_seconds",
            "Decoder uptime.",
        ),
    ];
    let label = |k: &str| {
        k.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', " ")
    };
    let mut out = String::new();
    out +=
        "# HELP fredhub_decoder_last_report_timestamp_seconds When the decoder last sent stats.\n";
    out += "# TYPE fredhub_decoder_last_report_timestamp_seconds gauge\n";
    for (k, (ms, _)) in decoders {
        out += &format!(
            "fredhub_decoder_last_report_timestamp_seconds{{decoder=\"{}\"}} {}\n",
            label(k),
            *ms as f64 / 1000.0
        );
    }
    for (field, name, help) in FIELDS {
        out += &format!("# HELP {name} {help}\n# TYPE {name} gauge\n");
        for (k, (_, v)) in decoders {
            if let Some(x) = v[field].as_f64() {
                out += &format!("{name}{{decoder=\"{}\"}} {x}\n", label(k));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn accepts_only_fredd_eot() {
        assert!(matches!(
            parse(r#"{"schema":1,"type":"eot","eot":{"unit_addr":5}}"#),
            Some(super::Incoming::Frame(_))
        ));
        assert!(matches!(
            parse(r#"{"schema":1,"type":"stats","uptime_s":5}"#),
            Some(super::Incoming::Stats(_))
        ));
        assert!(parse(r#"{"schema":2,"type":"eot","eot":{"unit_addr":5}}"#).is_none());
        assert!(parse(r#"{"schema":1,"type":"hot","eot":{"unit_addr":5}}"#).is_none());
        assert!(matches!(
            parse(r#"{"schema":1,"type":"hot","hot":{"unit_addr":5}}"#),
            Some(super::Incoming::Frame(_))
        ));
        assert!(matches!(
            parse(
                r#"{"schema":1,"type":"probe","freq_hz":457925000,"probe_as":"eot","inverted":false,"eot":{"unit_addr":5}}"#
            ),
            Some(super::Incoming::Probe(_))
        ));
        assert!(parse(r#"{"schema":1,"type":"probe","freq_hz":457925000,"probe_as":"hot","eot":{"unit_addr":5}}"#).is_none());
        assert!(
            parse(r#"{"schema":1,"type":"probe","probe_as":"eot","eot":{"unit_addr":5}}"#)
                .is_none()
        );
        assert!(parse("garbage").is_none());
    }
}
