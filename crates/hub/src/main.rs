//! fredhub: receive fredd JSON over UDP, store it, serve a web UI.

mod active;
mod counts;
mod crossings;
mod db;
mod dpu;
mod equipment;
mod fair;
mod guard;
mod hot_repeat;
mod ingest;
mod itc;
mod itc_stats;
mod itc_store;
mod learn_line;
mod line_export;
mod mileposts;
mod mqtt;
mod pack;
mod place;
mod playback;
mod raw;
mod receivers;
mod serve;
mod setup;
mod tracks;
mod train_list;
mod train_model;
mod train_page;
mod trains;
mod waysides_page;

use anyhow::{Context, Result};
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{CommandFactory, FromArgMatches, Parser};
use db::Db;
use fair::{FairGuard, FairMutex};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{broadcast, oneshot};
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::CompressionLayer;
use tower_http::CompressionLevel;

#[derive(Parser, Debug, Clone)]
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
    /// Delete ITC packets older than this many days (0 = keep forever).
    #[arg(long, env = "FREDHUB_ITC_RETENTION_DAYS", default_value_t = 90)]
    itc_retention_days: i64,
    /// Raw CNTL, QSTAT and ACK packets, and wayside packets that changed no state (most of the
    /// traffic), are deleted after this many days; `0` = they follow FREDHUB_ITC_RETENTION_DAYS.
    #[arg(long, env = "FREDHUB_ITC_RAW_DAYS", default_value_t = 7)]
    itc_raw_days: i64,
    /// Minutes between passes of one unit that still count as the same train.
    #[arg(long, env = "FREDHUB_TRAIN_GAP", default_value_t = 15)]
    train_gap: i64,
    /// Station latitude, decimal degrees (map and nearest track). Empty: no map.
    #[arg(long, env = "FREDHUB_LAT", default_value = "")]
    lat: String,
    /// Station longitude, decimal degrees.
    #[arg(long, env = "FREDHUB_LON", default_value = "")]
    lon: String,
    /// Live shows a train that comes nearer from this distance on, miles (1-100). Empty: 15.
    #[arg(long, env = "FREDHUB_LIVE_DISTANCE_MI", default_value = "")]
    live_distance_mi: String,
    /// Distance from the station to the track, metres, for the speed estimate. Empty: the nearest
    /// main line from OpenStreetMap (needs FREDHUB_LAT/LON).
    #[arg(long, env = "FREDHUB_TRACK_DISTANCE_M", default_value = "")]
    track_distance_m: String,
    /// Speed units shown: any of mph, kmh, ms (comma-separated).
    #[arg(long, env = "FREDHUB_SPEED_UNITS", default_value = "mph,kmh")]
    speed_units: String,
    /// Name of the station on the map and in the line data (kept out of the repository).
    #[arg(long, env = "FREDHUB_STATION_LABEL", default_value = "station")]
    station_label: String,
    /// IANA time zone the pages show times in (e.g. America/Los_Angeles); empty = the browser's.
    #[arg(long, env = "FREDHUB_TIMEZONE", default_value = "")]
    timezone: String,
    /// Fetch railway lines around the station from OpenStreetMap (Overpass API) and show map tiles
    /// from OpenStreetMap and OpenRailwayMap. `off` keeps the location on this host.
    #[arg(long, env = "FREDHUB_MAP", default_value = "on")]
    map: String,
    /// Default map background: carto, osm or esri (each has a light and a dark variant; users can
    /// switch on the map). Default: carto with FREDHUB_CARTO_KEY, else osm.
    #[arg(long, env = "FREDHUB_MAP_TILES", default_value = "")]
    map_tiles: String,
    /// CARTO basemaps key (free from carto.com/basemaps/apikey; without one CARTO tiles are
    /// watermarked and the CARTO background is not offered). It is sent to browsers in tile URLs:
    /// restrict it to the hub's website in the CARTO dashboard.
    #[arg(
        long,
        env = "FREDHUB_CARTO_KEY",
        default_value = "",
        hide_env_values = true
    )]
    carto_key: String,
    /// Host names that the hub answers to, comma-separated (e.g. fredhub.example.com). Empty: all.
    /// IP addresses and localhost always work.
    #[arg(long, env = "FREDHUB_ALLOWED_HOSTS", default_value = "")]
    allowed_hosts: String,
    /// Overpass API endpoint.
    #[arg(
        long,
        env = "FREDHUB_OVERPASS_URL",
        default_value = "https://overpass-api.de/api/interpreter"
    )]
    overpass_url: String,
    /// The rail crossing inventory of the Federal Railroad Administration (a Socrata dataset).
    #[arg(
        long,
        env = "FREDHUB_CROSSINGS_URL",
        default_value = "https://data.transportation.gov/resource/m2f8-22s6.json"
    )]
    crossings_url: String,
    /// The Rail Mileposts of the Federal Railroad Administration (an ArcGIS layer of the
    /// Bureau of Transportation Statistics).
    #[arg(
        long,
        env = "FREDHUB_MILEPOSTS_URL",
        default_value = "https://services.arcgis.com/xOi1kZaI0eWDREZv/arcgis/rest/services/NTAD_Rail_Mileposts/FeatureServer/0"
    )]
    mileposts_url: String,
    /// Radius around the station for railway lines, metres.
    #[arg(long, env = "FREDHUB_TRACKS_RADIUS_M", default_value_t = 25_000.0)]
    tracks_radius_m: f64,
    /// Token for POST /api/ingest (`Authorization: Bearer TOKEN`), which takes ITC messages from
    /// receivers that can't reach the UDP input. Empty: that path is off.
    #[arg(
        long,
        env = "FREDHUB_INGEST_TOKEN",
        default_value = "",
        hide_env_values = true
    )]
    ingest_token: String,
    /// MQTT broker, HOST or HOST:PORT: train events and the trains near now, also for Home
    /// Assistant. Empty: off.
    #[arg(long, env = "FREDHUB_MQTT", default_value = "")]
    mqtt: String,
    /// User name for the MQTT broker. Empty: none.
    #[arg(long, env = "FREDHUB_MQTT_USER", default_value = "")]
    mqtt_user: String,
    /// Password for the MQTT broker. It goes over the network without encryption.
    #[arg(
        long,
        env = "FREDHUB_MQTT_PASSWORD",
        default_value = "",
        hide_env_values = true
    )]
    mqtt_password: String,
    /// Start of the MQTT topics.
    #[arg(long, env = "FREDHUB_MQTT_TOPIC", default_value = "fredhub")]
    mqtt_topic: String,
    /// Discovery prefix of Home Assistant, which then makes the sensors by itself. `off`: no
    /// message for Home Assistant.
    #[arg(long, env = "FREDHUB_MQTT_DISCOVERY", default_value = "homeassistant")]
    mqtt_discovery: String,
    /// ITC sightings of a locomotive closer together than this (minutes) are one visit.
    #[arg(long, env = "FREDHUB_ITC_VISIT_GAP", default_value_t = 10)]
    itc_visit_gap: i64,
    /// Read a TSV of locomotive radio IDs (columns radio, address; optional packets, first_utc,
    /// last_utc) into the database, then exit.
    #[arg(long, value_name = "FILE")]
    import_locos: Option<String>,
    /// Read a TSV of waysides (column wiu; optional name, subdivision, milepost, lat, lon,
    /// position_source, position_confidence, position_error_m, switches, signals,
    /// layout_status, signal_directions) into the database, then exit.
    #[arg(long, value_name = "FILE")]
    import_waysides: Option<String>,
    /// Read a TSV of railroad line data (columns railroad, line, rising, falling, first_signal;
    /// optional equations, status, evidence) into the database, then exit.
    #[arg(long, value_name = "FILE")]
    import_lines: Option<String>,
    /// Read a rail data pack (the JSON file of one line) into the database, then exit.
    #[arg(long, value_name = "FILE")]
    import_pack: Option<String>,
    /// Remove the rail data pack of a line, then exit. What you imported yourself stays.
    #[arg(long, value_name = "RAILROAD:LINE")]
    remove_pack: Option<String>,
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
    /// Received messages on their way to the writer thread.
    inbox: ingest::Inbox,
    /// The connection that writes (ingest, models, imports, pruning), in the order of the requests.
    db: FairMutex<Db>,
    /// Read-only connections for the GET handlers ([`AppState::read`]); empty for an in-memory
    /// database.
    readers: Vec<Mutex<Db>>,
    next_reader: std::sync::atomic::AtomicUsize,
    /// The read-only connection of the train model loop; none for an in-memory database.
    model_reader: Option<Mutex<Db>>,
    live: broadcast::Sender<String>,
    received: AtomicU64,
    rejected: AtomicU64,
    /// How many messages are stored, as of the last question for it ([`stored`]).
    /// Fair: a delete in many steps must not keep a request waiting to its end.
    counts: FairMutex<counts::Counts>,
    /// Latest stats message per decoder (keyed by station, else input), with receive time.
    decoders: Mutex<receivers::Receivers>,
    cfg: Config,
    /// The saved settings and the setup code (`/api/setup`).
    setup: setup::Setup,
    /// Settings were saved: restart.
    restart: tokio::sync::Notify,
    /// Not in `Config`, which /api/config sends to browsers.
    ingest_token: String,
    /// Time of the newest ITC beacon per base and receive channel, to spot repeats.
    itc_last: Mutex<BTreeMap<(String, i64), i64>>,
    tracks: Arc<Mutex<Option<tracks::Tracks>>>,
    /// Rail crossings near the station (background fetch, see crossings.rs).
    crossings: crossings::Slot,
    /// Mileposts near the station (background fetch, see mileposts.rs).
    mileposts: crossings::Slot<mileposts::Mileposts>,
    /// The ITC model has applied every stored packet: new ones are applied as they arrive.
    itc_ready: AtomicBool,
    itc_gap_ms: i64,
    /// The train model has been built from the stored data.
    trains_ready: AtomicBool,
    /// Per source (eot, hot, itc, dpu): live or not, and since when (/api/config `since_ms`).
    source_since: Mutex<BTreeMap<String, (bool, i64)>>,
    started_ms: i64,
    /// New evidence (a frame, DPU, a wayside change, a locomotive event) since the last fast
    /// update of the open train records.
    train_dirty: AtomicBool,
    /// The active trains as last sent: id -> (fingerprint, train), for the `train` messages.
    active: Mutex<BTreeMap<i64, (String, Value)>>,
    /// Every stored ITC packet, for sockets that asked for the `itc_packet` topic.
    packets: broadcast::Sender<std::sync::Arc<raw::LivePacket>>,
    /// Live messages sent, by kind; train model update counts and time (`/api/stats`).
    live_counts: Mutex<BTreeMap<String, u64>>,
    model_stats: Mutex<ModelStats>,
    /// The last answer of `/api/itc/lines/learned`; none after a wayside or line import.
    learned: Mutex<Option<Value>>,
    /// `FREDHUB_MQTT`: where the trains go too.
    mqtt: Option<Mutex<mqtt::Output>>,
    /// The learned routes that the train model uses (`train_model_loop` works them out).
    routes: Mutex<Arc<Vec<Arc<learn_line::Route>>>>,
}

/// `/api/itc/lines/learned` is worked out again when its last answer is older than this.
const LEARN_EVERY_MS: i64 = 10 * 60_000;

/// Train model update counts and times: running totals since the start (`*_ms`), the last
/// run's time (`*_last_ms`) and the first full update's (slower: a cold page cache).
#[derive(Debug, Default, Clone, serde::Serialize)]
struct ModelStats {
    full_runs: u64,
    full_ms: f64,
    fast_runs: u64,
    fast_ms: f64,
    refreshes: u64,
    full_last_ms: Option<f64>,
    fast_last_ms: Option<f64>,
    full_first_ms: Option<f64>,
}

impl ModelStats {
    fn add(&mut self, how: train_model::Update, ms: f64) {
        match how {
            train_model::Update::Full => {
                self.full_runs += 1;
                self.full_ms += ms;
                self.full_last_ms = Some(ms);
                self.full_first_ms.get_or_insert(ms);
            }
            train_model::Update::Fast => {
                self.fast_runs += 1;
                self.fast_ms += ms;
                self.fast_last_ms = Some(ms);
            }
        }
    }

    /// The totals plus per-run averages (`full_avg_ms`, `fast_avg_ms`), rounded to 0.1 ms.
    fn json(&self) -> Value {
        let r = |x: f64| (x * 10.0).round() / 10.0;
        let avg = |ms: f64, n: u64| (n > 0).then(|| r(ms / n as f64));
        let mut v = serde_json::to_value(self).unwrap_or_default();
        v["full_avg_ms"] = serde_json::json!(avg(self.full_ms, self.full_runs));
        v["fast_avg_ms"] = serde_json::json!(avg(self.fast_ms, self.fast_runs));
        for k in ["full_ms", "fast_ms"] {
            v[k] = serde_json::json!(r(v[k].as_f64().unwrap_or(0.0)));
        }
        for k in ["full_last_ms", "fast_last_ms", "full_first_ms"] {
            if let Some(x) = v[k].as_f64() {
                v[k] = serde_json::json!(r(x));
            }
        }
        v
    }
}

/// Send one message to every live socket, counted by its `kind`.
fn publish(st: &AppState, kind: &str, text: String) {
    *st.live_counts
        .lock()
        .unwrap()
        .entry(kind.to_owned())
        .or_default() += 1;
    let _ = st.live.send(text);
}

/// Hub settings the API and the train view use.
#[derive(Debug, Clone, serde::Serialize)]
struct Config {
    lat: Option<f64>,
    lon: Option<f64>,
    /// Map on, and a position is set.
    map: bool,
    /// `FREDHUB_MAP=off`: the pages ask no other server, also without a position.
    map_off: bool,
    map_tiles: String,
    /// Sent to the browser for CARTO tile URLs (not a secret: it is visible in every tile request).
    carto_key: Option<String>,
    track_distance_m: Option<f64>,
    speed_units: Vec<String>,
    train_gap_ms: i64,
    /// Live shows no approaching train farther out than this.
    approach_max_mi: f64,
    /// Days that the ITC history is kept (0 = always).
    itc_retention_days: i64,
    station_label: String,
    /// Empty: the browser's own zone.
    timezone: String,
    /// Host names that the hub answers to (empty: all). Not for the pages.
    #[serde(skip)]
    allowed_hosts: Vec<String>,
}

fn opt_f64(name: &str, s: &str) -> Result<Option<f64>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        s.parse()
            .with_context(|| format!("{name}: not a number: {s}"))?,
    ))
}

impl Config {
    fn from_args(a: &Args) -> Result<Self> {
        let lat = opt_f64("FREDHUB_LAT", &a.lat)?;
        let lon = opt_f64("FREDHUB_LON", &a.lon)?;
        anyhow::ensure!(
            lat.is_some() == lon.is_some(),
            "set both FREDHUB_LAT and FREDHUB_LON, or neither"
        );
        if let (Some(la), Some(lo)) = (lat, lon) {
            anyhow::ensure!(
                (-90.0..=90.0).contains(&la) && (-180.0..=180.0).contains(&lo),
                "FREDHUB_LAT/LON out of range"
            );
        }
        let map = match a.map.trim() {
            "" | "on" | "true" | "1" => true,
            "off" | "false" | "0" => false,
            m => anyhow::bail!("FREDHUB_MAP: on or off, not {m}"),
        };
        let carto_key = Some(a.carto_key.trim().to_owned()).filter(|k| !k.is_empty());
        let map_tiles = match a.map_tiles.trim().to_ascii_lowercase().as_str() {
            "" if carto_key.is_some() => "carto",
            "" => "osm",
            "carto" if carto_key.is_none() => {
                anyhow::bail!(
                    "FREDHUB_MAP_TILES=carto needs FREDHUB_CARTO_KEY (CARTO tiles need a key)"
                )
            }
            "carto" => "carto",
            "osm" => "osm",
            "esri" => "esri",
            t => anyhow::bail!("FREDHUB_MAP_TILES: carto, osm or esri, not {t}"),
        }
        .to_owned();
        let mut speed_units = Vec::new();
        for u in a
            .speed_units
            .split(',')
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            let u = match u.to_ascii_lowercase().as_str() {
                "mph" => "mph",
                "kmh" | "km/h" | "kph" => "kmh",
                "ms" | "m/s" => "ms",
                _ => anyhow::bail!("FREDHUB_SPEED_UNITS: mph, kmh or ms, not {u}"),
            };
            speed_units.push(u.to_owned());
        }
        if speed_units.is_empty() {
            speed_units = vec!["mph".into(), "kmh".into()];
        }
        let station_label = match a.station_label.trim() {
            "" => "station".to_owned(),
            l => l.to_owned(),
        };
        let timezone = a.timezone.trim().to_owned();
        anyhow::ensure!(
            timezone.is_empty()
                || timezone.split('/').all(|p| !p.is_empty()
                    && p.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))),
            "FREDHUB_TIMEZONE: an IANA zone name such as America/Los_Angeles, not {timezone}"
        );
        let approach_max_mi = opt_f64("FREDHUB_LIVE_DISTANCE_MI", &a.live_distance_mi)?
            .unwrap_or(active::APPROACH_MAX_MI);
        anyhow::ensure!(
            (1.0..=100.0).contains(&approach_max_mi),
            "FREDHUB_LIVE_DISTANCE_MI: 1 to 100 miles, not {approach_max_mi}"
        );
        Ok(Config {
            lat,
            lon,
            map: map && lat.is_some(),
            map_off: !map,
            map_tiles,
            carto_key,
            track_distance_m: opt_f64("FREDHUB_TRACK_DISTANCE_M", &a.track_distance_m)?,
            speed_units,
            train_gap_ms: a.train_gap.max(1) * 60_000,
            approach_max_mi,
            itc_retention_days: a.itc_retention_days,
            station_label,
            timezone,
            allowed_hosts: guard::parse_hosts(&a.allowed_hosts)?,
        })
    }
}

type St = Arc<AppState>;

impl AppState {
    /// A connection for reading: a free read-only one, else the next one in turn (a read waits
    /// only for other reads, never for a write). The main connection when there are no readers
    /// (an in-memory database). Everything read before it is dropped is of one state of the
    /// database, also when the writer stores something in between.
    fn read(&self) -> Reading<'_> {
        for r in &self.readers {
            if let Ok(g) = r.try_lock() {
                return Reading::snapshot(g);
            }
        }
        if self.readers.is_empty() {
            return Reading::Main(self.db.lock().unwrap());
        }
        let i = self.next_reader.fetch_add(1, Ordering::Relaxed) % self.readers.len();
        Reading::snapshot(self.readers[i].lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// A database connection for reading ([`AppState::read`]).
enum Reading<'a> {
    /// A read-only connection, in a read transaction.
    Snapshot(MutexGuard<'a, Db>),
    Main(FairGuard<'a, Db>),
}

impl<'a> Reading<'a> {
    fn snapshot(db: MutexGuard<'a, Db>) -> Self {
        // the state is that of the first read
        if let Err(e) = db.conn.execute_batch("BEGIN") {
            eprintln!("fredhub: read transaction: {e}");
        }
        Reading::Snapshot(db)
    }
}

impl std::ops::Deref for Reading<'_> {
    type Target = Db;
    fn deref(&self) -> &Db {
        match self {
            Reading::Snapshot(g) => g,
            Reading::Main(g) => g,
        }
    }
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        if let Reading::Snapshot(db) = self {
            let _ = db.conn.execute_batch("ROLLBACK");
        }
    }
}

/// The train model loop reads the data through its own connection, so messages are stored
/// meanwhile; only storing the records takes the main one.
impl train_model::Store for AppState {
    fn read<T>(&self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        match &self.model_reader {
            Some(m) => f(&Reading::snapshot(
                m.lock().unwrap_or_else(|e| e.into_inner()),
            )),
            None => f(&self.db.lock().unwrap()),
        }
    }
    fn write<T>(&self, f: impl FnOnce(&mut Db) -> Result<T>) -> Result<T> {
        f(&mut self.db.lock().unwrap())
    }
    fn routes(&self) -> Arc<Vec<Arc<learn_line::Route>>> {
        self.routes.lock().unwrap().clone()
    }
}

/// Read-only connections to `path` (none for an in-memory database).
fn open_readers(path: &str, pass_gap_ms: i64) -> Result<Vec<Mutex<Db>>> {
    let mut v = Vec::new();
    for _ in 0..db::READERS {
        match Db::open_reader(path, pass_gap_ms)? {
            Some(d) => v.push(Mutex::new(d)),
            None => break,
        }
    }
    Ok(v)
}

/// The exit code after a panic (the usual one of a Rust program).
const PANIC_EXIT: i32 = 101;

/// A panic in any thread ends the hub, after its message went to the log. Without this, only that
/// task ends: when it held the database lock, nothing is stored from then on, while /healthz still
/// says ok. Docker starts the hub again.
fn exit_on_panic() {
    let log = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log(info);
        eprintln!("fredhub: stops because of this error");
        std::process::exit(PANIC_EXIT);
    }));
}

#[tokio::main]
async fn main() -> Result<()> {
    exit_on_panic();
    let matches = Args::command().get_matches();
    let args = Args::from_arg_matches(&matches)?;
    if args.healthcheck {
        return healthcheck(&args.http);
    }
    // now: after an update of the file, the system no longer knows its path
    let program = std::env::current_exe().context("path of this program")?;
    Config::from_args(&args)?;
    let to_mqtt = mqtt::Config::from_args(&args)?;
    let mut db = Db::open(&args.db, args.pass_gap * 1000)
        .with_context(|| format!("open database {}", args.db))?;
    if let Some(path) = &args.import_locos {
        let tsv = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let (new, ext, skip) = db.import_locos(&tsv, chrono::Utc::now().timestamp_millis())?;
        println!(
            "fredhub: imported {path}: {new} new bindings, {ext} extended, {skip} rows skipped"
        );
        return Ok(());
    }
    if let Some(path) = &args.import_waysides {
        let tsv = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let (ok, new, skip) = db.import_waysides(&tsv, chrono::Utc::now().timestamp_millis())?;
        println!(
            "fredhub: imported {path}: {ok} waysides ({new} not heard yet), {skip} rows skipped"
        );
        return Ok(());
    }
    if let Some(path) = &args.import_lines {
        let tsv = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let n = db.import_lines(&tsv, chrono::Utc::now().timestamp_millis())?;
        println!("fredhub: imported {path}: {n} lines");
        return Ok(());
    }
    if let Some(path) = &args.import_pack {
        let file = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let v = db
            .import_pack(&file, chrono::Utc::now().timestamp_millis(), false)
            .with_context(|| format!("import {path}"))?;
        println!(
            "fredhub: installed {path}: {}, revision {}, {} signal sites; {} of your values differ and stay",
            v["name"].as_str().unwrap_or(""),
            v["revision"],
            v["sites"],
            v["differences"].as_array().map_or(0, Vec::len)
        );
        return Ok(());
    }
    if let Some(line) = &args.remove_pack {
        let Some((Some(rr), l)) = waysides_page::parse_line(line) else {
            anyhow::bail!("--remove-pack: railroad:line, for example 999:1");
        };
        anyhow::ensure!(
            db.remove_pack(rr, l)?.is_some(),
            "there is no data pack for railroad {rr}, line {l}"
        );
        println!("fredhub: removed the data pack of railroad {rr}, line {l}");
        return Ok(());
    }
    let fixed = setup::given_keys(&matches, &args);
    let setup = setup::Setup::load(&mut db, args, &fixed)?;
    let args = setup.args.clone();
    let cfg = Config::from_args(&args)?;
    let itc_cursor = db.itc_model_prepare()?;
    let stats_cursor = db.itc_stats_prepare()?;
    let (live, _) = broadcast::channel(1024);
    let readers = open_readers(&args.db, args.pass_gap * 1000)
        .with_context(|| format!("open database {} for reading", args.db))?;
    let model_reader = Db::open_reader(&args.db, args.pass_gap * 1000)?.map(Mutex::new);
    let state: St = Arc::new(AppState {
        inbox: Default::default(),
        db: FairMutex::new(db),
        readers,
        model_reader,
        next_reader: Default::default(),
        live,
        received: AtomicU64::new(0),
        rejected: AtomicU64::new(0),
        counts: FairMutex::new(Default::default()),
        decoders: Mutex::default(),
        cfg: cfg.clone(),
        setup,
        restart: Default::default(),
        ingest_token: args.ingest_token.trim().to_owned(),
        itc_last: Mutex::default(),
        tracks: Arc::new(Mutex::new(None)),
        crossings: Arc::default(),
        mileposts: Arc::default(),
        itc_ready: AtomicBool::new(false),
        itc_gap_ms: args.itc_visit_gap.max(1) * 60_000,
        trains_ready: AtomicBool::new(false),
        source_since: Mutex::new(BTreeMap::new()),
        started_ms: chrono::Utc::now().timestamp_millis(),
        train_dirty: AtomicBool::new(true),
        active: Mutex::new(BTreeMap::new()),
        packets: broadcast::channel(1024).0,
        live_counts: Mutex::default(),
        model_stats: Mutex::default(),
        mqtt: match to_mqtt {
            Some(m) => Some(Mutex::new(m.start(&cfg.station_label)?)),
            None => None,
        },
        learned: Mutex::default(),
        routes: Mutex::default(),
    });
    {
        let st = state.clone();
        tokio::task::spawn_blocking(move || itc_catch_up(st, itc_cursor));
    }
    {
        let st = state.clone();
        std::thread::spawn(move || itc_stats_catch_up(st, stats_cursor));
    }
    if let (true, Some(lat), Some(lon)) = (cfg.map, cfg.lat, cfg.lon) {
        let cache = std::path::Path::new(&args.db)
            .parent()
            .map(|p| p.join("railways.json"))
            .unwrap_or_else(|| "railways.json".into());
        let src = tracks::Source {
            cache,
            url: args.overpass_url.clone(),
            lat,
            lon,
            radius_m: args.tracks_radius_m.clamp(1_000.0, 100_000.0),
            corridor: {
                // the station's line (#5): its waysides with a position, in milepost order
                let st = state.clone();
                Box::new(move || line_corridor(&st, lat, lon))
            },
        };
        // before the train records are built: they need the distance to the track
        *state.tracks.lock().unwrap() = src.load_cache();
        tokio::spawn(src.run(state.tracks.clone()));
        let src = crossings::Source {
            cache: std::path::Path::new(&args.db).with_file_name("crossings.json"),
            url: args.crossings_url.clone(),
            lat,
            lon,
            radius_m: args.tracks_radius_m.clamp(1_000.0, 100_000.0),
            corridor: {
                let st = state.clone();
                Box::new(move || line_corridor(&st, lat, lon))
            },
        };
        *state.crossings.lock().unwrap() = src.load_cache().map(Arc::new);
        let slot = state.crossings.clone();
        std::thread::spawn(move || src.run(slot));
        let src = mileposts::Source {
            cache: std::path::Path::new(&args.db).with_file_name("mileposts.json"),
            url: args.mileposts_url.clone(),
            lat,
            lon,
            radius_m: args.tracks_radius_m.clamp(1_000.0, 100_000.0),
            corridor: {
                let st = state.clone();
                Box::new(move || line_corridor(&st, lat, lon))
            },
        };
        *state.mileposts.lock().unwrap() = src.load_cache().map(Arc::new);
        let slot = state.mileposts.clone();
        std::thread::spawn(move || src.run(slot));
    }
    {
        let st = state.clone();
        std::thread::spawn(move || train_model_loop(st));
    }

    let sock =
        std::net::UdpSocket::bind(&args.udp).with_context(|| format!("bind udp {}", args.udp))?;
    let threads = ingest::start(sock, &state).context("start to receive")?;
    {
        // count the stored messages now, so that the first request does not wait for all of it
        let st = state.clone();
        std::thread::spawn(move || {
            let mut c = st.counts.lock().unwrap();
            if let Err(e) = st.read().count(&mut c) {
                eprintln!("fredhub: count of the stored messages failed: {e}");
            }
        });
    }
    if args.retention_days > 0 {
        let (st, days) = (state.clone(), args.retention_days);
        std::thread::spawn(move || prune_loop(st, days));
    }
    if args.itc_retention_days > 0 || args.itc_raw_days > 0 {
        let (st, days, raw) = (state.clone(), args.itc_retention_days, args.itc_raw_days);
        std::thread::spawn(move || prune_itc_loop(st, days, raw));
    }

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
    eprintln!(
        "fredhub: setup code {} - type it on the page Setup (http://ADDRESS-OF-THIS-HUB/#/setup) to save settings",
        state.setup.shown_code()
    );
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let app = app(state.clone());
    let mut server = tokio::spawn(serve::serve(
        listener,
        app,
        serve::Limits::default(),
        async move {
            let _ = stopped.wait_for(|s| *s).await;
        },
    ));
    let term = shutdown();
    tokio::pin!(term);
    let restart = tokio::select! {
        r = &mut server => return Ok(r?),
        _ = &mut term => false,
        _ = state.restart.notified() => true,
    };
    let _ = stop.send(true);
    // the answers that are on their way go out; a live socket or a slow download does not hold up the end
    let _ = tokio::time::timeout(setup::DRAIN, &mut server).await;
    let st = state.clone();
    tokio::task::spawn_blocking(move || {
        let end = std::time::Instant::now() + setup::DB_WAIT;
        threads.stop(&st.inbox, end);
        setup::close_db(&st, end);
    })
    .await?;
    // a stop signal that came during the restart still counts
    if restart
        && tokio::time::timeout(std::time::Duration::ZERO, &mut term)
            .await
            .is_err()
    {
        eprintln!("fredhub: restarts with the new settings");
        let e = setup::exec_again(&program);
        eprintln!("fredhub: cannot start {} again: {e}", program.display());
        std::process::exit(1);
    }
    // not a return: the runtime would wait for its blocking tasks (a rail line request, a rebuild)
    std::process::exit(0);
}

/// The HTTP routes: the API, the old paths that moved, and the embedded web UI.
fn app(state: St) -> Router {
    Router::new()
        .route(
            "/",
            get(|h: HeaderMap| async move { static_file("index.html", &h) }),
        )
        // the map moved onto the dashboard (0.6.0), the dashboard became Live (0.12.0)
        .route(
            "/map",
            get(|| async { axum::response::Redirect::permanent("./") }),
        )
        .route("/api/config", get(api_config))
        .route(
            "/api/setup",
            get(setup::api_get)
                .post(setup::api_post)
                .layer(DefaultBodyLimit::max(setup::MAX_BODY)),
        )
        .route("/api/tracks", get(api_tracks))
        .route("/api/crossings", get(api_crossings))
        .route("/api/mileposts", get(api_mileposts))
        .route(
            "/api/place",
            post(place::api_place).layer(axum::extract::DefaultBodyLimit::max(4096)),
        )
        .route("/api/trains", get(api_trains))
        .route("/api/trains/lookup", get(api_train_lookup))
        .route("/api/trains/active", get(api_trains_active))
        .route("/api/trains/{id}", get(api_train_record))
        // removed in 0.20.0 with the pages that used them: 410 with the replacement
        .route(
            "/api/trains/{unit}/{start_ms}",
            get(|| gone("/api/trains/lookup?part=eot:UNIT:START_MS")),
        )
        .route("/api/frames", get(|| gone("/api/raw/eot and /api/raw/hot")))
        .route("/api/bursts", get(|| gone("/api/raw/eot and /api/raw/hot")))
        .route("/api/passes", get(api_passes))
        .route("/api/passes/{id}", get(api_pass))
        .route("/api/units", get(api_units))
        .route("/api/units/{addr}", get(api_unit))
        .route("/api/stats", get(api_stats))
        .route("/api/probe", get(api_probe))
        .route("/api/dpu", get(api_dpu))
        .route("/api/dpu/{id}", get(api_dpu_train))
        .route("/api/itc", get(api_itc))
        .route("/api/itc/locos", get(api_itc_locos))
        .route(
            "/api/itc/locos/import",
            post(api_itc_import).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route(
            "/api/itc/lines/import",
            post(api_itc_lines_import).layer(DefaultBodyLimit::max(1024 * 1024)),
        )
        .route("/api/itc/lines/export", get(api_itc_lines_export))
        .route("/api/itc/waysides/export", get(api_itc_waysides_export))
        .route(
            "/api/itc/waysides/import",
            post(api_itc_waysides_import).layer(DefaultBodyLimit::max(4 * 1024 * 1024)),
        )
        .route("/api/itc/packs", get(api_itc_packs))
        .route(
            "/api/itc/packs/import",
            post(api_itc_packs_import).layer(DefaultBodyLimit::max(pack::MAX_BODY)),
        )
        .route("/api/itc/packs/remove", post(api_itc_packs_remove))
        .route("/api/itc/locos/{radio}", get(api_itc_loco))
        .route("/api/itc/visits", get(api_itc_visits))
        .route("/api/itc/line", get(api_itc_line))
        .route("/api/itc/lines/learned", get(api_itc_lines_learned))
        .route("/api/itc/waysides", get(api_itc_waysides))
        .route("/api/itc/waysides/history", get(api_itc_wayside_history))
        .route("/api/itc/waysides/{wiu}", get(api_itc_wayside))
        .route("/api/itc/packets", get(api_itc_packets))
        .route("/api/playback", get(api_playback))
        .route("/api/itc/stats", get(api_itc_stats))
        .route("/api/raw/{kind}", get(api_raw))
        .route(
            "/api/ingest",
            post(api_ingest).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route("/api/decoders", get(api_decoders))
        .route("/api/live", get(api_live))
        .route("/metrics", get(metrics))
        .route("/healthz", get(|| async { "ok" }))
        .fallback(static_fallback)
        .layer(compression())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            guard::layer,
        ))
        .with_state(state)
}

/// An endpoint removed in 0.20.0: 410 Gone, naming what replaces it.
async fn gone(instead: &'static str) -> Response {
    (
        StatusCode::GONE,
        format!("removed in fredhub 0.20.0; use {instead}\n"),
    )
        .into_response()
}

async fn shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("signal handler");
    tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
}

/// Keep the stats of a decoder, and publish them.
fn decoder_stats(st: &AppState, now: i64, msg: Value) {
    let key = decoder_key(&msg);
    let out = serde_json::json!({"kind": "decoder", "key": key, "received_ms": now, "stats": msg});
    let kept = st
        .decoders
        .lock()
        .unwrap()
        .accept(&key, now, msg.clone(), SOURCE_LIVE_MS);
    if !kept {
        st.rejected.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if msg["itc_channels"].is_array() {
        if let Err(e) = st.db.lock().unwrap().itc_rx_stats(&key, now, &msg) {
            eprintln!("fredhub: db insert failed: {e}");
        }
    }
    source_state(st, now);
    publish(st, "decoder", out.to_string());
}

/// Bases with their channels whose newest beacon is kept in memory, to spot repeats.
const ITC_LAST_MAX: usize = 4 * db::MAX_ITC_BASES as usize;

/// A beacon heard longer ago than this is recorded but sends out no ring on the map.
const ITC_PING_MAX_AGE_MS: i64 = 60_000;

/// The time a message says it was sent.
fn msg_time_ms(msg: &Value) -> Option<i64> {
    let t = chrono::DateTime::parse_from_rfc3339(msg["time"].as_str()?).ok()?;
    Some(t.timestamp_millis())
}

/// An ITC message that waits to be stored with others in one commit.
struct ItcItem {
    rx_ms: i64,
    msg: ItcMessage,
    /// Who waits for it: stored or not.
    stored: Option<oneshot::Sender<bool>>,
}

enum ItcMessage {
    Packet(Value),
    Beacon(Value),
}

/// What the browsers get after the commit, in this order.
enum Live {
    /// `wayside`, `loco` and `itc` messages.
    Event(Value),
    /// The stored packet itself, with its time: the message of this number.
    Packet(usize, i64),
}

/// The newest beacon per base and channel, and what to put back when the commit fails.
struct Beacons<'a> {
    last: MutexGuard<'a, BTreeMap<(String, i64), i64>>,
    before: Vec<((String, i64), Option<i64>)>,
}

/// Store ITC messages in one commit, then publish what changed. A message that the database does
/// not take is left out; the others are stored. When the commit fails, it is tried once more.
fn store_itc(st: &AppState, items: &mut Vec<ItcItem>) {
    if items.is_empty() {
        return;
    }
    // a packet without `fields` (a replay of raw packets) gets them parsed here, as fredd would
    for i in items.iter_mut() {
        if let ItcMessage::Packet(msg) = &mut i.msg {
            if msg["fields"].is_null() {
                let hex = msg["payload"].as_str().unwrap_or("");
                let bytes = itc_store::unhex(hex).unwrap_or_default();
                msg["fields"] =
                    itc_store::parse_fields(msg["link_type"].as_i64().unwrap_or(0), &bytes);
            }
        }
    }
    let mut beacons = Beacons {
        last: st.itc_last.lock().unwrap(),
        before: Vec::new(),
    };
    let mut tries = 0;
    let (live, taken) = loop {
        let (mut live, mut taken) = (Vec::new(), Vec::new());
        let done = {
            let mut db = st.db.lock().unwrap();
            // read under the lock: the catch-up job sets it under the same lock
            let ready = st.itc_ready.load(Ordering::Acquire);
            db.in_one_commit(|db| {
                for (k, i) in items.iter().enumerate() {
                    let n = live.len();
                    let r = match &i.msg {
                        ItcMessage::Packet(m) => {
                            // as for a beacon: a clock that runs ahead must not split a visit
                            let sent = msg_time_ms(m).unwrap_or(i.rx_ms).min(i.rx_ms);
                            itc_packet(
                                db,
                                (ready, st.itc_gap_ms),
                                &mut beacons,
                                i.rx_ms,
                                sent,
                                m,
                                k,
                                &mut live,
                            )
                        }
                        ItcMessage::Beacon(m) => {
                            itc_beacon(db, &mut beacons, i.rx_ms, m, &mut live)
                        }
                    };
                    taken.push(match r {
                        Ok(n) => Some(n),
                        Err(e) => {
                            eprintln!("fredhub: db insert failed: {e}");
                            live.truncate(n);
                            None
                        }
                    });
                }
                Ok(())
            })
        };
        let Err(e) = done else { break (live, taken) };
        for (k, t) in beacons.before.drain(..).rev() {
            match t {
                Some(t) => beacons.last.insert(k, t),
                None => beacons.last.remove(&k),
            };
        }
        tries += 1;
        if tries == 2 {
            eprintln!("fredhub: {} ITC messages not stored: {e}", items.len());
            for i in items.drain(..) {
                i.stored.map(|s| s.send(false));
            }
            return;
        }
    };
    drop(beacons);
    st.received
        .fetch_add(taken.iter().flatten().sum(), Ordering::Relaxed);
    for l in live {
        match l {
            Live::Event(e) => {
                let kind = e["kind"].as_str().unwrap_or("").to_owned();
                if kind != "itc" {
                    st.train_dirty.store(true, Ordering::Release);
                }
                publish(st, &kind, e.to_string());
            }
            Live::Packet(k, sent) if st.packets.receiver_count() > 0 => {
                let ItcMessage::Packet(msg) = &items[k].msg else {
                    continue;
                };
                publish_packet(st, items[k].rx_ms, sent, msg);
            }
            Live::Packet(..) => {}
        }
    }
    for (i, t) in items.drain(..).zip(taken) {
        i.stored.map(|s| s.send(t.is_some()));
    }
}

/// Send a stored packet to the sockets with the `itc_packet` topic.
fn publish_packet(st: &AppState, now: i64, sent: i64, msg: &Value) {
    let out = serde_json::json!({"kind": "itc_packet", "rx_ms": now, "ts_ms": sent, "msg": msg});
    *st.live_counts
        .lock()
        .unwrap()
        .entry("itc_packet".into())
        .or_default() += 1;
    let _ = st.packets.send(std::sync::Arc::new(raw::LivePacket {
        link_type: msg["link_type"].as_i64().unwrap_or(-1),
        channel_hz: msg["channel_hz"].as_i64().unwrap_or(0),
        text: out.to_string(),
    }));
}

/// Record one valid ITC beacon for the browsers. A repeat (not newer than the last one from that
/// base on that channel) is ignored. Returns how many messages count as received.
fn itc_beacon(
    db: &mut Db,
    beacons: &mut Beacons,
    now: i64,
    msg: &Value,
    live: &mut Vec<Live>,
) -> Result<u64> {
    // a sender's clock that runs ahead must not make later beacons look old
    let sent = msg_time_ms(msg).unwrap_or(now).min(now);
    let key = (
        msg["itc"]["base_id"].as_str().unwrap_or("").to_owned(),
        msg["itc"]["channel"].as_i64().unwrap_or(0),
    );
    if beacons.last.get(&key).is_some_and(|&t| t >= sent) {
        return Ok(0);
    }
    let base = db.insert_itc_beacon(sent, msg)?;
    if beacons.last.len() >= ITC_LAST_MAX && !beacons.last.contains_key(&key) {
        let oldest = beacons.last.iter().min_by_key(|x| *x.1);
        if let Some(k) = oldest.map(|x| x.0.clone()) {
            beacons.last.remove(&k);
        }
    }
    let old = beacons.last.insert(key.clone(), sent);
    beacons.before.push((key, old));
    let ping = now - sent < ITC_PING_MAX_AGE_MS;
    live.push(Live::Event(
        serde_json::json!({"kind": "itc", "ts_ms": sent, "ping": ping, "base": base}),
    ));
    Ok(1)
}

/// Store one ITC packet from fredd; a beacon also updates its base station, as an `itc`
/// message would (fredd sends both, the repeat is ignored). Model changes go out as
/// `wayside` and `loco` messages; the packet itself only to sockets with the `itc_packet`
/// topic. `model`: apply it now, and the visit gap. Returns how many messages count as received.
#[allow(clippy::too_many_arguments)]
fn itc_packet(
    db: &mut Db,
    model: (bool, i64),
    beacons: &mut Beacons,
    now: i64,
    sent: i64,
    msg: &Value,
    number: usize,
    live: &mut Vec<Live>,
) -> Result<u64> {
    let mut events = Vec::new();
    db.insert_itc_packet_model(now, sent, msg, model.0, model.1, &mut events)?;
    live.extend(events.into_iter().map(Live::Event));
    live.push(Live::Packet(number, sent));
    // (one message, so the beacon in it does not count again)
    if let Some(b) = itc_packet_beacon(msg) {
        if let Err(e) = itc_beacon(db, beacons, now, &b, live) {
            // the packet itself is stored
            eprintln!("fredhub: db insert failed: {e}");
        }
    }
    Ok(1)
}

/// The `itc` beacon message equivalent to an `itc_packet` that holds a beacon with a position.
fn itc_packet_beacon(msg: &Value) -> Option<Value> {
    let f = &msg["fields"];
    if f["kind"] != "beacon" {
        return None;
    }
    let hz = msg["channel_hz"].as_i64()?;
    let mut itc = serde_json::json!({
        "kind": "beacon",
        "base_id": f["base_id"]["v"],
        "lat": f["lat"]["v"],
        "lon": f["lon"]["v"],
        "channel": (hz - 217_587_500) / 25_000,
    });
    for (to, from) in [
        ("local_channel", "local_channel"),
        ("util_raw", "util"),
        ("rate_raw", "rate"),
        ("channels", "channels"),
    ] {
        if !f[from]["v"].is_null() {
            itc[to] = f[from]["v"].clone();
        }
    }
    if !valid_itc_beacon(&itc) {
        return None;
    }
    Some(serde_json::json!({
        "schema": 1, "type": "itc", "time": msg["time"], "freq_hz": hz,
        "station": msg["station"], "name": msg["name"], "itc": itc,
    }))
}

/// Take one ITC message over HTTP. Off without a token; nothing but ITC, so a receiver that holds
/// the token can't feed in trains.
async fn api_ingest(State(st): State<St>, headers: HeaderMap, body: String) -> StatusCode {
    if st.ingest_token.is_empty() {
        return StatusCode::NOT_FOUND;
    }
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if !same_secret(given.as_bytes(), st.ingest_token.as_bytes()) {
        return StatusCode::UNAUTHORIZED;
    }
    let Some(Incoming::ItcBeacon(msg)) = parse(&body) else {
        st.rejected.fetch_add(1, Ordering::Relaxed);
        return StatusCode::BAD_REQUEST;
    };
    let (stored, done) = oneshot::channel();
    let rx_ms = chrono::Utc::now().timestamp_millis();
    if !st.inbox.push(ingest::Item::Beacon { rx_ms, msg, stored }) {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match done.await {
        Ok(true) => StatusCode::NO_CONTENT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Compare without stopping at the first difference.
fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

enum Incoming {
    /// A decoded EOT or HOT frame.
    Frame(Value),
    /// A frame found on a fredd probe channel (survey of unknown traffic).
    Probe(Value),
    /// A distributed power message.
    Dpu(Value),
    /// A beacon from an ITC base station, with its position.
    ItcBeacon(Value),
    /// Any ITC packet with a good CRC, decoded by fredd.
    ItcPacket(Value),
    Stats(Value),
}

/// Decoder name: station (else input), then the fredd name (FREDD_NAME, one per dongle) and
/// the channel when fredd runs several (EOT + HOT), each when present.
fn decoder_key(msg: &Value) -> String {
    let mut key = msg["station"]
        .as_str()
        .or(msg["input"].as_str())
        .unwrap_or("fredd")
        .to_string();
    for part in [msg["name"].as_str(), msg["channel"].as_str()]
        .into_iter()
        .flatten()
    {
        if !part.is_empty() {
            key.push(' ');
            key.push_str(part);
        }
    }
    key
}

/// An ITC beacon the map can use: a base id (24 bits, lower-case hex) and a real position.
fn valid_itc_beacon(b: &Value) -> bool {
    let within = |k: &str, max: f64| b[k].as_f64().is_some_and(|x| x.abs() <= max);
    b["kind"] == "beacon"
        && b["base_id"].as_str().is_some_and(|s| {
            s.len() == 6
                && s.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
        && within("lat", 90.0)
        && within("lon", 180.0)
        && (b["lat"].as_f64(), b["lon"].as_f64()) != (Some(0.0), Some(0.0))
}

/// A whole number from 0 that the database can hold (64 bits with a sign).
fn whole(v: &Value) -> bool {
    v.as_i64().is_some_and(|n| n >= 0)
}

/// An `itc_packet` worth storing: channel, mode, link type, length and payload hex.
fn valid_itc_packet(v: &Value) -> bool {
    whole(&v["channel_hz"])
        && matches!(v["mode"].as_str(), Some("HR" | "FR"))
        && v["link_type"].as_u64().is_some_and(|t| t <= 255)
        && whole(&v["len"])
        && v["payload"]
            .as_str()
            .is_some_and(|s| s.len() % 2 == 0 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        && msg_time_ms(v).is_some()
}

/// Accept schema 1 EOT, HOT, DPU, ITC beacon and packet, probe and stats messages only.
fn parse(line: &str) -> Option<Incoming> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["schema"] != 1 {
        return None;
    }
    match v["type"].as_str()? {
        // `raw` may be missing, but the train model reads it as text
        "eot" | "hot" if !v["raw"].is_null() && !v["raw"].is_string() => None,
        "eot" if whole(&v["eot"]["unit_addr"]) => Some(Incoming::Frame(v)),
        "hot" if whole(&v["hot"]["unit_addr"]) => Some(Incoming::Frame(v)),
        "probe"
            if whole(&v["freq_hz"])
                && matches!(v["probe_as"].as_str(), Some(k @ ("eot" | "hot")) if whole(&v[k]["unit_addr"])) =>
        {
            Some(Incoming::Probe(v))
        }
        "dpu"
            if whole(&v["freq_hz"])
                && ["train_key", "addr", "role", "kind"]
                    .iter()
                    .all(|k| v["dpu"][k].is_string()) =>
        {
            Some(Incoming::Dpu(v))
        }
        "itc" if valid_itc_beacon(&v["itc"]) && msg_time_ms(&v).is_some() => {
            Some(Incoming::ItcBeacon(v))
        }
        "itc_packet" if valid_itc_packet(&v) => Some(Incoming::ItcPacket(v)),
        "stats" if v["uptime_s"].is_u64() && line.len() <= receivers::MAX_BYTES => {
            let mut v = v;
            receivers::clean(&mut v);
            Some(Incoming::Stats(v))
        }
        _ => None,
    }
}

/// Delete old messages with `delete`, and keep the numbers of [`stored`] right: to count all messages
/// again takes seconds in a large database.
fn delete_old<T>(
    st: &AppState,
    delete: impl FnOnce(&mut Db) -> Result<(counts::Deleted, T)>,
) -> Result<T> {
    // the same order of the locks as in `stored`
    let mut c = st.counts.lock().unwrap();
    // most of the counting, while new messages can be stored
    st.read().count(&mut c)?;
    let mut db = st.db.lock().unwrap();
    let r = db.count(&mut c).and_then(|_| {
        let (deleted, t) = delete(&mut db)?;
        db.count_deleted(&mut c, &deleted)?;
        Ok(t)
    });
    if r.is_err() {
        *c = Default::default(); // not known what is gone: count again
    }
    r
}

fn prune_loop(st: St, days: i64) {
    loop {
        let cutoff = chrono::Utc::now().timestamp_millis() - days * 86_400_000;
        let r = delete_old(&st, |db| Ok((db.prune(cutoff)?, ())))
            .and_then(|_| st.db.lock().unwrap().prune_train_records(cutoff));
        if let Err(e) = r {
            eprintln!("fredhub: prune failed: {e}");
        }
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

/// Days -> cutoff time (0 days: keep for ever).
fn cutoff_ms(now: i64, days: i64) -> i64 {
    if days > 0 {
        now - days * 86_400_000
    } else {
        i64::MIN
    }
}

fn prune_itc_loop(st: St, days: i64, raw_days: i64) {
    // the prune keeps wayside packets that the history points to: while the model is rebuilt,
    // the history is not complete yet
    while !st.itc_ready.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_secs(10));
    }
    // where the wayside packets of the next run start: those before are looked at only once
    let mut from = i64::MIN;
    loop {
        let now = chrono::Utc::now().timestamp_millis();
        let cutoff = cutoff_ms(now, days);
        let raw = if raw_days > 0 {
            cutoff_ms(now, raw_days).max(cutoff)
        } else {
            cutoff
        };
        let mut prune = itc_store::ItcPrune::new(cutoff, raw, from);
        let r = loop {
            // new messages are stored between the steps
            let step = delete_old(&st, |db| {
                let more = db.prune_itc_step(&mut prune)?;
                let itc = std::mem::take(&mut prune.by_type);
                Ok((
                    counts::Deleted {
                        itc,
                        ..Default::default()
                    },
                    more,
                ))
            });
            match step {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => break Err(e),
            }
            // a packet can be stored late, so not exactly from here
            from = raw.saturating_sub(86_400_000);
            let mut db = st.db.lock().unwrap();
            break db
                .prune_itc_model(cutoff)
                .and_then(|_| db.prune_itc_stats(now));
        };
        if prune.deleted > 100_000 {
            eprintln!("fredhub: {} old ITC packets deleted", prune.deleted);
        }
        if let Err(e) = r {
            eprintln!("fredhub: ITC prune failed: {e}");
        }
        std::thread::sleep(std::time::Duration::from_secs(3600));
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

async fn api_passes(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let passes = st.read().recent_passes(q.get(50))?;
    Ok(Json(serde_json::to_value(passes)?))
}

async fn api_pass(State(st): State<St>, Path(id): Path<i64>) -> ApiResult<Response> {
    let db = st.read();
    let Some(pass) = db.pass(id)? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let frames = db.pass_frames(id)?;
    Ok(Json(serde_json::json!({ "pass": pass, "frames": frames })).into_response())
}

/// EOT units (A10): each with its trains, the last HOT polling and the brake pipe range.
async fn api_units(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let units = st.read().equipment_units(q.get(200))?;
    Ok(Json(Value::Array(units)))
}

async fn api_unit(
    State(st): State<St>,
    Path(addr): Path<i64>,
    Query(q): Query<Limit>,
) -> ApiResult<Json<Value>> {
    let (passes, trains, (poll, hot)) = {
        let db = st.read();
        (
            db.unit_passes(addr, q.get(100))?,
            db.unit_records(addr)?,
            db.unit_polling(addr)?,
        )
    };
    Ok(Json(serde_json::json!({
        "unit_addr": addr, "passes": passes, "trains": trains,
        "last_polling_ms": poll, "hot_frames": hot,
    })))
}

/// How many messages are stored, and the ITC packets of each link type.
async fn stored(st: &St) -> Result<(db::Totals, Vec<(i64, i64)>)> {
    // the first time it counts every stored message: not on a thread that serves the other pages
    let st = st.clone();
    tokio::task::spawn_blocking(move || {
        // the lock first, so that each count reads a newer state of the database than the last one
        let mut c = st.counts.lock().unwrap();
        let db = st.read();
        db.count(&mut c)?;
        Ok((db.totals_with(&c)?, c.itc_types()))
    })
    .await?
}

async fn api_stats(State(st): State<St>) -> ApiResult<Json<Value>> {
    let (t, itc) = stored(&st).await?;
    let by_type: serde_json::Map<String, Value> = itc
        .iter()
        .map(|&(ty, n)| (format!("{ty:#04x}"), n.into()))
        .collect();
    Ok(Json(serde_json::json!({
        "totals": t,
        "itc_packets": {"total": itc.iter().map(|x| x.1).sum::<i64>(), "by_type": by_type},
        "received": st.received.load(Ordering::Relaxed),
        "rejected": st.rejected.load(Ordering::Relaxed),
        "queue": {"messages": st.inbox.counts().0, "dropped": st.inbox.counts().1},
        "live_messages": *st.live_counts.lock().unwrap(),
        "train_model": st.model_stats.lock().unwrap().json(),
        "started_ms": st.started_ms,
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/static_files.rs"));
}

/// Served paths that moved when the browser code was split into modules (0.12.0): pages
/// loaded from an older index.html keep working.
fn static_alias(path: &str) -> std::borrow::Cow<'_, str> {
    match path {
        "vendor/leaflet.js" => "vendor/leaflet/leaflet.js".into(),
        "vendor/leaflet.css" => "vendor/leaflet/leaflet.css".into(),
        p if p.starts_with("vendor/images/") => {
            format!("vendor/leaflet/images/{}", &p["vendor/images/".len()..]).into()
        }
        p => p.into(),
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|x| x.1) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// A file from `static/` (embedded at build time). `index.html` asks for the files below `f/HASH/`
/// (`build.rs`): the browser keeps them for a year, because other files have another hash. It asks each
/// time whether `index.html` is new, so an update is picked up at once. The plain addresses still
/// work, for a page from before 0.39.0: the browser revalidates them with the ETag, the vendored
/// Leaflet after a day. A browser that accepts gzip gets the form that `build.rs` compressed, which has
/// an ETag of its own.
fn static_file(path: &str, req: &HeaderMap) -> Response {
    let mut keep = None;
    let path = match path.strip_prefix("f/").and_then(|p| p.split_once('/')) {
        Some((embedded::FILES_HASH, p)) => {
            keep = Some("public, max-age=31536000, immutable");
            p
        }
        // a page of another version. It must not get files of two versions, but `first.js`: that one
        // loads the page again when a file is missing
        Some((_, p @ "js/first.js")) => {
            keep = Some("no-store");
            p
        }
        Some(_) => {
            return (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response()
        }
        None => path,
    };
    let path = static_alias(path);
    let Some((_, hash, plain, gz)) = embedded::STATIC_FILES.iter().find(|f| f.0 == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let zip = !gz.is_empty() && accepts_gzip(req);
    let etag = if zip {
        format!("\"{hash}-gzip\"")
    } else {
        format!("\"{hash}\"")
    };
    let cache = if let Some(k) = keep {
        k
    } else if path.starts_with("vendor/") {
        "max-age=86400"
    } else {
        "no-cache"
    };
    let known = is_known(req, &etag);
    let mut r = if known {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let body = if zip { *gz } else { *plain };
        ([(header::CONTENT_TYPE, content_type(&path))], body).into_response()
    };
    let h = r.headers_mut();
    h.insert(header::ETAG, etag.parse().expect("hex"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if !gz.is_empty() {
        h.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    if zip && !known {
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    r
}

/// Whether the client has the answer with this ETag. (A proxy can make the tag weak: W/"...")
fn is_known(req: &HeaderMap, etag: &str) -> bool {
    req.get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag)
        })
}

/// JSON that seldom changes, with an ETag: a browser that has it gets 304 without a body.
fn json_with_etag(req: &HeaderMap, v: &Value) -> Response {
    use std::hash::{Hash, Hasher};
    let body = v.to_string();
    // the hash is the same for the same program only, and that is enough
    let mut h = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut h);
    let etag = format!("\"{:016x}\"", h.finish());
    let mut r = if is_known(req, &etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
    };
    let h = r.headers_mut();
    // weak: the compressed answer has the same tag
    h.insert(header::ETAG, format!("W/{etag}").parse().expect("hex"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// Whether the request accepts gzip (`gzip;q=0` says no).
fn accepts_gzip(req: &HeaderMap) -> bool {
    req.get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            parts.next().is_some_and(|n| n.eq_ignore_ascii_case("gzip"))
                && !parts.any(|p| {
                    p.strip_prefix("q=")
                        .is_some_and(|q| q.parse::<f32>().is_ok_and(|q| q <= 0.0))
                })
        })
}

/// Answers from this size are compressed: a smaller one fits in one network packet anyway.
const COMPRESS_FROM: u16 = 1024;

/// Compression of the API answers, at the fastest level. The live socket is not affected, the
/// static files are compressed before (`build.rs`).
fn compression() -> CompressionLayer<impl Predicate> {
    CompressionLayer::new()
        .quality(CompressionLevel::Fastest)
        .compress_when(SizeAbove::new(COMPRESS_FROM).and(NotForContentType::IMAGES))
}

async fn static_fallback(uri: axum::http::Uri, req: HeaderMap) -> Response {
    let p = uri.path().trim_start_matches('/');
    if p.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    static_file(p, &req)
}

/// Distance to the track for the speed estimate: configured, else the nearest main line, else
/// the nearest line of any kind.
fn track_distance(st: &AppState) -> (Option<f64>, &'static str) {
    if let Some(d) = st.cfg.track_distance_m {
        return (Some(d), "configured");
    }
    match st.tracks.lock().unwrap().as_ref().map(|t| t.nearest()) {
        Some((_, Some(m))) => (Some(m.distance_m), "nearest_main_line"),
        Some((Some(a), None)) => (Some(a.distance_m), "nearest_line"),
        _ => (None, "unknown"),
    }
}

/// The distances of the lines that a train can be on, for the speed estimate: the configured one
/// alone, else those of the railway lines near the station, the one of [`track_distance`] first.
fn track_distances(st: &AppState) -> Vec<f64> {
    if let Some(d) = st.cfg.track_distance_m {
        return vec![d];
    }
    let t = st.tracks.lock().unwrap();
    t.as_ref().map(|t| t.distances()).unwrap_or_default()
}

/// A decoder counts as live while its stats arrive at least this often.
const SOURCE_LIVE_MS: i64 = 5 * 60_000;

/// Which decoders (eot, hot, itc, dpu) sent stats in the last few minutes, from the `channel`
/// of their stats messages. The UI shows only what the live decoders can supply.
fn sources(decoders: &BTreeMap<String, (i64, Value)>, now: i64) -> Value {
    let mut out = serde_json::Map::new();
    let mut bands = serde_json::Map::new();
    for k in ["eot", "hot", "itc", "dpu"] {
        out.insert(
            k.into(),
            serde_json::json!({"live": false, "last_ms": null}),
        );
    }
    for (ms, v) in decoders.values() {
        let Some(ch) = v["channel"].as_str() else {
            continue;
        };
        let enabled = v["enabled"].as_bool() != Some(false);
        // DPU runs on two receivers: dpu-457925000 is the 457 MHz band, dpu-452925000 the 452
        if let Some(band) = ch
            .strip_prefix("dpu-")
            .and_then(|hz| hz.get(..3))
            .filter(|b| b.bytes().all(|c| c.is_ascii_digit()))
        {
            let e = bands
                .entry(band.to_owned())
                .or_insert_with(|| serde_json::json!({"live": false, "last_ms": null}));
            if enabled && e["last_ms"].as_i64().is_none_or(|l| *ms > l) {
                e["last_ms"] = (*ms).into();
            }
            if enabled && now - ms < SOURCE_LIVE_MS {
                e["live"] = true.into();
            }
        }
        let kind = if ch.starts_with("dpu-") { "dpu" } else { ch };
        let Some(e) = out.get_mut(kind) else { continue };
        if enabled && e["last_ms"].as_i64().is_none_or(|l| *ms > l) {
            e["last_ms"] = (*ms).into();
        }
        if enabled && now - ms < SOURCE_LIVE_MS {
            e["live"] = true.into();
        }
    }
    serde_json::json!({"sources": out, "dpu_bands": bands})
}

/// Adds `since_ms` to each source: when it last became live or not live. A source that went
/// silent changed state when its last stats grew older than the live window; one that came back
/// changed with the stats that brought it back. Before any change: the hub's start.
fn stamp_since(sources: &mut Value, since: &mut BTreeMap<String, (bool, i64)>, started_ms: i64) {
    let Some(m) = sources.as_object_mut() else {
        return;
    };
    for (k, e) in m.iter_mut() {
        let live = e["live"].as_bool().unwrap_or(false);
        let last = e["last_ms"].as_i64();
        let entry = since.entry(k.clone()).or_insert((live, started_ms));
        if entry.0 != live {
            let at = match (live, last) {
                (true, Some(l)) => l,
                (false, Some(l)) => l + SOURCE_LIVE_MS,
                _ => started_ms,
            };
            *entry = (live, at.max(entry.1));
        }
        e["since_ms"] = entry.1.into();
    }
}

/// Full view (map, line diagram, train positions) needs ITC, EOT and HOT all live.
fn view_mode(sources: &Value) -> &'static str {
    let live = |k: &str| sources[k]["live"].as_bool().unwrap_or(false);
    if live("itc") && live("eot") && live("hot") {
        "full"
    } else {
        "table"
    }
}

/// Sources and DPU bands now, with `since_ms` kept up to date.
fn source_state(st: &AppState, now: i64) -> Value {
    let mut v = sources(&st.decoders.lock().unwrap(), now);
    let mut since = st.source_since.lock().unwrap();
    stamp_since(&mut v["sources"], &mut since, st.started_ms);
    // the bands' state is tracked under their own keys
    let mut bands = std::mem::take(&mut v["dpu_bands"]);
    let mut b = BTreeMap::new();
    for (k, x) in since
        .iter()
        .filter_map(|(k, x)| k.strip_prefix("dpu-").map(|b| (b, x)))
    {
        b.insert(k.to_owned(), *x);
    }
    // a band appears with its first stats: before them it was not live
    for k in bands.as_object().into_iter().flat_map(|m| m.keys()) {
        b.entry(k.clone()).or_insert((false, st.started_ms));
    }
    stamp_since(&mut bands, &mut b, st.started_ms);
    for (k, x) in b {
        since.insert(format!("dpu-{k}"), x);
    }
    v["dpu_bands"] = bands;
    v
}

async fn api_config(State(st): State<St>) -> Json<Value> {
    let (d, src) = track_distance(&st);
    let mut v = serde_json::to_value(&st.cfg).unwrap_or_default();
    let now = chrono::Utc::now().timestamp_millis();
    let state = source_state(&st, now);
    v["mode"] = view_mode(&state["sources"]).into();
    v["sources"] = state["sources"].clone();
    let stored = st.read().stored_sources().unwrap_or_else(|e| {
        eprintln!("fredhub: stored messages: {e}");
        [true; 4] // not known: no text about a new installation
    });
    for (k, stored) in ["eot", "hot", "itc", "dpu"].into_iter().zip(stored) {
        let e = &mut v["sources"][k];
        e["seen"] = (stored || !e["last_ms"].is_null()).into();
    }
    v["dpu_bands"] = state["dpu_bands"].clone();
    v["source_live_ms"] = SOURCE_LIVE_MS.into();
    v["version"] = env!("CARGO_PKG_VERSION").into();
    v["files"] = embedded::FILES_HASH.into();
    v["now_ms"] = now.into();
    let station = st.cfg.lat.zip(st.cfg.lon);
    let (line, lines) = match st.read().line_info(station) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("fredhub: line data: {e}");
            (Value::Null, Value::Array(vec![]))
        }
    };
    v["line"] = line;
    v["lines"] = lines;
    v["itc_visit_gap_ms"] = st.itc_gap_ms.into();
    v["track_distance_m"] = serde_json::json!(d);
    v["track_distance_source"] = serde_json::json!(src);
    Json(v)
}

/// Positions of the station's line's waysides in milepost order (empty without line data).
fn line_corridor(st: &AppState, lat: f64, lon: f64) -> Vec<[f64; 2]> {
    let Ok(v) = st.read().line_geometry(Some((lat, lon))) else {
        return Vec::new();
    };
    v["waysides"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| Some([w["lat"].as_f64()?, w["lon"].as_f64()?]))
        .collect()
}

/// Railway lines near the station (from OpenStreetMap) and the nearest ones.
async fn api_tracks(State(st): State<St>, req: HeaderMap) -> ApiResult<Response> {
    let t = st.tracks.lock().unwrap();
    let Some(t) = t.as_ref() else {
        return Ok((
            StatusCode::NOT_FOUND,
            "no railway lines (FREDHUB_LAT/LON unset, FREDHUB_MAP=off, or not fetched yet)",
        )
            .into_response());
    };
    let (nearest, nearest_main) = t.nearest();
    let v = serde_json::json!({
        "fetched_ms": t.fetched_ms, "radius_m": t.radius_m,
        "corridor_m": t.corridor_m, "corridor_points": t.corridor.len(),
        "nearest": nearest, "nearest_main": nearest_main, "lines": t.lines,
    });
    Ok(json_with_etag(&req, &v))
}

/// Rail crossings near the station, from the inventory of the Federal Railroad Administration.
async fn api_crossings(State(st): State<St>, req: HeaderMap) -> ApiResult<Response> {
    let c = st.crossings.lock().unwrap().clone();
    let Some(c) = c else {
        return Ok((
            StatusCode::NOT_FOUND,
            "no rail crossings (FREDHUB_LAT/LON unset, FREDHUB_MAP=off, or not fetched yet)",
        )
            .into_response());
    };
    let v = serde_json::json!({
        "fetched_ms": c.fetched_ms, "radius_m": c.radius_m, "crossings": c.crossings,
    });
    Ok(json_with_etag(&req, &v))
}

/// Mileposts near the station, from the milepost file of the Federal Railroad Administration.
async fn api_mileposts(State(st): State<St>, req: HeaderMap) -> ApiResult<Response> {
    let c = st.mileposts.lock().unwrap().clone();
    let Some(c) = c else {
        return Ok((
            StatusCode::NOT_FOUND,
            "no mileposts (FREDHUB_LAT/LON unset, FREDHUB_MAP=off, or not fetched yet)",
        )
            .into_response());
    };
    let v = serde_json::json!({
        "fetched_ms": c.fetched_ms, "radius_m": c.radius_m, "mileposts": c.mileposts,
    });
    Ok(json_with_etag(&req, &v))
}

#[derive(Deserialize)]
struct TrainsQuery {
    /// Look back this many hours (default 24, max 24*31).
    hours: Option<i64>,
    /// Records whose span overlaps [since, until] (ms; instead of `hours`).
    since: Option<i64>,
    until: Option<i64>,
    /// `anchor` (when the train was at the station) or `end` (the span's end; the default
    /// without the 0.15.0 parameters).
    sort: Option<String>,
    /// Comma-separated record classes (train, locos_only, polling, idle, dpu_only).
    class: Option<String>,
    /// Road number, EOT unit or radio ID.
    q: Option<String>,
    /// Direction name (`direction.value`).
    dir: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    /// `csv` for a CSV file of every record that passes the filters.
    format: Option<String>,
}

/// Records or trains in one answer of `/api/trains?hours=` and `/api/dpu`: the newest ones.
const HISTORY_LIMIT: usize = 1000;

impl TrainsQuery {
    /// Whether any 0.15.0 list parameter is given (else the list is as before: no class, no
    /// paging, sorted by the span's end).
    fn is_list(&self) -> bool {
        self.since.is_some()
            || self.until.is_some()
            || self.sort.is_some()
            || self.class.is_some()
            || self.q.is_some()
            || self.dir.is_some()
            || self.offset.is_some()
            || self.limit.is_some()
            || self.format.is_some()
    }
}

fn train_json(db: &Db, t: &trains::Train, tracks_m: &[f64], with_bursts: bool) -> Result<Value> {
    let pts = db.unit_points(t.unit_addr, t.start_ms, t.end_ms)?;
    let mut t = t.clone();
    t.settle(&pts);
    let a = trains::analyse(&pts, t.kind, tracks_m);
    let mut v = serde_json::to_value(&t)?;
    v["transmitters"] = serde_json::to_value(&a.transmitters)?;
    v["speed"] = a.doppler().json;
    if with_bursts {
        v["bursts"] = Value::Array(
            a.bursts
                .iter()
                .map(|b| {
                    let mut j = serde_json::to_value(b).unwrap_or_default();
                    let tx = a.transmitters.iter().position(|x| x.via == b.via);
                    j["transmitter"] = tx.unwrap_or(0).into();
                    j
                })
                .collect(),
        );
        v["hot"] = serde_json::to_value(pts.iter().filter(|p| p.hot).collect::<Vec<_>>())?;
    }
    Ok(v)
}

/// Trains of the last hours, newest first: the joined records of the train model (with the
/// EOT presence's fields at the top level, as before 0.11.0), or the EOT presences alone while
/// the model is first built (`model_ready` false).
async fn api_trains(State(st): State<St>, Query(q): Query<TrainsQuery>) -> ApiResult<TrainsReply> {
    let hours = q.hours.unwrap_or(24).clamp(1, 24 * 31);
    let now = chrono::Utc::now().timestamp_millis();
    let (track_m, _) = track_distance(&st);
    let tracks_m = track_distances(&st);
    let db = st.read();
    if st.trains_ready.load(Ordering::Acquire) && q.is_list() {
        let csv = q.format.as_deref() == Some("csv");
        let lq = train_list::Query {
            since: q.since.unwrap_or(now - hours * 3_600_000),
            until: q.until.unwrap_or(i64::MAX),
            sort: if q.sort.as_deref() == Some("end") {
                train_list::Sort::End
            } else {
                train_list::Sort::Anchor
            },
            classes: q
                .class
                .as_deref()
                .unwrap_or("")
                .split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_owned)
                .collect(),
            q: q.q.clone().filter(|x| !x.trim().is_empty()),
            dir: q.dir.clone(),
            offset: q.offset.unwrap_or(0),
            limit: q.limit.unwrap_or(100).clamp(1, 1000),
        };
        if csv {
            let ids = db.train_ids(&lq)?;
            return Ok(TrainsReply::Csv(csv_body(st.clone(), lq, ids)));
        }
        let mut list = db.train_list(&lq)?;
        itc::inferred::add_to_trains(&mut list.trains);
        return Ok(TrainsReply::Json(Json(serde_json::json!({
            "since_ms": lq.since, "until_ms": q.until, "sort": if lq.sort == train_list::Sort::End { "end" } else { "anchor" },
            "track_distance_m": track_m, "model_ready": true, "trains": list.trains,
            "counts": list.counts, "total": list.total, "ambiguous": list.ambiguous,
            "offset": lq.offset, "limit": lq.limit,
        }))));
    }
    if st.trains_ready.load(Ordering::Acquire) {
        let since = now - hours * 3_600_000;
        let mut list = db.train_records(since, HISTORY_LIMIT as i64)?;
        itc::inferred::add_to_trains(&mut list);
        let total = if list.len() < HISTORY_LIMIT {
            list.len() as i64
        } else {
            db.train_records_count(since)?
        };
        return Ok(TrainsReply::Json(Json(serde_json::json!({
            "hours": hours, "track_distance_m": track_m, "model_ready": true, "trains": list,
            "limit": HISTORY_LIMIT, "total": total, "truncated": total > list.len() as i64,
        }))));
    }
    // passes that started earlier but continue into the window are included whole
    let passes = db.passes_between(now - hours * 3_600_000, now)?;
    let mut list = trains::group(&passes, st.cfg.train_gap_ms);
    list.sort_by_key(|t| std::cmp::Reverse(t.end_ms));
    let total = list.len();
    list.truncate(HISTORY_LIMIT);
    let out: Vec<Value> = list
        .iter()
        .map(|t| train_json(&db, t, &tracks_m, false))
        .collect::<Result<_>>()?;
    Ok(TrainsReply::Json(Json(
        serde_json::json!({ "hours": hours, "track_distance_m": track_m, "model_ready": false, "trains": out,
            "limit": HISTORY_LIMIT, "total": total, "truncated": total > out.len() }),
    )))
}

/// Records read at once for the CSV file.
const CSV_STEP: usize = 200;

/// The CSV file of these records. They are read in steps while the file goes out, so that a year of
/// trains does not have to fit into the memory, and other requests get the database between them.
fn csv_body(st: St, q: train_list::Query, ids: Vec<i64>) -> axum::body::Body {
    let head = format!("{}\n", train_list::CSV_HEADER);
    let job = std::sync::Arc::new((st, q, ids));
    let steps = futures_util::stream::unfold((0, head), move |(at, mut out)| {
        let job = job.clone();
        async move {
            if at > 0 && at >= job.2.len() {
                return None;
            }
            let to = at + CSV_STEP;
            let part = tokio::task::spawn_blocking(move || {
                let (st, q, ids) = &*job;
                st.read().train_csv(q, &ids[at..to.min(ids.len())])
            })
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
            // an error ends the connection before the end of the file, so the browser reports it
            Some(match part {
                Ok(p) => {
                    out.push_str(&p);
                    (Ok(out), (to, String::new()))
                }
                Err(e) => {
                    eprintln!("fredhub: CSV file: {e}");
                    (Err(std::io::Error::other(e)), (usize::MAX, String::new()))
                }
            })
        }
    });
    axum::body::Body::from_stream(steps)
}

enum TrainsReply {
    Json(Json<Value>),
    Csv(axum::body::Body),
}

impl IntoResponse for TrainsReply {
    fn into_response(self) -> Response {
        match self {
            TrainsReply::Json(j) => j.into_response(),
            TrainsReply::Csv(s) => (
                [
                    (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                    (
                        header::CONTENT_DISPOSITION,
                        "attachment; filename=\"fredhub-trains.csv\"",
                    ),
                ],
                s,
            )
                .into_response(),
        }
    }
}

#[derive(Deserialize)]
struct LookupQuery {
    part: Option<String>,
    /// A record id that may have gone away (`#/train/{id}?t=`).
    id: Option<i64>,
    t: Option<i64>,
}

/// Finds a record by one of its parts (old links: `#/train/{unit}/{start}`, `#/dpu/{id}`), else
/// the record holding the train of an id that went away (`id`: its parts changed, e.g. the first
/// passage of its wayside track), else the one nearest a time.
async fn api_train_lookup(
    State(st): State<St>,
    Query(q): Query<LookupQuery>,
) -> ApiResult<Response> {
    let hit = st
        .read()
        .train_record_lookup(q.part.as_deref(), q.id, q.t)?;
    Ok(match hit {
        Some((id, anchor_ms)) => {
            Json(serde_json::json!({"id": id, "anchor_ms": anchor_ms})).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    })
}

/// One joined train, with the bursts and HOT frames of its EOT part and the base handovers of
/// its locomotives' visits, as the Train page reads it ([`train_page::detail`]).
async fn api_train_record(State(st): State<St>, Path(id): Path<i64>) -> ApiResult<Response> {
    let tracks_m = track_distances(&st);
    let db = st.read();
    let Some(mut r) = db.train_record(id)? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if let (Some(unit), Some(start)) = (
        r["eot"]["unit_addr"].as_i64(),
        r["eot"]["start_ms"].as_i64(),
    ) {
        let gap = st.cfg.train_gap_ms;
        let passes: Vec<db::Pass> = db
            .passes_between(start - gap, i64::MAX)?
            .into_iter()
            .filter(|p| p.unit_addr == unit)
            .collect();
        if let Some(t) = trains::group(&passes, gap)
            .into_iter()
            .find(|t| t.start_ms == start)
        {
            let d = train_json(&db, &t, &tracks_m, true)?;
            r["bursts"] = d["bursts"].clone();
            r["hot"] = d["hot"].clone();
        }
    }
    itc::inferred::add_to_trains([&mut r]);
    let mut visits = Vec::new();
    for l in r["locos"].as_array().cloned().unwrap_or_default() {
        if let (Some(radio), Some(vid)) = (l["radio_id"].as_str(), l["visit_id"].as_i64()) {
            visits.extend(db.itc_visit(radio, vid)?);
        }
    }
    r["visits"] = Value::Array(visits);
    let lines = db.itc_lines()?;
    drop(db);
    let active = st.active.lock().unwrap().get(&id).map(|x| x.1.clone());
    Ok(Json(train_page::detail(r, &lines, active.as_ref())).into_response())
}

/// Full rebuilds of the last day (records that close late, ids, joins across hours).
const FULL_EVERY_MS: i64 = 5 * 60_000;
/// Fast update of the open records: at most this often, after new evidence.
const FAST_EVERY_MS: i64 = 5_000;

/// The lines without imported data are learned again from their trains this often.
const ROUTES_EVERY_MS: i64 = 60 * 60_000;

/// Learn the routes of the lines without imported data. After an error the last ones stay.
fn learn_routes(st: &AppState, now: i64) {
    match train_model::Store::read(st, |db| db.learned_routes(now)) {
        Ok(r) => *st.routes.lock().unwrap() = Arc::new(r.into_iter().map(Arc::new).collect()),
        Err(e) => eprintln!("fredhub: learning the lines failed: {e}"),
    }
}

/// Build the train model from the stored data (all of it when the model version changed or
/// the line data was imported, the newer part when the ITC model version changed), then keep it current: the open records within seconds of new
/// evidence (A4), the last day every [`FULL_EVERY_MS`]. Each update sends the `train` live
/// messages for the active trains that changed.
fn train_model_loop(st: St) {
    while !st.itc_ready.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let station = st.cfg.lat.zip(st.cfg.lon);
    let gap = st.cfg.train_gap_ms;
    // 0, not i64::MIN: `now - i64::MIN` overflows (wraps in release, so nothing would ever run)
    let (mut last_full, mut last_fast, mut last_refresh) = (0i64, 0i64, 0i64);
    let mut last_learn = 0i64;
    loop {
        let now = chrono::Utc::now().timestamp_millis();
        let tracks_m = track_distances(&st);
        // before a rebuild: it needs the rear devices of the records that a rebuild clears first
        if now - last_learn >= ROUTES_EVERY_MS || !st.trains_ready.load(Ordering::Acquire) {
            learn_routes(&st, now);
            last_learn = now;
        }
        if !st.trains_ready.load(Ordering::Acquire) {
            let t0 = std::time::Instant::now();
            let current = st.read().train_model_current().unwrap_or(false);
            if !current {
                let itc_from = cutoff_ms(now, st.cfg.itc_retention_days);
                match train_model::rebuild_all(&*st, now, itc_from, gap, &tracks_m, station) {
                    Ok((n, kept)) => eprintln!(
                        "fredhub: train model built from the stored data: {n} records in {:.1} s{}",
                        t0.elapsed().as_secs_f64(),
                        if kept > 0 {
                            format!(" ({kept} older records kept as they were)")
                        } else {
                            String::new()
                        }
                    ),
                    Err(e) => {
                        eprintln!("fredhub: train model build failed: {e}");
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        continue;
                    }
                }
            }
            st.trains_ready.store(true, Ordering::Release);
            // line data imported since the check or during the rebuild: build them again. (An
            // import after this check sets `trains_ready` back by itself.)
            if !st.read().train_model_current().unwrap_or(true) {
                st.trains_ready.store(false, Ordering::Release);
                continue;
            }
        }
        let mut ran = false;
        if now - last_full >= FULL_EVERY_MS {
            st.train_dirty.store(false, Ordering::Release);
            let t0 = std::time::Instant::now();
            if let Err(e) = train_model::update(
                &*st,
                train_model::Update::Full,
                now,
                gap,
                &tracks_m,
                station,
            ) {
                eprintln!("fredhub: train model update failed: {e}");
            }
            st.model_stats.lock().unwrap().add(
                train_model::Update::Full,
                t0.elapsed().as_secs_f64() * 1000.0,
            );
            (last_full, last_fast, ran) = (now, now, true);
        } else if now - last_fast >= FAST_EVERY_MS && st.train_dirty.swap(false, Ordering::AcqRel) {
            let t0 = std::time::Instant::now();
            if let Err(e) = train_model::update(
                &*st,
                train_model::Update::Fast,
                now,
                gap,
                &tracks_m,
                station,
            ) {
                eprintln!("fredhub: train model fast update failed: {e}");
            }
            st.model_stats.lock().unwrap().add(
                train_model::Update::Fast,
                t0.elapsed().as_secs_f64() * 1000.0,
            );
            (last_fast, ran) = (now, true);
        }
        // states also change with time alone (approaching -> passing -> leaving -> gone)
        let has_active = !st.active.lock().unwrap().is_empty();
        if ran || (has_active && now - last_refresh >= FAST_EVERY_MS) {
            refresh_active(&st, now, station);
            last_refresh = now;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Work out the active trains again and send a `train` message for each that is new,
/// changed or gone.
fn refresh_active(st: &AppState, now: i64, station: Option<(f64, f64)>) {
    let trains = match st.read().live_now(
        now,
        station,
        st.crossings.lock().unwrap().clone(),
        st.cfg.approach_max_mi,
    ) {
        Ok((t, _)) => t,
        Err(e) => {
            eprintln!("fredhub: active trains failed: {e}");
            return;
        }
    };
    if let Some(m) = &st.mqtt {
        m.lock().unwrap().update(&trains, now);
    }
    let events = active::diff(&mut st.active.lock().unwrap(), &trains);
    st.model_stats.lock().unwrap().refreshes += 1;
    for e in events {
        publish(st, "train", e.to_string());
    }
}

/// Trains approaching, passing and just passed, with state, position and ETA, and the
/// locomotives heard that are on no train (A2).
async fn api_trains_active(State(st): State<St>) -> ApiResult<Json<Value>> {
    let now = chrono::Utc::now().timestamp_millis();
    let station = st.cfg.lat.zip(st.cfg.lon);
    let (trains, locos) = st.read().live_now(
        now,
        station,
        st.crossings.lock().unwrap().clone(),
        st.cfg.approach_max_mi,
    )?;
    Ok(Json(serde_json::json!({
        "now_ms": now,
        "model_ready": st.trains_ready.load(Ordering::Acquire),
        "trains": trains,
        "locos": locos,
        "active_ms": active::ACTIVE_MS,
        "leave_ms": active::LEAVE_MS,
    })))
}

/// One train with its bursts, for the detail view.
/// Newest frames found on fredd probe channels.
async fn api_probe(State(st): State<St>, Query(q): Query<Limit>) -> ApiResult<Json<Value>> {
    let rows = st.read().probe_frames(q.get(100))?;
    Ok(Json(Value::Array(rows)))
}

/// Distributed power trains of the last hours, newest first.
async fn api_dpu(State(st): State<St>, Query(q): Query<TrainsQuery>) -> ApiResult<Json<Value>> {
    let hours = q.hours.unwrap_or(24).clamp(1, 24 * 31);
    let limit = q.limit.unwrap_or(HISTORY_LIMIT).clamp(1, HISTORY_LIMIT);
    let now = chrono::Utc::now().timestamp_millis();
    let from = now - hours * 3_600_000;
    // a month has many messages: not on a thread that serves the other pages
    let (list, more) = tokio::task::spawn_blocking(move || {
        st.read().dpu_trains(from, now, st.cfg.train_gap_ms, limit)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(serde_json::json!({
        "hours": hours, "trains": list, "limit": limit, "truncated": more,
    })))
}

/// One DPU train (by the id of its first message) with all its messages, oldest first.
async fn api_dpu_train(State(st): State<St>, Path(id): Path<i64>) -> ApiResult<Response> {
    let gap = st.cfg.train_gap_ms;
    let rows = st.read().dpu_train(id, gap)?;
    let Some(train) = dpu::group(&rows, gap).into_iter().next() else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok(Json(serde_json::json!({ "train": train, "messages": rows })).into_response())
}

/// ITC base stations heard, with their positions.
async fn api_itc(State(st): State<St>) -> ApiResult<Json<Value>> {
    let bases = st.read().itc_bases()?;
    Ok(Json(serde_json::json!({ "bases": bases })))
}

/// Count the stored ITC packets of the last [`itc_stats::KEEP_MS`] that the network stats have
/// not seen (a database from before 0.19.0, or one an older release wrote to), in batches so
/// live packets get the lock in between. New packets are counted as they are stored.
fn itc_stats_catch_up(st: St, mut cursor: i64) {
    let t0 = std::time::Instant::now();
    let since = chrono::Utc::now().timestamp_millis() - itc_stats::KEEP_MS;
    let mut total = 0;
    loop {
        let r = st
            .db
            .lock()
            .unwrap()
            .itc_stats_catch_up(cursor, 5_000, since);
        match r {
            Ok((_, 0)) => break,
            Ok((c, n)) => {
                cursor = c;
                total += n;
            }
            Err(e) => {
                eprintln!("fredhub: ITC stats catch-up failed at packet {cursor}: {e}");
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        }
    }
    if total > 0 {
        eprintln!(
            "fredhub: ITC network stats counted from {total} stored packets in {:.1} s",
            t0.elapsed().as_secs_f64()
        );
    }
}

/// Apply the stored ITC packets the model has not seen (a database from 0.10.0, or a new model
/// version), in batches so live packets get the lock in between, then switch to live updates.
fn itc_catch_up(st: St, mut cursor: i64) {
    let t0 = std::time::Instant::now();
    let mut total = 0;
    loop {
        let mut db = st.db.lock().unwrap();
        match db.itc_model_catch_up(cursor, 2000, st.itc_gap_ms) {
            Ok((_, 0)) => {
                st.itc_ready.store(true, Ordering::Release);
                break;
            }
            Ok((c, n)) => {
                cursor = c;
                total += n;
            }
            Err(e) => {
                eprintln!("fredhub: ITC model catch-up failed at packet {cursor}: {e}");
                drop(db);
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        }
    }
    if total > 0 {
        eprintln!(
            "fredhub: ITC model built from {total} stored packets in {:.1} s",
            t0.elapsed().as_secs_f64()
        );
    }
}

#[derive(Deserialize)]
struct ItcQuery {
    limit: Option<i64>,
    since: Option<i64>,
    until: Option<i64>,
    before: Option<i64>,
    min_sightings: Option<i64>,
    radio: Option<String>,
    #[serde(rename = "type")]
    link_type: Option<String>,
    id: Option<String>,
}
impl ItcQuery {
    fn limit(&self, default: i64) -> i64 {
        self.limit.unwrap_or(default).clamp(1, 1000)
    }
}

fn bad_request(msg: &str) -> Response {
    (StatusCode::BAD_REQUEST, msg.to_owned()).into_response()
}

/// Locomotives: every radio ID -> road number binding, newest first, with `now`,
/// `serving_base` and `trains` (A9); radios heard without a number in `without_number`.
async fn api_itc_locos(State(st): State<St>) -> ApiResult<Json<Value>> {
    let now = chrono::Utc::now().timestamp_millis();
    let v = st.read().equipment_locos(now, st.itc_gap_ms)?;
    Ok(Json(v))
}

async fn api_itc_loco(
    State(st): State<St>,
    Path(radio): Path<String>,
    Query(q): Query<ItcQuery>,
) -> ApiResult<Response> {
    let radio = radio.to_ascii_lowercase();
    Ok(
        match st.read().equipment_loco(
            &radio,
            q.limit(200),
            chrono::Utc::now().timestamp_millis(),
            st.itc_gap_ms,
        )? {
            Some(v) => Json(v).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
    )
}

/// Locomotive visits with their base handover, newest first.
async fn api_itc_visits(State(st): State<St>, Query(q): Query<ItcQuery>) -> ApiResult<Json<Value>> {
    let radio = q.radio.as_deref().map(str::to_ascii_lowercase);
    let visits = st.read().itc_visits(
        radio.as_deref(),
        q.since,
        q.until,
        q.min_sightings.unwrap_or(3),
        q.limit(100),
    )?;
    Ok(Json(serde_json::json!({ "visits": visits })))
}

/// The station's line: waysides in milepost order with their signals' facing (A7).
async fn api_itc_line(State(st): State<St>) -> ApiResult<Json<Value>> {
    let station = st.cfg.lat.zip(st.cfg.lon);
    let mut v = st.read().line_geometry(station)?;
    v["station_label"] = st.cfg.station_label.clone().into();
    // the range of the track diagram, for each line
    let max_mi = st.cfg.approach_max_mi;
    if !v["line"].is_null() {
        v["approach_max_mi"] = max_mi.into();
    }
    for l in v["more"].as_array_mut().into_iter().flatten() {
        l["approach_max_mi"] = max_mi.into();
    }
    Ok(Json(v))
}

/// What the trains show about each line heard (`learn_line`). Worked out again at most every
/// [`LEARN_EVERY_MS`]; a request during that time gets the last answer.
async fn api_itc_lines_learned(State(st): State<St>) -> ApiResult<Json<Value>> {
    let v = tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
        let now = chrono::Utc::now().timestamp_millis();
        let mut last = st.learned.lock().unwrap();
        if let Some(v) = last
            .as_ref()
            .filter(|v| now - v["now_ms"].as_i64().unwrap_or(0) < LEARN_EVERY_MS)
        {
            return Ok(v.clone());
        }
        let v = st.read().learned_lines(now)?;
        *last = Some(v.clone());
        Ok(v)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(v))
}

async fn api_itc_waysides(State(st): State<St>) -> ApiResult<Json<Value>> {
    let w = st.read().itc_waysides()?;
    Ok(Json(serde_json::json!({ "waysides": w })))
}

#[derive(Deserialize)]
struct WaysideHistoryQuery {
    line: Option<String>,
    wiu: Option<String>,
    since: Option<i64>,
    until: Option<i64>,
    /// 0: leave out each wayside's change list (`before`, `history`): the lanes and trains only.
    changes: Option<u8>,
}

/// A11: the changes of every wayside of a line in one call, with the lanes and the trains that
/// passed (`waysides_page`). `since` defaults to 2 h before `until` (now); at most 8 days.
async fn api_itc_wayside_history(
    State(st): State<St>,
    Query(q): Query<WaysideHistoryQuery>,
) -> ApiResult<Response> {
    let until = q
        .until
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let since = q
        .since
        .unwrap_or(until - waysides_page::DEFAULT_RANGE_MS)
        .max(until - waysides_page::MAX_RANGE_MS);
    if since > until {
        return Ok(bad_request("since: before until"));
    }
    let station = st.cfg.lat.zip(st.cfg.lon);
    let h = st.read().wayside_history(
        q.line.as_deref(),
        q.wiu.as_deref(),
        station,
        since,
        until,
        q.changes != Some(0),
    )?;
    Ok(match h {
        Some(h) => Json(h).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    })
}

#[derive(Deserialize)]
struct PlaybackQuery {
    line: Option<String>,
    since: Option<i64>,
    until: Option<i64>,
}

/// The Playback page: trains and signals of one line, at most a day (`playback`). It reads through a
/// read-only connection on a thread of its own, so messages are stored and pages answered meanwhile.
async fn api_playback(State(st): State<St>, Query(q): Query<PlaybackQuery>) -> ApiResult<Response> {
    let until = q
        .until
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let first = until.saturating_sub(playback::MAX_RANGE_MS);
    let since = q.since.unwrap_or(first).max(first);
    if since > until {
        return Ok(bad_request("since: before until"));
    }
    let station = st.cfg.lat.zip(st.cfg.lon);
    let v = tokio::task::spawn_blocking(move || {
        st.read().playback(q.line.as_deref(), station, since, until)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(match v {
        Some(v) => Json(v).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    })
}

async fn api_itc_wayside(
    State(st): State<St>,
    Path(wiu): Path<String>,
    Query(q): Query<ItcQuery>,
) -> ApiResult<Response> {
    Ok(match st.read().itc_wayside(&wiu, q.since, q.limit(200))? {
        Some(v) => Json(v).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    })
}

/// Stored packets, newest first. Next page: `before` = `next_before` of this one.
async fn api_itc_packets(State(st): State<St>, Query(q): Query<ItcQuery>) -> ApiResult<Response> {
    let ty = match q.link_type.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => match raw::parse_link_type(s) {
            Some(t) => Some(t),
            None => return Ok(bad_request("type: a link type number or name")),
        },
        None => None,
    };
    let limit = q.limit(100);
    let id = q.id.as_deref().map(str::to_ascii_lowercase);
    let p = st.read().itc_packets(&itc_store::PacketQuery {
        link_type: ty,
        channel_hz: None,
        since: q.since,
        id: id.as_deref(),
        before: q.before,
        limit,
    })?;
    Ok(
        Json(serde_json::json!({ "packets": p.items, "next_before": p.next_before }))
            .into_response(),
    )
}

/// Raw data page: stored frames, messages or packets of one kind, newest first, paged by id.
async fn api_raw(
    State(st): State<St>,
    Path(kind): Path<String>,
    Query(q): Query<raw::RawQuery>,
) -> ApiResult<Response> {
    let gap = st.cfg.train_gap_ms;
    Ok(match raw::query(&st.read(), &kind, &q, gap)? {
        Ok(v) => Json(v).into_response(),
        Err(e) => bad_request(&e),
    })
}

#[derive(Deserialize)]
struct StatsQuery {
    hours: Option<i64>,
}

/// ITC network stats (A8): packets per link type per 10 min, per channel and per base.
async fn api_itc_stats(
    State(st): State<St>,
    Query(q): Query<StatsQuery>,
) -> ApiResult<Json<Value>> {
    let now = chrono::Utc::now().timestamp_millis();
    let station = st.cfg.lat.zip(st.cfg.lon);
    let v = st
        .read()
        .itc_stats(now, q.hours.unwrap_or(24), station, st.itc_gap_ms)?;
    Ok(Json(v))
}

/// Seed the locomotive table from a TSV (as --import-locos). Needs the ingest token.
/// `None` when the request carries the ingest token; else the answer to send.
fn import_auth(st: &St, headers: &HeaderMap) -> Option<Response> {
    if st.ingest_token.is_empty() {
        return Some(StatusCode::NOT_FOUND.into_response());
    }
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    (!same_secret(given.as_bytes(), st.ingest_token.as_bytes()))
        .then(|| StatusCode::UNAUTHORIZED.into_response())
}

/// Use the main connection in a handler. The wait for it must not hold up one of the few threads
/// that answer the requests.
async fn with_writer<T: Send + 'static>(
    st: &St,
    f: impl FnOnce(&mut Db) -> Result<T> + Send + 'static,
) -> Result<T> {
    let st = st.clone();
    tokio::task::spawn_blocking(move || f(&mut st.db.lock().unwrap())).await?
}

/// Wayside names, positions and layouts from a TSV (as --import-waysides). Needs the ingest token.
async fn api_itc_waysides_import(
    State(st): State<St>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(r) = import_auth(&st, &headers) {
        return r;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let r = with_writer(&st, move |db| {
        let n = db.import_waysides(&body, now)?;
        Ok((n, db.train_model_current()?))
    })
    .await;
    match r {
        Ok(((ok, new, skip), current)) => {
            if !current {
                // other signal directions: the records are built again by the model loop
                st.trains_ready.store(false, Ordering::Release);
            }
            *st.learned.lock().unwrap() = None;
            Json(serde_json::json!({"imported": ok, "new": new, "skipped": skip})).into_response()
        }
        Err(e) => bad_request(&e.to_string()),
    }
}

/// Railroad line data from a TSV (as --import-lines). Needs the ingest token.
async fn api_itc_lines_import(State(st): State<St>, headers: HeaderMap, body: String) -> Response {
    if let Some(r) = import_auth(&st, &headers) {
        return r;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let r = with_writer(&st, move |db| db.import_lines(&body, now)).await;
    match r {
        Ok(n) => {
            // the records are built again by the model loop
            st.trains_ready.store(false, Ordering::Release);
            *st.learned.lock().unwrap() = None;
            Json(serde_json::json!({"imported": n})).into_response()
        }
        Err(e) => bad_request(&e.to_string()),
    }
}

/// The installed data packs. `import`: whether the hub takes one over HTTP (it has a token).
async fn api_itc_packs(State(st): State<St>) -> ApiResult<Json<Value>> {
    let packs = st.read().packs()?;
    Ok(Json(
        serde_json::json!({"import": !st.ingest_token.is_empty(), "packs": packs}),
    ))
}

#[derive(Deserialize)]
struct PackImportQuery {
    /// 1: only tell what an import would change.
    check: Option<u8>,
}

/// The values that the hub uses for a line changed: the records are built again by the model loop.
fn line_values_changed(st: &St) {
    st.trains_ready.store(false, Ordering::Release);
    *st.learned.lock().unwrap() = None;
}

/// Install a data pack (as --import-pack). Needs the ingest token, also for a check.
async fn api_itc_packs_import(
    State(st): State<St>,
    Query(q): Query<PackImportQuery>,
    headers: HeaderMap,
    body: String,
) -> Response {
    if let Some(r) = import_auth(&st, &headers) {
        return r;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let check = q.check == Some(1);
    match with_writer(&st, move |db| db.import_pack(&body, now, check)).await {
        Ok(v) => {
            if !check {
                line_values_changed(&st);
            }
            Json(v).into_response()
        }
        // with the place in the file
        Err(e) => bad_request(&format!("{e:#}")),
    }
}

#[derive(Deserialize)]
struct PackRemoveQuery {
    /// "railroad:line"
    line: String,
}

/// Remove the data pack of a line (as --remove-pack). Needs the ingest token.
async fn api_itc_packs_remove(
    State(st): State<St>,
    Query(q): Query<PackRemoveQuery>,
    headers: HeaderMap,
) -> Response {
    if let Some(r) = import_auth(&st, &headers) {
        return r;
    }
    let Some((Some(rr), l)) = waysides_page::parse_line(&q.line) else {
        return bad_request("line: railroad:line");
    };
    match with_writer(&st, move |db| db.remove_pack(rr, l)).await {
        Ok(Some(v)) => {
            line_values_changed(&st);
            Json(v).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no data pack for this line").into_response(),
        Err(e) => bad_request(&e.to_string()),
    }
}

#[derive(Deserialize)]
struct LineExportQuery {
    /// "railroad:line", as in the wayside history.
    line: String,
    /// 1: with the `evidence` note of the line.
    notes: Option<u8>,
}

impl LineExportQuery {
    fn line(&self) -> Option<(i64, i64)> {
        let (railroad, line) = waysides_page::parse_line(&self.line)?;
        Some((railroad?, line))
    }
}

/// The answer of an export: a file to download, or why there is none.
fn tsv_file(name: String, tsv: Option<String>) -> Response {
    let Some(tsv) = tsv else {
        return (StatusCode::NOT_FOUND, "nothing imported for this line").into_response();
    };
    (
        [
            (
                header::CONTENT_TYPE,
                "text/tab-separated-values; charset=utf-8".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        tsv,
    )
        .into_response()
}

/// The imported signal sites of one line, as the import reads them (`line_export`). Like the
/// other reads it needs no token: `/api/itc/waysides` has the same values.
async fn api_itc_waysides_export(
    State(st): State<St>,
    Query(q): Query<LineExportQuery>,
) -> ApiResult<Response> {
    let Some((rr, l)) = q.line() else {
        return Ok(bad_request("line: railroad:line"));
    };
    let tsv = st.read().export_waysides(rr, l)?;
    Ok(tsv_file(format!("waysides-{rr}-{l}.tsv"), tsv))
}

/// The directions of one line, as the import reads them.
async fn api_itc_lines_export(
    State(st): State<St>,
    Query(q): Query<LineExportQuery>,
) -> ApiResult<Response> {
    let Some((rr, l)) = q.line() else {
        return Ok(bad_request("line: railroad:line"));
    };
    let tsv = st.read().export_line(rr, l, q.notes == Some(1))?;
    Ok(tsv_file(format!("lines-{rr}-{l}.tsv"), tsv))
}

async fn api_itc_import(State(st): State<St>, headers: HeaderMap, body: String) -> Response {
    if let Some(r) = import_auth(&st, &headers) {
        return r;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let r = with_writer(&st, move |db| db.import_locos(&body, now)).await;
    match r {
        Ok((new, ext, skip)) => {
            Json(serde_json::json!({"new": new, "extended": ext, "skipped": skip})).into_response()
        }
        Err(e) => bad_request(&e.to_string()),
    }
}

async fn api_decoders(State(st): State<St>) -> Json<Value> {
    let d = st.decoders.lock().unwrap();
    Json(Value::Array(
        d.iter()
            .map(|(k, (ms, v))| serde_json::json!({"key": k, "received_ms": ms, "stats": v}))
            .collect(),
    ))
}

#[derive(Deserialize)]
struct LiveQuery {
    /// Extra topics, comma-separated: `itc_packet` (every stored ITC packet, ~15 a second).
    topics: Option<String>,
    /// With `itc_packet`: only these link types (numbers or names, comma-separated).
    #[serde(rename = "type")]
    link_type: Option<String>,
    /// With `itc_packet`: only this channel (MHz, Hz or channel number).
    channel: Option<String>,
}

async fn api_live(
    State(st): State<St>,
    Query(q): Query<LiveQuery>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !guard::origin_allowed(&headers, &st.cfg.allowed_hosts) {
        guard::log_refused(|| {
            format!(
                "live socket refused: the page is from {:?}, but the request is for {:?}. Behind a proxy: let it keep the header \
                 Host, or set FREDHUB_ALLOWED_HOSTS",
                guard::shown(headers.get(header::ORIGIN)),
                guard::shown(headers.get(header::HOST)),
            )
        });
        return (
            StatusCode::FORBIDDEN,
            "a page of a different site cannot open the live socket\n",
        )
            .into_response();
    }
    let topics = match raw::Topics::parse(
        q.topics.as_deref(),
        q.link_type.as_deref(),
        q.channel.as_deref(),
    ) {
        Ok(t) => t,
        Err(e) => return bad_request(&e),
    };
    let rx = st.live.subscribe();
    let packets = topics.itc_packet.then(|| st.packets.subscribe());
    ws.on_upgrade(move |socket| live(socket, rx, packets, topics))
}

/// How often the live socket asks its client for a sign of life, and how long it waits for one.
const LIVE_PING: std::time::Duration = std::time::Duration::from_secs(30);
const LIVE_SILENT: std::time::Duration = std::time::Duration::from_secs(100);
/// A browser does not show pings to its page. So the page gets a message too, and can see that the
/// connection is dead (`static/js/api.js` waits 30 s).
const LIVE_ALIVE: std::time::Duration = std::time::Duration::from_secs(10);

async fn live(
    mut socket: WebSocket,
    mut rx: broadcast::Receiver<String>,
    mut packets: Option<broadcast::Receiver<std::sync::Arc<raw::LivePacket>>>,
    topics: raw::Topics,
) {
    let mut ping = tokio::time::interval(LIVE_PING);
    let mut alive = tokio::time::interval(LIVE_ALIVE);
    let mut heard = tokio::time::Instant::now();
    loop {
        let pk = async {
            match packets.as_mut() {
                Some(p) => p.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => if socket.send(WsMessage::Text(text.into())).await.is_err() { break },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            msg = pk => match msg {
                Ok(p) if topics.wants(&p) => {
                    if socket.send(WsMessage::Text(p.text.clone().into())).await.is_err() { break }
                }
                Ok(_) => continue,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(_)) => heard = tokio::time::Instant::now(),
                _ => break,
            },
            _ = alive.tick() => {
                if socket.send(WsMessage::Text(r#"{"kind":"alive"}"#.into())).await.is_err() { break }
            }
            _ = ping.tick() => {
                if heard.elapsed() > LIVE_SILENT
                    || socket.send(WsMessage::Ping(Default::default())).await.is_err()
                {
                    break;
                }
            }
        }
    }
}

async fn metrics(State(st): State<St>) -> ApiResult<Response> {
    let (t, _) = stored(&st).await?;
    let (waiting, lost) = st.inbox.counts();
    let body = format!(
        "# HELP fredhub_messages_received_total Messages accepted since start.\n\
         # TYPE fredhub_messages_received_total counter\n\
         fredhub_messages_received_total {}\n\
         # HELP fredhub_messages_rejected_total Datagrams that were not valid fredd messages.\n\
         # TYPE fredhub_messages_rejected_total counter\n\
         fredhub_messages_rejected_total {}\n\
         # HELP fredhub_messages_dropped_total Messages lost because the queue to the database was full.\n\
         # TYPE fredhub_messages_dropped_total counter\n\
         fredhub_messages_dropped_total {}\n\
         # HELP fredhub_queue_messages Received messages that wait for the database.\n\
         # TYPE fredhub_queue_messages gauge\n\
         fredhub_queue_messages {}\n\
         # HELP fredhub_frames Frames stored in the database, by protocol.\n\
         # TYPE fredhub_frames gauge\n\
         fredhub_frames{{type=\"eot\"}} {}\n\
         fredhub_frames{{type=\"hot\"}} {}\n\
         fredhub_frames{{type=\"probe\"}} {}\n\
         fredhub_frames{{type=\"dpu\"}} {}\n\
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
        lost,
        waiting,
        t.frames,
        t.hot_frames,
        t.probe_frames,
        t.dpu_messages,
        t.passes,
        t.units,
        t.last_frame_ms.map(|m| m as f64 / 1000.0).unwrap_or(0.0),
    );
    let body = body + &decoder_metrics(&st.decoders.lock().unwrap());
    Ok(([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response())
}

/// Per-decoder gauges from the latest stats message of each fredd.
fn decoder_metrics(decoders: &BTreeMap<String, (i64, Value)>) -> String {
    const FIELDS: [(&str, &str, &str); 10] = [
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
            "Frames that failed the BCH or checksum check since the decoder started.",
        ),
        (
            "overflows",
            "fredhub_decoder_overflows",
            "SDR overflows (lost samples) since the decoder started.",
        ),
        (
            "lost_s",
            "fredhub_decoder_lost_seconds",
            "Seconds of samples lost since the decoder started, also in losses too short to count as an overflow.",
        ),
        (
            "reconnects",
            "fredhub_decoder_reconnects",
            "SDR reconnects (device closed and reopened) since the decoder started.",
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
    out += "# HELP fredhub_decoder_enabled 1 = decoding, 0 = switched off (FREDD_ENABLED=false).\n";
    out += "# TYPE fredhub_decoder_enabled gauge\n";
    for (k, (_, v)) in decoders {
        let on = v["enabled"].as_bool().unwrap_or(true);
        out += &format!(
            "fredhub_decoder_enabled{{decoder=\"{}\"}} {}\n",
            label(k),
            on as u8
        );
    }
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
pub(crate) mod tests {
    use super::{parse, Ordering};
    use crate::{Args, Config};
    use clap::Parser;

    #[test]
    fn config_from_env_style_args() {
        let a = Args::parse_from([
            "fredhub",
            "--track-distance-m",
            "",
            "--speed-units",
            "mph, km/h",
        ]);
        let c = Config::from_args(&a).unwrap();
        assert_eq!((c.lat, c.track_distance_m, c.map), (None, None, false));
        assert!(!c.map_off); // no position, but the map is not turned off
        let off = Config::from_args(&Args::parse_from(["fredhub", "--map", "off"])).unwrap();
        assert!(off.map_off && !off.map);
        assert_eq!(c.speed_units, ["mph", "kmh"]);
        let a = Args::parse_from([
            "fredhub",
            "--lat",
            "45.5",
            "--lon=-100.25",
            "--track-distance-m",
            "600",
        ]);
        let c = Config::from_args(&a).unwrap();
        assert_eq!(
            (c.lat, c.lon, c.map, c.track_distance_m),
            (Some(45.5), Some(-100.25), true, Some(600.0))
        );
        assert!(Config::from_args(&Args::parse_from(["fredhub", "--lat", "45"])).is_err());
        assert!(
            Config::from_args(&Args::parse_from(["fredhub", "--speed-units", "knots"])).is_err()
        );
        assert_eq!(
            Config::from_args(&Args::parse_from(["fredhub"]))
                .unwrap()
                .map_tiles,
            "osm"
        );
        let c = Config::from_args(&Args::parse_from(["fredhub", "--carto-key", " k1 "])).unwrap();
        assert_eq!(
            (c.map_tiles.as_str(), c.carto_key.as_deref()),
            ("carto", Some("k1"))
        );
        assert!(Config::from_args(&Args::parse_from(["fredhub", "--map-tiles", "carto"])).is_err());
        assert!(
            Config::from_args(&Args::parse_from(["fredhub", "--map-tiles", "google"])).is_err()
        );
    }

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
        assert!(matches!(
            parse(
                r#"{"schema":1,"type":"dpu","freq_hz":457925000,"dpu":{"role":"lead","kind":"poll","addr":"0102","train_key":"55","seq":3}}"#
            ),
            Some(super::Incoming::Dpu(_))
        ));
        assert!(
            parse(r#"{"schema":1,"type":"dpu","freq_hz":457925000,"dpu":{"role":"lead"}}"#)
                .is_none()
        );
        let itc = |b: &str| {
            parse(&format!(
                r#"{{"schema":1,"type":"itc","time":"2026-12-10T18:00:00Z","itc":{b}}}"#
            ))
        };
        assert!(matches!(
            itc(r#"{"kind":"beacon","base_id":"aa0001","lat":45.5,"lon":-100.25}"#),
            Some(super::Incoming::ItcBeacon(_))
        ));
        for bad in [
            r#"{"kind":"ack","base_id":"aa0001","lat":45.5,"lon":-100.25}"#,
            r#"{"kind":"beacon","base_id":"aa0001"}"#,
            r#"{"kind":"beacon","base_id":"aa0001","lat":95.0,"lon":-100.25}"#,
            r#"{"kind":"beacon","base_id":"aa0001","lat":0.0,"lon":0.0}"#,
            r#"{"kind":"beacon","base_id":"<b>","lat":45.5,"lon":-100.25}"#,
        ] {
            assert!(itc(bad).is_none(), "{bad}");
        }
        for time in ["", r#""time":"18:00","#] {
            let line = format!(
                r#"{{"schema":1,"type":"itc",{time}"itc":{{"kind":"beacon","base_id":"aa0001","lat":45.5,"lon":-100.25}}}}"#
            );
            assert!(parse(&line).is_none(), "{line}");
        }
        assert!(parse("garbage").is_none());
        for (kind, raw, ok) in [
            ("eot", r#""01ab""#, true),
            ("hot", "null", true),
            ("eot", "12", false),
            ("hot", "1.5", false),
            ("eot", "true", false),
            ("eot", "{}", false),
        ] {
            let line =
                format!(r#"{{"schema":1,"type":"{kind}","raw":{raw},"{kind}":{{"unit_addr":7}}}}"#);
            assert_eq!(parse(&line).is_some(), ok, "{line}");
        }
    }

    #[test]
    fn stats_with_a_wrong_type_are_kept_without_that_field() {
        let line = r#"{"schema":1,"type":"stats","uptime_s":5,"station":"my-station","channel":"eot","realtime":"oops","frames":3}"#;
        let Some(super::Incoming::Stats(v)) = parse(line) else {
            panic!("not taken as stats");
        };
        assert!(v.get("realtime").is_none());
        assert_eq!(v["frames"], 3);
        assert_eq!(super::decoder_key(&v), "my-station eot");
        let long = line.replace("oops", &"x".repeat(super::receivers::MAX_BYTES));
        assert!(parse(&long).is_none());
    }

    /// serde_json before 1.0.157 lost its depth limit at each `RawValue` key inside another one
    /// (RUSTSEC-2026-0650): one datagram overflowed the stack and ended the hub.
    #[test]
    fn deeply_nested_datagram_is_refused() {
        let mut json = String::from("1");
        for _ in 0..66 {
            let inner = json.replace('\\', "\\u005c").replace('"', "\\u0022");
            json = format!(
                "{}{{\"$serde_json::private::RawValue\":\"{inner}\"}}{}",
                "[".repeat(124),
                "]".repeat(124)
            );
        }
        assert!(json.len() < 65_000, "fits in one datagram");
        assert!(parse(&json).is_none());
    }

    pub(crate) fn state(token: &str) -> super::St {
        let args = Args::parse_from(["fredhub"]);
        std::sync::Arc::new(super::AppState {
            inbox: Default::default(),
            db: super::FairMutex::new({
                let mut db = super::Db::open(":memory:", 120_000).unwrap();
                db.itc_model_prepare().unwrap();
                db
            }),
            readers: Vec::new(),
            next_reader: Default::default(),
            model_reader: None,
            live: super::broadcast::channel(16).0,
            received: Default::default(),
            rejected: Default::default(),
            counts: super::FairMutex::new(Default::default()),
            decoders: Default::default(),
            cfg: Config::from_args(&args).unwrap(),
            setup: super::setup::tests::setup(&args),
            restart: Default::default(),
            ingest_token: token.into(),
            itc_last: Default::default(),
            tracks: Default::default(),
            crossings: Default::default(),
            mileposts: Default::default(),
            itc_ready: std::sync::atomic::AtomicBool::new(true),
            itc_gap_ms: 600_000,
            trains_ready: std::sync::atomic::AtomicBool::new(false),
            source_since: Default::default(),
            started_ms: 1_000,
            train_dirty: Default::default(),
            active: Default::default(),
            packets: super::broadcast::channel(16).0,
            live_counts: Default::default(),
            model_stats: Default::default(),
            mqtt: None,
            learned: Default::default(),
            routes: Default::default(),
        })
    }

    /// A hub with its database in a file, in a folder of its own.
    pub(crate) fn file_state(name: &str) -> (std::path::PathBuf, super::St) {
        let dir = std::env::temp_dir().join(format!("fredhub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.sqlite").to_string_lossy().into_owned();
        let mut st = std::sync::Arc::into_inner(state("")).unwrap();
        st.db = super::FairMutex::new({
            let mut db = super::Db::open(&path, 120_000).unwrap();
            db.itc_model_prepare().unwrap();
            db
        });
        st.readers = super::open_readers(&path, 120_000).unwrap();
        let reader = super::Db::open_reader(&path, 120_000).unwrap();
        st.model_reader = reader.map(super::Mutex::new);
        (dir, std::sync::Arc::new(st))
    }

    /// What a page reads is of one state of the database: a commit in between does not show.
    #[test]
    fn a_page_reads_one_state() {
        let (dir, st) = file_state("snapshot");
        let eot = |u: i64| serde_json::json!({"type": "eot", "eot": {"unit_addr": u}});
        st.db.lock().unwrap().insert(1_000, eot(1)).unwrap();
        let page = st.read();
        assert_eq!(page.totals().unwrap().frames, 1);
        st.db.lock().unwrap().insert(2_000, eot(2)).unwrap();
        assert_eq!(page.totals().unwrap().frames, 1);
        assert_eq!(page.recent_passes(10).unwrap().len(), 1);
        drop(page);
        for _ in 0..=super::db::READERS {
            assert_eq!(st.read().totals().unwrap().frames, 2);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The train model loop reads its data while another thread has the main connection.
    #[test]
    fn a_train_update_reads_without_the_writer() {
        use super::train_model::Store;
        let (dir, st) = file_state("model-reader");
        let held = st.db.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let s = st.clone();
        std::thread::spawn(move || {
            let r = Store::read(&*s, |db| db.train_inputs(0, 1_000, 0, 900_000, &[], None));
            tx.send(r.is_ok()).unwrap();
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(true));
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// GET handlers read through the read-only pool: one answers while another thread holds
    /// the main connection's lock inside a write transaction (a train model update).
    #[test]
    fn reads_do_not_wait_for_the_writer() {
        let (dir, st) = file_state("readers");
        assert_eq!(st.readers.len(), super::db::READERS);
        let (tx, rx) = std::sync::mpsc::channel();
        let w = {
            let st = st.clone();
            std::thread::spawn(move || {
                let mut db = st.db.lock().unwrap();
                let t = db.conn.transaction().unwrap();
                t.execute("DELETE FROM itc_stat_buckets", []).unwrap();
                tx.send(()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(1500));
                t.commit().unwrap();
            })
        };
        rx.recv().unwrap();
        let t0 = std::time::Instant::now();
        for _ in 0..5 {
            st.read().itc_stats(1_000_000, 24, None, 600_000).unwrap();
            st.read().equipment_units(10).unwrap();
        }
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(500),
            "{:?}",
            t0.elapsed()
        );
        w.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Read times on a copy of a live hub's database (private) while full train model updates
    /// run back to back: through the main connection's lock (as before 0.19.0) and through the
    /// read-only pool. FREDHUB_BENCH_DB (a copy: the model writes to it), FREDHUB_STATION
    /// ("lat,lon"), optional FREDHUB_BENCH_CALLS (50).
    #[test]
    #[ignore]
    fn bench_reads_during_rebuild() {
        let Ok(path) = std::env::var("FREDHUB_BENCH_DB") else {
            return;
        };
        let station: Vec<f64> = std::env::var("FREDHUB_STATION")
            .unwrap()
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect();
        let station = Some((station[0], station[1]));
        let calls: usize = std::env::var("FREDHUB_BENCH_CALLS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(50);
        let mut st = std::sync::Arc::into_inner(state("")).unwrap();
        st.db = super::FairMutex::new(super::Db::open(&path, 120_000).unwrap());
        st.readers = super::open_readers(&path, 120_000).unwrap();
        let st = std::sync::Arc::new(st);
        let now: i64 = st
            .db
            .lock()
            .unwrap()
            .conn
            .query_row("SELECT MAX(ts_ms) FROM itc_packets", [], |r| r.get(0))
            .unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let builder = {
            let (st, stop) = (st.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut ms = Vec::new();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let t = std::time::Instant::now();
                    super::train_model::update(
                        &*st,
                        super::train_model::Update::Full,
                        now,
                        900_000,
                        &[720.0],
                        station,
                    )
                    .unwrap();
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                ms
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let stats = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            format!(
                "median {:.1} ms, max {:.1} ms",
                v[v.len() / 2],
                v[v.len() - 1]
            )
        };
        for (label, pool) in [
            ("main connection (0.18.0)", false),
            ("read pool (0.19.0)", true),
        ] {
            let (mut units, mut itc) = (Vec::new(), Vec::new());
            for k in 0..calls {
                let t = std::time::Instant::now();
                let u = if pool {
                    st.read()
                } else {
                    super::Reading::Main(st.db.lock().unwrap())
                }
                .equipment_units(200)
                .unwrap();
                std::hint::black_box(serde_json::to_string(&u).unwrap());
                units.push(t.elapsed().as_secs_f64() * 1000.0);
                let t = std::time::Instant::now();
                let v = if pool {
                    st.read()
                } else {
                    super::Reading::Main(st.db.lock().unwrap())
                }
                .itc_stats(now, 24, station, 600_000)
                .unwrap();
                std::hint::black_box(v.to_string());
                itc.push(t.elapsed().as_secs_f64() * 1000.0);
                std::thread::sleep(std::time::Duration::from_millis(20 + (k as u64 * 37) % 60));
            }
            eprintln!(
                "bench {label}: units {}; itc/stats 24 h {}",
                stats(&mut units),
                stats(&mut itc)
            );
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut b = builder.join().unwrap();
        eprintln!(
            "bench: {} full updates meanwhile, {}",
            b.len(),
            stats(&mut b)
        );
        for h in [1, 24, 168] {
            let t = std::time::Instant::now();
            let v = st.read().itc_stats(now, h, station, 600_000).unwrap();
            let n = v.to_string().len();
            eprintln!(
                "bench itc/stats {h} h: {:.1} ms, {n} bytes",
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    fn store_one(st: &super::St, rx_ms: i64, msg: super::ItcMessage) {
        let (stored, mut done) = super::oneshot::channel();
        let stored = Some(stored);
        super::store_itc(st, &mut vec![super::ItcItem { rx_ms, msg, stored }]);
        assert!(done.try_recv().unwrap());
    }

    fn beacon(ms: i64, channel: i64) -> serde_json::Value {
        let t = chrono::DateTime::from_timestamp_millis(ms).unwrap();
        serde_json::json!({"schema":1,"type":"itc","time":t.to_rfc3339(),
            "itc":{"kind":"beacon","base_id":"aa0001","lat":45.5,"lon":-100.25,"channel":channel}})
    }

    #[test]
    fn itc_pings_once_and_only_when_recent() {
        let st = state("");
        let mut rx = st.live.subscribe();
        let now = 1_800_000_000_000;
        let mut send = |sent: i64, ch: i64| {
            store_one(&st, now, super::ItcMessage::Beacon(beacon(sent, ch)));
            rx.try_recv()
                .ok()
                .map(|s| serde_json::from_str::<serde_json::Value>(&s).unwrap()["ping"] == true)
        };
        assert_eq!(send(now - 3_600_000, 102), Some(false)); // backlog
        assert_eq!(send(now - 2_000, 102), Some(true));
        assert_eq!(send(now - 2_000, 102), None); // sent twice
        assert_eq!(send(now - 2_000, 113), Some(true)); // the base's own channel
        assert_eq!(send(now + 9_000, 102), Some(true)); // clock ahead: counts as now
        let b = st.db.lock().unwrap().itc_bases().unwrap().remove(0);
        assert_eq!((b.beacons, b.last_ms), (4, now));
    }

    #[tokio::test]
    async fn ingest_needs_token_and_takes_itc_only() {
        use super::{api_config, api_ingest, HeaderMap, State, StatusCode};
        let post = |st: &super::St, auth: Option<&str>, body: String| {
            let mut h = HeaderMap::new();
            if let Some(a) = auth {
                h.insert("authorization", a.parse().unwrap());
            }
            api_ingest(State(st.clone()), h, body)
        };
        let ok = || beacon(1_800_000_000_000, 102).to_string();
        let off = state("");
        assert_eq!(
            post(&off, Some("Bearer "), ok()).await,
            StatusCode::NOT_FOUND
        );
        let st = state("s3cret");
        for auth in [None, Some("s3cret"), Some("Bearer "), Some("Bearer s3creT")] {
            assert_eq!(post(&st, auth, ok()).await, StatusCode::UNAUTHORIZED);
        }
        let auth = Some("Bearer s3cret");
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let _threads = super::ingest::start(sock, &st).unwrap();
        let eot = r#"{"schema":1,"type":"eot","eot":{"unit_addr":5}}"#;
        assert_eq!(post(&st, auth, eot.into()).await, StatusCode::BAD_REQUEST);
        assert!(st.db.lock().unwrap().itc_bases().unwrap().is_empty());
        assert_eq!(post(&st, auth, ok()).await, StatusCode::NO_CONTENT);
        assert_eq!(st.db.lock().unwrap().itc_bases().unwrap().len(), 1);
        assert!(!api_config(State(st)).await.0.to_string().contains("s3cret"));
    }

    #[test]
    fn itc_packet_ingest_stores_and_updates_bases() {
        let st = state("");
        let line = |base: &str, t: &str| {
            format!(
                r#"{{"schema":1,"type":"itc_packet","time":"{t}","channel_hz":220137500,"mode":"HR","link_type":2,"len":27,
                "payload":"88{base}00","tail":"","rs":[0,0,0],"level_dbfs":-40.1,"freq_offset_hz":12.5,
                "fields":{{"kind":"beacon","base_id":{{"v":"{base}","c":"confirmed"}},"lat":{{"v":45.5,"c":"confirmed"}},
                "lon":{{"v":-100.25,"c":"confirmed"}},"local_channel":{{"v":113,"c":"confirmed"}},"rate":{{"v":1,"c":"confirmed"}},
                "util":{{"v":5,"c":"probable"}},"channels":{{"v":[101,102],"c":"confirmed"}}}}}}"#
            )
            .replace('\n', "")
        };
        let now = chrono::Utc::now();
        let t1 = (now - chrono::Duration::seconds(5)).to_rfc3339();
        let t2 = now.to_rfc3339();
        // a base never seen before appears
        for l in [line("48a0b1", &t1), line("48a0b1", &t2)] {
            let Some(super::Incoming::ItcPacket(m)) = super::parse(&l) else {
                panic!("rejected: {l}")
            };
            let now = now.timestamp_millis();
            store_one(&st, now, super::ItcMessage::Packet(m));
        }
        // fredd also sends the old-style beacon for 0.9.x hubs: a repeat, ignored
        let old =
            super::itc_packet_beacon(&serde_json::from_str(&line("48a0b1", &t2)).unwrap()).unwrap();
        store_one(&st, now.timestamp_millis(), super::ItcMessage::Beacon(old));
        // two messages, each counted once
        assert_eq!(st.received.load(super::Ordering::Relaxed), 2);
        let bases = st.db.lock().unwrap().itc_bases().unwrap();
        assert_eq!(bases.len(), 1);
        assert_eq!(bases[0].base_id, "48a0b1");
        assert_eq!(bases[0].beacons, 2);
        assert_eq!(bases[0].channel, Some(102));
        assert_eq!(bases[0].local_channel, Some(113));
        assert_eq!(st.db.lock().unwrap().itc_type_counts().unwrap(), [(2, 2)]);
        // a non-beacon packet is stored; malformed ones are rejected
        let q = format!(
            r#"{{"schema":1,"type":"itc_packet","time":"{t2}","channel_hz":220137500,"mode":"FR","link_type":52,"len":20,"payload":"abcd"}}"#
        );
        assert!(super::parse(&q).is_some());
        for bad in [
            q.replace(r#""FR""#, r#""XX""#),
            q.replace("abcd", "abc"),
            q.replace(r#""link_type":52"#, r#""link_type":300"#),
            q.replace(&format!(r#""time":"{t2}","#), ""),
        ] {
            assert!(super::parse(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn sources_say_which_decoders_are_live() {
        let mut d = super::BTreeMap::new();
        let st =
            |ch: &str, en: bool| serde_json::json!({"channel": ch, "enabled": en, "uptime_s": 1});
        d.insert("a".into(), (1_000_000, st("eot", true)));
        d.insert("b".into(), (1_000_000, st("dpu-457925000", true)));
        d.insert("c".into(), (1_000_000, st("itc", false)));
        d.insert("d".into(), (100_000, st("hot", true)));
        let all = super::sources(&d, 1_000_000 + 60_000);
        assert_eq!(all["dpu_bands"]["457"]["live"], true);
        assert!(all["dpu_bands"].get("452").is_none());
        assert_eq!(super::view_mode(&all["sources"]), "table");
        let s = &all["sources"];
        assert_eq!(s["eot"]["live"], true);
        assert_eq!(s["dpu"]["live"], true);
        assert_eq!(s["itc"]["live"], false); // FREDD_ENABLED=false
        assert_eq!(
            (s["hot"]["live"].as_bool(), s["hot"]["last_ms"].as_i64()),
            (Some(false), Some(100_000))
        );
    }

    #[test]
    fn since_ms_marks_each_change_of_a_source() {
        let mut since = super::BTreeMap::new();
        let src =
            |live: bool, last: i64| serde_json::json!({"hot": {"live": live, "last_ms": last}});
        let mut v = src(true, 50_000);
        super::stamp_since(&mut v, &mut since, 10_000);
        assert_eq!(v["hot"]["since_ms"], 10_000); // live since the hub started
        let mut v = src(false, 60_000);
        super::stamp_since(&mut v, &mut since, 10_000);
        assert_eq!(v["hot"]["since_ms"], 60_000 + super::SOURCE_LIVE_MS); // went silent
        let mut v = src(false, 60_000);
        super::stamp_since(&mut v, &mut since, 10_000);
        assert_eq!(v["hot"]["since_ms"], 60_000 + super::SOURCE_LIVE_MS); // unchanged
        let mut v = src(true, 900_000);
        super::stamp_since(&mut v, &mut since, 10_000);
        assert_eq!(v["hot"]["since_ms"], 900_000); // back with these stats
        let full = serde_json::json!({"eot": {"live": true}, "hot": {"live": true}, "itc": {"live": true}, "dpu": {"live": false}});
        assert_eq!(super::view_mode(&full), "full");
    }

    #[tokio::test]
    async fn trains_list_parameters_and_csv() {
        use axum::body::to_bytes;
        use axum::http::header;
        use axum::response::{IntoResponse, Response};
        use serde_json::Value;
        use std::sync::atomic::Ordering;
        let st = state("");
        let (_, recs) = crate::train_list::tests::fixture();
        let t0 = crate::train_model::tests::T0;
        st.db
            .lock()
            .unwrap()
            .store_train_records(t0 - 86_400_000, t0 + 86_400_000, &recs)
            .unwrap();
        st.trains_ready.store(true, Ordering::Release);
        let q = |s: &str| -> super::TrainsQuery {
            serde_json::from_value(serde_json::from_str::<Value>(s).unwrap()).unwrap()
        };
        let body = |r: Response| async move {
            let ct = r.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .to_owned();
            (ct, to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec())
        };
        // the 0.15.0 list: classes, counts, paging
        let r = super::api_trains(
            super::State(st.clone()),
            super::Query(q(&format!(
                r#"{{"since": {}, "until": {}, "class": "train,idle", "limit": 2}}"#,
                t0 - 3_600_000,
                t0 + 86_400_000
            ))),
        )
        .await
        .ok()
        .unwrap()
        .into_response();
        let (ct, b) = body(r).await;
        assert!(ct.starts_with("application/json"));
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["total"], 3);
        assert_eq!(v["trains"].as_array().unwrap().len(), 2);
        assert_eq!(v["counts"]["dpu_only"], 1);
        assert_eq!(v["sort"], "anchor");
        assert_eq!(v["trains"][0]["class"], "idle");
        // CSV of every record that passes the filters (no paging)
        let r = super::api_trains(
            super::State(st.clone()),
            super::Query(q(&format!(
                r#"{{"since": {}, "format": "csv", "limit": 1}}"#,
                t0 - 3_600_000
            ))),
        )
        .await
        .ok()
        .unwrap()
        .into_response();
        let (ct, b) = body(r).await;
        assert!(ct.starts_with("text/csv"));
        let text = String::from_utf8(b.to_vec()).unwrap();
        assert_eq!(text.lines().count(), 7);
        // a file of more than one step is the same as the whole list at once
        let many: Vec<_> = (0..450)
            .map(|i| {
                let mut r = recs[i % recs.len()].clone();
                let at = t0 + 200_000_000 + (i as i64 * 7_919) % 450 * 1_000;
                r["anchor_ms"] = at.into();
                r["span"] = serde_json::json!({"start_ms": at, "end_ms": at + 500});
                r["parts"] = serde_json::json!([format!("pass:{i}")]);
                r
            })
            .collect();
        let mut db = st.db.lock().unwrap();
        let (lo, hi) = (t0 + 190_000_000, t0 + 300_000_000);
        db.store_train_records(lo, hi, &many).unwrap();
        let lq = crate::train_list::Query {
            since: lo,
            until: hi,
            classes: vec!["idle".into(), "locos_only".into()],
            limit: 100_000,
            ..Default::default()
        };
        let whole = crate::train_list::csv(&db.train_list(&lq).unwrap().trains);
        let ids = db.train_ids(&lq).unwrap();
        drop(db);
        assert!(ids.len() == 450 && whole.lines().count() > 200);
        let file = super::csv_body(st.clone(), lq, ids);
        let file = to_bytes(file, 1 << 24).await.unwrap().to_vec();
        assert_eq!(String::from_utf8(file).unwrap(), whole);
        // without the new parameters: as before (no class, all records since `hours`)
        let r = super::api_trains(super::State(st.clone()), super::Query(q("{}")))
            .await
            .ok()
            .unwrap()
            .into_response();
        let v: Value = serde_json::from_slice(&body(r).await.1).unwrap();
        assert!(v.get("counts").is_none());
        assert!(v["trains"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("class").is_none()));
    }

    /// The other half of the next test, in a process of its own.
    #[test]
    #[ignore]
    fn panic_child() {
        super::exit_on_panic();
        let st = state("");
        let _ = std::thread::spawn(move || {
            let _db = st.db.lock().unwrap();
            panic!("made-up error");
        })
        .join();
        std::process::exit(0); // the hub goes on without its database
    }

    #[test]
    fn a_panic_ends_the_hub_with_an_error_code() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::panic_child", "--ignored", "--nocapture"])
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(super::PANIC_EXIT), "{log}");
        assert!(log.contains("made-up error"), "{log}");
    }

    /// Two receivers hear one locomotive, and the clock of one runs 30 min ahead: still one visit.
    #[test]
    fn a_packet_time_in_the_future_does_not_split_a_visit() {
        let st = state("");
        let t0 = 1_800_000_000_000i64;
        for i in 0..8 {
            let now = t0 + i * 60_000;
            let sent = now + (i % 2) * 1_800_000;
            let time = chrono::DateTime::from_timestamp_millis(sent)
                .unwrap()
                .to_rfc3339();
            let line = serde_json::json!({
                "schema": 1, "type": "itc_packet", "time": time, "channel_hz": 220_712_500, "mode": "FR",
                "link_type": 112, "len": 20, "payload": "00",
                "fields": {"kind": "unicast", "src": {"v": "48aa01"}, "dst": {"v": "49aaaa"},
                    "loco": {"v": {"radio": "49aaaa", "railroad": "xx", "number": "100",
                        "address": "l.xx.xx+100"}}}
            });
            let Some(super::Incoming::ItcPacket(msg)) = parse(&line.to_string()) else {
                panic!("not taken as a packet");
            };
            store_one(&st, now, super::ItcMessage::Packet(msg));
        }
        let v = st
            .db
            .lock()
            .unwrap()
            .itc_visits(Some("49aaaa"), None, None, 1, 100)
            .unwrap();
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0]["start_ms"], t0);
        assert_eq!(v[0]["end_ms"], t0 + 7 * 60_000);
    }

    #[test]
    fn model_stats_have_per_run_times() {
        let mut m = super::ModelStats::default();
        let v = m.json();
        assert!(v["fast_avg_ms"].is_null() && v["full_last_ms"].is_null());
        m.add(crate::train_model::Update::Full, 3200.0);
        m.add(crate::train_model::Update::Full, 200.0);
        for ms in [70.0, 76.0] {
            m.add(crate::train_model::Update::Fast, ms);
        }
        let v = m.json();
        assert_eq!(v["full_runs"], 2);
        assert_eq!(v["full_ms"], 3400.0);
        assert_eq!(v["full_avg_ms"], 1700.0);
        assert_eq!(v["full_first_ms"], 3200.0);
        assert_eq!(v["full_last_ms"], 200.0);
        assert_eq!(v["fast_avg_ms"], 73.0);
        assert_eq!(v["fast_last_ms"], 76.0);
    }

    /// `/api/trains/{id}`: the list's class and reasons and the page's (A5) on the fixture day,
    /// 404 for an unknown id, and `/api/trains/lookup?id=` for an id that went away.
    #[tokio::test]
    async fn line_export_routes() {
        use super::{Query, State, StatusCode};
        let st = state("");
        {
            let mut db = st.db.lock().unwrap();
            db.import_waysides("wiu\tname\n780299901203\tCP Test\n", 1)
                .unwrap();
            db.import_lines(
                "railroad\tline\trising\tfalling\tfirst_signal\tevidence\n802\t999\tnorth\tsouth\trising\tmy note\n",
                1,
            )
            .unwrap();
        }
        let get = |sites: bool, line: &str, notes: Option<u8>| {
            let q = Query(super::LineExportQuery {
                line: line.into(),
                notes,
            });
            let st = State(st.clone());
            async move {
                let r = if sites {
                    super::api_itc_waysides_export(st, q).await
                } else {
                    super::api_itc_lines_export(st, q).await
                };
                let r = r.ok().unwrap();
                let name = r.headers().get("content-disposition");
                let name = name.map(|v| v.to_str().unwrap().to_owned());
                let s = r.status();
                let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
                (s, name, String::from_utf8(b.to_vec()).unwrap())
            }
        };
        let (s, name, text) = get(true, "802:999", None).await;
        assert_eq!(s, StatusCode::OK);
        let file = |n: &str| Some(format!("attachment; filename=\"{n}\""));
        assert_eq!(name, file("waysides-802-999.tsv"));
        assert!(text.contains("780299901203\tCP Test\n"));
        let (_, name, text) = get(false, "802:999", None).await;
        assert_eq!(name, file("lines-802-999.tsv"));
        assert!(!text.contains("my note"));
        assert!(get(false, "802:999", Some(1)).await.2.contains("my note"));
        for (line, want) in [
            ("802:998", StatusCode::NOT_FOUND),
            ("999", StatusCode::BAD_REQUEST),
            ("x", StatusCode::BAD_REQUEST),
        ] {
            assert_eq!(get(true, line, None).await.0, want, "{line}");
            assert_eq!(get(false, line, None).await.0, want, "{line}");
        }
    }

    #[tokio::test]
    async fn pack_routes_need_the_token() {
        use super::{Query, State, StatusCode};
        use std::sync::atomic::Ordering;
        let pack = serde_json::json!({
            "format": 1, "kind": "line", "revision": 1, "license": "ODbL-1.0", "railroad": 999, "line": 1,
            "name": "Example", "area": [40, -101, 41, -100], "sources": {"s": "made up"},
            "sites": [{"wiu": "799900101003", "milepost": {"value": 1, "confidence": "inferred", "source": "s"}}],
        })
        .to_string();
        let auth = |t: &str| {
            let mut h = super::HeaderMap::new();
            h.insert("authorization", format!("Bearer {t}").parse().unwrap());
            h
        };
        let import = |st: &super::St, h, check, body: &str| {
            let q = Query(super::PackImportQuery { check });
            super::api_itc_packs_import(State(st.clone()), q, h, body.to_owned())
        };
        let remove = |st: &super::St, h, line: &str| {
            let q = Query(super::PackRemoveQuery { line: line.into() });
            super::api_itc_packs_remove(State(st.clone()), q, h)
        };
        // no token on the hub: the import is off
        let off = state("");
        assert_eq!(
            import(&off, auth(""), None, &pack).await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            remove(&off, auth(""), "999:1").await.status(),
            StatusCode::NOT_FOUND
        );
        let st = state("secret");
        for h in [super::HeaderMap::new(), auth("wrong")] {
            for check in [None, Some(1)] {
                let r = import(&st, h.clone(), check, &pack).await;
                assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
            }
            let r = remove(&st, h, "999:1").await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        }
        let list = |st: &super::St| {
            let st = State(st.clone());
            async move { super::api_itc_packs(st).await.ok().unwrap().0 }
        };
        assert_eq!(list(&off).await["import"], false);
        st.trains_ready.store(true, Ordering::Release);
        let r = import(&st, auth("secret"), Some(1), &pack).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(st.trains_ready.load(Ordering::Acquire));
        assert_eq!(
            list(&st).await,
            serde_json::json!({"import": true, "packs": []})
        );
        let r = import(&st, auth("secret"), None, &pack).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(!st.trains_ready.load(Ordering::Acquire));
        assert_eq!(list(&st).await["packs"][0]["name"], "Example");
        let r = import(&st, auth("secret"), None, "{}").await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        for (line, want) in [
            ("1", StatusCode::BAD_REQUEST),
            ("999:2", StatusCode::NOT_FOUND),
            ("999:1", StatusCode::OK),
            ("999:1", StatusCode::NOT_FOUND),
        ] {
            assert_eq!(remove(&st, auth("secret"), line).await.status(), want);
        }
    }

    #[tokio::test]
    async fn wayside_history_route() {
        use super::{api_itc_wayside_history, Query, State, StatusCode, WaysideHistoryQuery};
        use axum::body::to_bytes;
        use axum::response::IntoResponse;
        let st = state("");
        let t0 = 1_700_000_000_000;
        {
            let mut db = st.db.lock().unwrap();
            db.import_waysides(
                "wiu\tname\tmilepost\n780299901203\tCP Test\t101.0\n780299901403\t\t102.0\n",
                1,
            )
            .unwrap();
            db.conn
                .execute(
                    "INSERT INTO itc_wayside_changes (wiu, ts_ms, link_type, status, devices, changed)
                     VALUES ('780299901203', ?1, 52, '7380', '[{\"device\":\"signal\",\"code\":14}]', '[]')",
                    [t0],
                )
                .unwrap();
        }
        let get =
            |line: Option<&str>, wiu: Option<&str>, since: i64, until: i64, changes: Option<u8>| {
                let q = WaysideHistoryQuery {
                    line: line.map(Into::into),
                    wiu: wiu.map(Into::into),
                    since: Some(since),
                    until: Some(until),
                    changes,
                };
                let st = st.clone();
                async move {
                    let r = api_itc_wayside_history(State(st), Query(q))
                        .await
                        .into_response();
                    let s = r.status();
                    let body = to_bytes(r.into_body(), 1 << 24).await.unwrap();
                    (s, serde_json::from_slice::<serde_json::Value>(&body).ok())
                }
            };
        let (s, v) = get(None, None, t0 - 1000, t0 + 1000, None).await;
        assert_eq!(s, StatusCode::OK);
        let v = v.unwrap();
        assert_eq!(v["line"]["key"], "802:999");
        assert_eq!(v["waysides"].as_array().unwrap().len(), 2);
        assert_eq!(v["waysides"][0]["history"][0]["devices"][0]["code"], 14);
        let (_, v) = get(None, Some("780299901203"), t0 - 1000, t0 + 1000, Some(0)).await;
        let v = v.unwrap();
        assert_eq!(v["waysides"].as_array().unwrap().len(), 1);
        assert!(v["waysides"][0].get("history").is_none());
        assert_eq!(
            v["waysides"][0]["segments"][1]["codes"],
            serde_json::json!([14])
        );
        assert_eq!(
            get(Some("802:1"), None, t0, t0 + 1, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(None, Some("x"), t0, t0 + 1, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(None, None, t0 + 1, t0, None).await.0,
            StatusCode::BAD_REQUEST
        );
        // at most 8 days
        let (_, v) = get(None, None, 0, t0, Some(0)).await;
        assert_eq!(
            v.unwrap()["since_ms"],
            t0 - crate::waysides_page::MAX_RANGE_MS
        );
    }

    #[tokio::test]
    async fn train_record_has_class_and_reasons() {
        use super::{api_train_lookup, api_train_record, Path, Query, State, StatusCode};
        use axum::body::to_bytes;
        let st = state("");
        let (inp, recs) = crate::train_list::tests::fixture();
        {
            let mut db = st.db.lock().unwrap();
            for l in &inp.lines {
                db.import_lines(
                    &format!(
                        "railroad\tline\trising\tfalling\tfirst_signal\n{}\t{}\t{}\t{}\tfalling\n",
                        l.railroad, l.line, l.rising, l.falling
                    ),
                    1,
                )
                .unwrap();
            }
            db.store_train_records(0, i64::MAX, &recs).unwrap();
        }
        let ids: Vec<i64> = st
            .db
            .lock()
            .unwrap()
            .train_records(0, 100)
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect();
        assert_eq!(ids.len(), 6);
        let get = |id: i64| {
            let st = st.clone();
            async move {
                let Ok(r) = api_train_record(State(st), Path(id)).await else {
                    panic!("api_train_record failed")
                };
                let status = r.status();
                let body = to_bytes(r.into_body(), 1 << 24).await.unwrap();
                (
                    status,
                    serde_json::from_slice::<serde_json::Value>(&body).ok(),
                )
            }
        };
        let mut classes = Vec::new();
        for id in &ids {
            let (s, r) = get(*id).await;
            assert_eq!(s, StatusCode::OK);
            let r = r.unwrap();
            assert!(crate::train_page::uncovered(&r).is_empty(), "{r}");
            assert!(r["join_notes"].is_array());
            if r["unit_addr"] == 12345 {
                assert_eq!(r["line"]["rising"], "north");
                assert_eq!(r["waysides"][1]["to_aspect"], "stop");
            }
            classes.push(r["class"].as_str().unwrap().to_owned());
        }
        classes.sort();
        assert_eq!(
            classes,
            [
                "dpu_only",
                "idle",
                "locos_only",
                "polling",
                "train",
                "train"
            ]
        );
        assert_eq!(get(999_999).await.0, StatusCode::NOT_FOUND);
        let look = |id: Option<i64>, t: Option<i64>| {
            api_train_lookup(
                State(st.clone()),
                Query(super::LookupQuery { part: None, id, t }),
            )
        };
        let Ok(r) = look(Some(ids[0]), None).await else {
            panic!("lookup failed")
        };
        assert_eq!(r.status(), StatusCode::OK);
        let Ok(r404) = look(Some(999_999), None).await else {
            panic!("lookup failed")
        };
        assert_eq!(r404.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn line_without_line_data_says_why() {
        let Ok(super::Json(v)) = super::api_itc_line(super::State(state(""))).await else {
            panic!("api_itc_line failed");
        };
        assert!(v["line"].is_null());
        assert_eq!(v["reason"], "no_line_data");
        assert_eq!(v["waysides"], serde_json::json!([]));
        assert_eq!(v["station_label"], "station");
    }

    #[tokio::test]
    async fn config_has_mode_line_and_station_label() {
        let st = state("");
        st.decoders.lock().unwrap().accept(
            "x",
            chrono::Utc::now().timestamp_millis(),
            serde_json::json!({"channel": "dpu-452925000"}),
            super::SOURCE_LIVE_MS,
        );
        let c = super::api_config(super::State(st)).await.0;
        assert_eq!(c["mode"], "table");
        assert_eq!(c["station_label"], "station");
        assert_eq!(c["timezone"], "");
        assert_eq!(c["version"], env!("CARGO_PKG_VERSION"));
        assert!(c["now_ms"].as_i64().unwrap() > 1_700_000_000_000);
        assert_eq!(c["dpu_bands"]["452"]["live"], true);
        assert_eq!(
            c["dpu_bands"]["452"]["since_ms"],
            c["dpu_bands"]["452"]["last_ms"]
        );
        assert_eq!(c["sources"]["dpu"]["since_ms"], 1_000);
        // a report counts, also without a stored message; the others were never set up
        assert_eq!(c["sources"]["dpu"]["seen"], true);
        assert_eq!(c["sources"]["hot"]["seen"], false);
        assert!(c["line"].is_null()); // no line data imported
        assert_eq!(c["lines"], serde_json::json!([]));
    }

    #[test]
    fn station_label_and_timezone_from_env_style_args() {
        let c = Config::from_args(&Args::parse_from([
            "fredhub",
            "--station-label",
            " my-station ",
            "--timezone",
            "America/Los_Angeles",
        ]))
        .unwrap();
        assert_eq!(
            (c.station_label.as_str(), c.timezone.as_str()),
            ("my-station", "America/Los_Angeles")
        );
        assert!(
            Config::from_args(&Args::parse_from(["fredhub", "--timezone", "PST; drop"])).is_err()
        );
        assert!(Config::from_args(&Args::parse_from(["fredhub", "--timezone", "/x"])).is_err());
    }

    #[test]
    fn live_distance_from_args() {
        let max = |v: &str| {
            Config::from_args(&Args::parse_from([
                "fredhub",
                &format!("--live-distance-mi={v}"),
            ]))
            .map(|c| c.approach_max_mi)
        };
        assert_eq!(max("").unwrap(), 15.0);
        assert_eq!(max(" 30 ").unwrap(), 30.0);
        assert_eq!(max("50").unwrap(), 50.0);
        for v in ["0", "-5", "101", "NaN", "far"] {
            assert!(max(v).is_err(), "{v}");
        }
    }

    /// The routes removed in 0.20.0 with the pages before it: old API paths answer 410 naming
    /// what replaces them, the old pages' files are gone, the moved paths still redirect, and the
    /// new Raw data endpoint answers.
    #[tokio::test]
    async fn removed_routes_redirect_or_name_their_replacement() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, super::app(state(""))).await });
        let r = tokio::task::spawn_blocking(move || {
            let agent = ureq::AgentBuilder::new().redirects(0).build();
            let get = |p: &str| match agent.get(&format!("http://{addr}{p}")).call() {
                Ok(r) => (
                    r.status(),
                    r.header("location").map(str::to_owned),
                    r.into_string().unwrap_or_default(),
                ),
                Err(ureq::Error::Status(c, r)) => (
                    c,
                    r.header("location").map(str::to_owned),
                    r.into_string().unwrap_or_default(),
                ),
                Err(e) => panic!("{p}: {e}"),
            };
            [
                "/map",
                "/api/bursts?kind=eot&page=1",
                "/api/frames?limit=5",
                "/api/trains/13579/1800000000000",
                "/css/legacy.css",
                "/js/legacy/common.js",
                "/",
                "/api/raw/eot",
                "/api/raw/itc?type=0x05&channel=220.1375",
                "/api/raw/eot?type=cntl",
                "/api/raw/nope",
            ]
            .map(|p| (p, get(p)))
        })
        .await
        .unwrap();
        let by = |p: &str| r.iter().find(|x| x.0 == p).unwrap().1.clone();
        assert_eq!(by("/map").0, 308);
        assert_eq!(by("/map").1.as_deref(), Some("./"));
        for (p, instead) in [
            ("/api/bursts?kind=eot&page=1", "/api/raw/eot"),
            ("/api/frames?limit=5", "/api/raw/eot"),
            ("/api/trains/13579/1800000000000", "/api/trains/lookup"),
        ] {
            let (code, _, body) = by(p);
            assert_eq!(code, 410, "{p}");
            assert!(body.contains(instead), "{p}: {body}");
        }
        assert_eq!(by("/css/legacy.css").0, 404);
        assert_eq!(by("/js/legacy/common.js").0, 404);
        let (code, _, index) = by("/");
        assert_eq!(code, 200);
        assert!(
            !index.contains("legacy"),
            "index.html still loads an old page file"
        );
        let (code, _, body) = by("/api/raw/eot");
        assert_eq!(code, 200);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (v["kind"].as_str(), v["items"].as_array().map(Vec::len)),
            (Some("eot"), Some(0))
        );
        assert_eq!(by("/api/raw/itc?type=0x05&channel=220.1375").0, 200);
        assert_eq!(by("/api/raw/eot?type=cntl").0, 400);
        assert_eq!(by("/api/raw/nope").0, 400);
    }

    #[tokio::test]
    async fn static_files_are_compressed_for_those_who_accept_it() {
        use super::{static_file, HeaderMap, StatusCode};
        let with = |k: &'static str, v: &str| {
            let mut h = HeaderMap::new();
            h.insert(k, v.parse().unwrap());
            h
        };
        let plain = static_file("js/main.js", &HeaderMap::new());
        assert!(!plain.headers().contains_key("content-encoding"));
        assert_eq!(plain.headers()["vary"], "accept-encoding");
        for yes in ["gzip", "deflate, GZIP;q=0.5, br"] {
            let r = static_file("js/main.js", &with("accept-encoding", yes));
            assert_eq!(r.headers()["content-encoding"], "gzip", "{yes}");
            assert_ne!(r.headers()["etag"], plain.headers()["etag"]);
            let etag = r.headers()["etag"].to_str().unwrap().to_owned();
            let body = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
            assert_eq!(body[..2], [0x1f, 0x8b]);
            for known in [etag.clone(), format!("W/{etag}"), format!("\"x\", {etag}")] {
                let mut h = with("accept-encoding", yes);
                h.insert("if-none-match", known.parse().unwrap());
                let r = static_file("js/main.js", &h);
                assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
                assert_eq!(r.headers()["etag"], etag.as_str());
                assert!(!r.headers().contains_key("content-encoding"));
            }
        }
        for no in ["br", "gzip;q=0", "identity"] {
            let r = static_file("js/main.js", &with("accept-encoding", no));
            assert!(!r.headers().contains_key("content-encoding"), "{no}");
        }
        // an image is compressed already
        let r = static_file(
            "vendor/leaflet/images/layers.png",
            &with("accept-encoding", "gzip"),
        );
        assert!(!r.headers().contains_key("content-encoding"));
        assert!(!r.headers().contains_key("vary"));
    }

    /// The security headers, the check of the host name, and who may open a live socket.
    #[tokio::test]
    async fn hosts_origins_and_headers() {
        let args = Args::parse_from(["fredhub", "--allowed-hosts", "fredhub.example.com"]);
        let mut st = std::sync::Arc::into_inner(state("")).unwrap();
        let open = super::app(state(""));
        st.cfg = Config::from_args(&args).unwrap();
        let listed = super::app(std::sync::Arc::new(st));
        let mut at = Vec::new();
        for app in [open, listed] {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            at.push(l.local_addr().unwrap());
            let never = std::future::pending::<()>();
            tokio::spawn(super::serve::serve(l, app, Default::default(), never));
        }
        tokio::task::spawn_blocking(move || {
            let ask = |i: usize, head: &str| {
                use std::io::{Read, Write};
                let mut c = std::net::TcpStream::connect(at[i]).unwrap();
                write!(c, "GET {head}\r\n\r\n").unwrap();
                let (mut b, mut one) = (Vec::new(), [0u8]);
                while !b.ends_with(b"\r\n\r\n") && c.read(&mut one).unwrap() == 1 {
                    b.push(one[0]);
                }
                String::from_utf8(b).unwrap().to_lowercase()
            };
            let page = ask(0, "/ HTTP/1.1\r\nhost: any.example");
            assert!(page.starts_with("http/1.1 200"));
            assert!(page.contains("content-security-policy: default-src 'self'; script-src 'self';"));
            assert!(page.contains("x-content-type-options: nosniff"));
            let api = ask(0, "/api/itc HTTP/1.1\r\nhost: any.example");
            assert!(api.contains("nosniff") && !api.contains("content-security-policy"));
            for (host, ok) in [("fredhub.example.com", true), ("127.0.0.1", true), ("any.example", false)] {
                let r = ask(1, &format!("/api/itc HTTP/1.1\r\nhost: {host}"));
                assert!(r.starts_with(if ok { "http/1.1 200" } else { "http/1.1 421" }), "{r}");
            }
            let live = |origin: &str| {
                ask(0, &format!("/api/live HTTP/1.1\r\nhost: hub:8083\r\nconnection: upgrade\r\nupgrade: websocket\r\n\
                                 sec-websocket-version: 13\r\nsec-websocket-key: AAAAAAAAAAAAAAAAAAAAAA=={origin}"))
            };
            assert!(live("").starts_with("http/1.1 101"));
            assert!(live("\r\norigin: http://hub:8083").starts_with("http/1.1 101"));
            assert!(live("\r\norigin: https://evil.example").starts_with("http/1.1 403"));
        })
        .await
        .unwrap();
    }

    /// A page sees at once, and then every 10 s, that its live socket is alive.
    #[tokio::test]
    async fn the_live_socket_says_that_it_is_alive() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        let never = std::future::pending::<()>();
        tokio::spawn(super::serve::serve(
            l,
            super::app(state("")),
            Default::default(),
            never,
        ));
        let got = tokio::task::spawn_blocking(move || {
            use std::io::{Read, Write};
            let mut c = std::net::TcpStream::connect(at).unwrap();
            c.set_read_timeout(Some(std::time::Duration::from_secs(14)))
                .unwrap();
            write!(
                c,
                "GET /api/live HTTP/1.1\r\nhost: hub\r\nconnection: upgrade\r\nupgrade: websocket\r\n\
                 sec-websocket-version: 13\r\nsec-websocket-key: AAAAAAAAAAAAAAAAAAAAAA==\r\n\r\n"
            )
            .unwrap();
            let (mut b, mut one) = (Vec::new(), [0u8]);
            let count = |b: &[u8]| String::from_utf8_lossy(b).matches(r#"{"kind":"alive"}"#).count();
            while count(&b) < 2 && matches!(c.read(&mut one), Ok(1)) {
                b.push(one[0]);
            }
            count(&b)
        })
        .await
        .unwrap();
        assert_eq!(got, 2);
    }

    /// Long histories are cut, and the answer says so.
    #[tokio::test]
    async fn a_long_history_is_cut() {
        let st = state("");
        let (_, recs) = crate::train_list::tests::fixture();
        let now = chrono::Utc::now().timestamp_millis();
        let ask = |n: i64| {
            let many: Vec<_> = (0..n)
                .map(|i| {
                    let mut r = recs[0].clone();
                    let at = now - 10_000_000 + i * 1_000;
                    r["anchor_ms"] = at.into();
                    r["span"] = serde_json::json!({"start_ms": at, "end_ms": at + 500});
                    r["parts"] = serde_json::json!([format!("pass:{i}")]);
                    r
                })
                .collect();
            let mut db = st.db.lock().unwrap();
            db.store_train_records(now - 20_000_000, now, &many)
                .unwrap();
            st.trains_ready.store(true, Ordering::Release);
        };
        for (n, cut) in [(1_000, false), (1_003, true)] {
            ask(n);
            let q: super::TrainsQuery = serde_json::from_str("{}").unwrap();
            let r = super::api_trains(super::State(st.clone()), super::Query(q)).await;
            let r = super::IntoResponse::into_response(r.ok().unwrap());
            let b = axum::body::to_bytes(r.into_body(), 1 << 26).await.unwrap();
            let v: super::Value = serde_json::from_slice(&b).unwrap();
            assert_eq!(
                (v["total"].as_i64(), v["truncated"].as_bool()),
                (Some(n), Some(cut))
            );
            let t = v["trains"].as_array().unwrap();
            assert_eq!(t.len(), 1_000);
            assert_eq!(
                t[0]["anchor_ms"],
                now - 10_000_000 + (n - 1) * 1_000,
                "the newest first"
            );
        }
    }

    /// The layer over a real connection: large answers only, not twice, and not the live socket.
    #[tokio::test]
    async fn large_api_answers_are_compressed() {
        use axum::http::header::CONTENT_TYPE;
        let app = axum::Router::new()
            .route("/large", axum::routing::get(|| async { "a".repeat(5_000) }))
            .route("/small", axum::routing::get(|| async { "a".repeat(500) }))
            .route(
                "/image",
                axum::routing::get(|| async { ([(CONTENT_TYPE, "image/png")], "a".repeat(5_000)) }),
            )
            .route(
                "/file",
                axum::routing::get(|h: super::HeaderMap| async move {
                    super::static_file("js/main.js", &h)
                }),
            )
            .layer(super::compression());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        tokio::task::spawn_blocking(move || {
            // the answer as it is on the wire: ureq would unpack it
            let get = |p: &str, enc: &str| {
                use std::io::{Read, Write};
                let mut c = std::net::TcpStream::connect(addr).unwrap();
                write!(c, "GET {p} HTTP/1.0\r\naccept-encoding: {enc}\r\n\r\n").unwrap();
                let mut all = Vec::new();
                c.read_to_end(&mut all).unwrap();
                let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
                let head = String::from_utf8_lossy(&all[..end]).to_lowercase();
                let of = |k: &str| {
                    head.lines()
                        .find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_owned()))
                };
                let vary = of("vary:").unwrap_or_default();
                (of("content-encoding:"), vary, all[end + 4..].to_vec())
            };
            let (e, v, b) = get("/large", "gzip");
            assert_eq!(e.as_deref(), Some("gzip"));
            assert!(v.contains("accept-encoding") && b.len() < 200, "{v}");
            let (e, v, b) = get("/large", "identity");
            assert!(e.is_none() && v.contains("accept-encoding") && b.len() == 5_000);
            assert_eq!(get("/small", "gzip").2.len(), 500);
            assert_eq!(get("/image", "gzip").2.len(), 5_000);
            // the static file as it is embedded
            let (e, _, b) = get("/file", "gzip");
            let gz = super::embedded::STATIC_FILES
                .iter()
                .find(|f| f.0 == "js/main.js")
                .unwrap()
                .3;
            assert!(e.as_deref() == Some("gzip") && b == gz);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn serves_embedded_static_files_with_etag() {
        use super::{static_file, HeaderMap, StatusCode};
        let r = static_file("index.html", &HeaderMap::new());
        assert_eq!(r.status(), StatusCode::OK);
        let etag = r.headers()["etag"].clone();
        let mut h = HeaderMap::new();
        h.insert("if-none-match", etag);
        assert_eq!(
            static_file("index.html", &h).status(),
            StatusCode::NOT_MODIFIED
        );
        let js = static_file("js/main.js", &HeaderMap::new());
        assert_eq!(
            js.headers()["content-type"],
            "text/javascript; charset=utf-8"
        );
        for (font, kind) in [
            ("oswald.woff2", "font/woff2"),
            ("raleway.woff", "font/woff"),
        ] {
            let r = static_file(&format!("vendor/fonts/{font}"), &HeaderMap::new());
            assert_eq!(r.headers()["content-type"], kind);
        }
        let app = static_file("manifest.webmanifest", &HeaderMap::new());
        assert_eq!(app.headers()["content-type"], "application/manifest+json");
        for old in [
            "vendor/leaflet.js",
            "vendor/leaflet.css",
            "vendor/images/layers.png",
        ] {
            assert_eq!(
                static_file(old, &HeaderMap::new()).status(),
                StatusCode::OK,
                "{old}"
            );
        }
        assert_eq!(
            static_file("nope.js", &HeaderMap::new()).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// The page names its files with their hash. Those are kept; files of another version do not mix.
    #[tokio::test]
    async fn browsers_keep_the_files_of_one_version() {
        use super::{static_file, HeaderMap, StatusCode};
        let hash = super::embedded::FILES_HASH;
        let get = |p: &str| {
            let r = static_file(p, &HeaderMap::new());
            let cache = r.headers()["cache-control"].to_str().unwrap().to_owned();
            (r, cache)
        };
        let (r, cache) = get("index.html");
        assert_eq!(cache, "no-cache");
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let page = String::from_utf8(b.to_vec()).unwrap();
        let mut kept = 0;
        for a in page.split(['"', '\'']).filter(|a| {
            [".js", ".css", ".svg", ".png", ".webmanifest"]
                .iter()
                .any(|e| a.ends_with(e))
        }) {
            let (r, cache) = get(a);
            assert_eq!(r.status(), StatusCode::OK, "{a}");
            if a.ends_with(".png") || a.ends_with(".webmanifest") {
                assert_eq!(cache, "no-cache", "{a}");
            } else {
                assert!(a.starts_with(&format!("f/{hash}/")), "{a}");
                assert!(cache.contains("immutable"), "{a}: {cache}");
                kept += 1;
            }
        }
        assert!(kept >= 7, "{page}");
        for (p, code, cache) in [
            ("js/main.js", 200, "no-cache"),
            ("f/0123456789abcdef/js/main.js", 404, "no-store"),
            ("f/0123456789abcdef/js/first.js", 200, "no-store"),
        ] {
            let (r, c) = get(p);
            assert_eq!((r.status().as_u16(), c.as_str()), (code, cache), "{p}");
        }
    }

    #[test]
    fn json_that_did_not_change_is_not_sent_again() {
        use super::{json_with_etag, HeaderMap, StatusCode};
        let v = serde_json::json!({"lines": [1, 2]});
        let r = json_with_etag(&HeaderMap::new(), &v);
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()["content-type"], "application/json");
        let mut h = HeaderMap::new();
        h.insert("if-none-match", r.headers()["etag"].clone());
        assert_eq!(json_with_etag(&h, &v).status(), StatusCode::NOT_MODIFIED);
        let new = serde_json::json!({"lines": [1, 2, 3]});
        assert_eq!(json_with_etag(&h, &new).status(), StatusCode::OK);
    }

    #[test]
    fn decoder_key_and_disabled_stats() {
        use super::{decoder_key, decoder_metrics};
        let k = |s: &str| decoder_key(&serde_json::from_str(s).unwrap());
        assert_eq!(k(r#"{"station":"s1","channel":"eot"}"#), "s1 eot");
        assert_eq!(
            k(r#"{"station":"s1","name":"hot-dpu","channel":"probe-457950000"}"#),
            "s1 hot-dpu probe-457950000"
        );
        assert_eq!(
            k(r#"{"station":"s1","name":null,"channel":"hot"}"#),
            "s1 hot"
        );
        assert_eq!(k(r#"{"input":"rtlsdr:x","name":"itc"}"#), "rtlsdr:x itc");
        assert_eq!(k("{}"), "fredd");
        // a disabled fredd's stats message: no channel, no realtime
        let line = r#"{"schema":1,"type":"stats","station":"s1","name":"itc","enabled":false,"uptime_s":61,"frames":0}"#;
        let Some(super::Incoming::Stats(v)) = parse(line) else {
            panic!("disabled stats rejected")
        };
        let mut m = std::collections::BTreeMap::new();
        m.insert(decoder_key(&v), (0i64, v));
        let on: serde_json::Value =
            serde_json::json!({"station":"s1","channel":"eot","uptime_s":5,"realtime":1.0});
        m.insert(decoder_key(&on), (0, on));
        let out = decoder_metrics(&m);
        assert!(
            out.contains("fredhub_decoder_enabled{decoder=\"s1 itc\"} 0"),
            "{out}"
        );
        assert!(
            out.contains("fredhub_decoder_enabled{decoder=\"s1 eot\"} 1"),
            "{out}"
        );
        assert!(!out.contains("fredhub_decoder_realtime_ratio{decoder=\"s1 itc\"}"));
    }
}
