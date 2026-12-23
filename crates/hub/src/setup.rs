//! The settings that the page `#/setup` can save (`/api/setup`).
//!
//! A value from the environment or the command line wins and is fixed; then the saved value (table
//! `settings`); then the default. Both kinds go through [`Config::from_args`], so there is one set
//! of rules. The hub reads the settings once, at its start: a successful save restarts it.

use crate::db::Db;
use crate::{same_secret, Args, Config, St};
use anyhow::{Context, Result};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use clap::parser::ValueSource;
use clap::ArgMatches;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

pub const SCHEMA: &str = "
-- Settings saved on the page #/setup, and its setup code.
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_ms INTEGER NOT NULL
);
";

/// The settings that can be saved, and nothing else. `position` is latitude and longitude together.
pub const KEYS: [&str; 5] = [
    "position",
    "station_label",
    "timezone",
    "map",
    "speed_units",
];
/// The row of the setup code. Not in [`KEYS`]: no answer of the API contains it.
const CODE_KEY: &str = "setup_code";
/// The request header that carries the setup code. A page of another site cannot send it: that needs
/// a CORS permission, which the hub never gives.
pub const CODE_HEADER: &str = "x-fredhub-setup-code";
/// Largest request body of `POST /api/setup`.
pub const MAX_BODY: usize = 4 * 1024;
const MAX_LABEL: usize = 60;
const MAX_ZONE: usize = 64;
/// Wait before the answer to a wrong code.
const WRONG_CODE_DELAY: Duration = Duration::from_secs(1);
/// Requests with a code are checked one after the other, for all clients together: so there is one
/// guess in a second, also with many connections. This many can wait, more are refused.
const WAITING: usize = 10;
static GUESSES: Guesses = Guesses::new(WRONG_CODE_DELAY);

struct Guesses {
    turn: tokio::sync::Mutex<()>,
    waiting: tokio::sync::Semaphore,
    delay: Duration,
}

impl Guesses {
    const fn new(delay: Duration) -> Self {
        Guesses {
            turn: tokio::sync::Mutex::const_new(()),
            waiting: tokio::sync::Semaphore::const_new(WAITING),
            delay,
        }
    }

    /// Whether `code` is the right one; `None`: too many wait already.
    async fn check(&self, code: &str, right: &str) -> Option<bool> {
        let _place = self.waiting.try_acquire().ok()?;
        let _turn = self.turn.lock().await;
        let ok = same_secret(code.as_bytes(), right.as_bytes());
        if !ok {
            tokio::time::sleep(self.delay).await;
        }
        Some(ok)
    }
}

/// Letters and digits that do not look like each other (no 0, 1, I, L, O).
const ALPHABET: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
/// 31^10 is more than 49 bits.
const CODE_LEN: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The environment or the command line: the page cannot change it.
    Env,
    Saved,
    Default,
}

/// The settings as the hub started with them.
#[derive(Clone)]
pub struct Setup {
    /// From the environment and the command line only.
    given: Args,
    /// With the saved values: what the hub runs with.
    pub args: Args,
    sources: BTreeMap<&'static str, Source>,
    code: String,
}

/// The settings that the environment or the command line sets. An empty value counts as not set:
/// for each of these settings, empty means the default. One half of a position fixes both.
pub fn given_keys(m: &ArgMatches, a: &Args) -> BTreeSet<&'static str> {
    let set = |id: &str, v: &str| {
        !v.trim().is_empty()
            && matches!(
                m.value_source(id),
                Some(ValueSource::EnvVariable | ValueSource::CommandLine)
            )
    };
    [
        ("position", set("lat", &a.lat) || set("lon", &a.lon)),
        ("station_label", set("station_label", &a.station_label)),
        ("timezone", set("timezone", &a.timezone)),
        ("map", set("map", &a.map)),
        ("speed_units", set("speed_units", &a.speed_units)),
    ]
    .into_iter()
    .filter_map(|(k, on)| on.then_some(k))
    .collect()
}

/// Put one stored value into the arguments, and check all of them with the rules of the environment.
fn put(a: &Args, key: &str, value: &str) -> Result<Args> {
    let mut a = a.clone();
    match key {
        "position" => {
            let (lat, lon) = value
                .split_once(',')
                .context("a position is latitude,longitude")?;
            anyhow::ensure!(
                !lat.trim().is_empty() && !lon.trim().is_empty(),
                "a position is latitude,longitude"
            );
            (a.lat, a.lon) = (lat.trim().to_owned(), lon.trim().to_owned());
        }
        "station_label" => {
            anyhow::ensure!(
                value.chars().count() <= MAX_LABEL && !value.chars().any(char::is_control),
                "station_label: at most {MAX_LABEL} characters, in one line"
            );
            a.station_label = value.to_owned();
        }
        "timezone" => {
            anyhow::ensure!(value.len() <= MAX_ZONE, "timezone: too long");
            a.timezone = value.to_owned();
        }
        "map" => a.map = value.to_owned(),
        "speed_units" => a.speed_units = value.to_owned(),
        _ => anyhow::bail!("not a setting: {key}"),
    }
    Config::from_args(&a)?;
    Ok(a)
}

impl Setup {
    /// Read the saved settings and the setup code (made at the first start). A saved value that does
    /// not pass the checks must not stop the hub: it goes to the log, and the default applies.
    pub fn load(db: &mut Db, given: Args, fixed: &BTreeSet<&'static str>) -> Result<Self> {
        let saved = db.settings()?;
        let mut args = given.clone();
        let mut sources = BTreeMap::new();
        for k in KEYS {
            let source = match saved.get(k) {
                _ if fixed.contains(k) => Source::Env,
                Some(v) => match put(&args, k, v) {
                    Ok(a) => {
                        args = a;
                        Source::Saved
                    }
                    Err(e) => {
                        eprintln!("fredhub: the saved setting {k} is not valid, so the default applies: {e:#}");
                        Source::Default
                    }
                },
                None => Source::Default,
            };
            sources.insert(k, source);
        }
        let code = match saved.get(CODE_KEY) {
            Some(c) if valid_code(c) => c.clone(),
            _ => {
                let c = new_code()?;
                let now = chrono::Utc::now().timestamp_millis();
                db.save_settings(&[(CODE_KEY, Some(c.clone()))], now)?;
                c
            }
        };
        Ok(Setup {
            given,
            args,
            sources,
            code,
        })
    }

    /// The setup code as a person reads it: `ABCDE-FGHJK`.
    pub fn shown_code(&self) -> String {
        let (a, b) = self.code.split_at(CODE_LEN / 2);
        format!("{a}-{b}")
    }

    fn source(&self, key: &str) -> Source {
        self.sources.get(key).copied().unwrap_or(Source::Default)
    }

    /// Each setting with its value, its source, and whether it is fixed. Never the code.
    fn json(&self, cfg: &Config) -> Value {
        let mut out = serde_json::Map::new();
        for k in KEYS {
            let source = self.source(k);
            let value = match k {
                "position" => match cfg.lat.zip(cfg.lon) {
                    Some((lat, lon)) => json!({"lat": lat, "lon": lon}),
                    None => Value::Null,
                },
                // the default is a word for the program, not a name
                "station_label" if source == Source::Default => json!(""),
                "station_label" => json!(cfg.station_label),
                "timezone" => json!(cfg.timezone),
                "map" => json!(if cfg.map_off { "off" } else { "on" }),
                _ => json!(cfg.speed_units),
            };
            let name = match source {
                Source::Env => "env",
                Source::Saved => "saved",
                Source::Default => "default",
            };
            out.insert(
                k.into(),
                json!({"value": value, "source": name, "fixed": source == Source::Env}),
            );
        }
        Value::Object(out)
    }
}

fn valid_code(c: &str) -> bool {
    c.len() == CODE_LEN && c.bytes().all(|b| ALPHABET.contains(&b))
}

/// A random code from the operating system's generator, each character with the same chance.
fn new_code() -> Result<String> {
    use std::io::Read;
    let mut os = std::fs::File::open("/dev/urandom").context("open /dev/urandom")?;
    let n = ALPHABET.len() as u8;
    let limit = u8::MAX - u8::MAX % n; // above it, the first characters would come more often
    let mut code = String::new();
    while code.len() < CODE_LEN {
        let mut b = [0u8; 1];
        os.read_exact(&mut b).context("read /dev/urandom")?;
        if b[0] < limit {
            code.push(ALPHABET[(b[0] % n) as usize] as char);
        }
    }
    Ok(code)
}

/// A typed code: small letters, spaces and dashes do not matter.
fn typed_code(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The text to store for a value of the request; `None` for `null`: back to the default.
fn to_text(key: &str, v: &Value) -> std::result::Result<Option<String>, String> {
    let text = || v.as_str().map(|s| s.trim().to_owned());
    Ok(match (key, v) {
        (_, Value::Null) => None,
        ("position", _) => {
            let (Some(lat), Some(lon)) = (v["lat"].as_f64(), v["lon"].as_f64()) else {
                return Err("position: two numbers, lat and lon".into());
            };
            // 6 decimals are 0.1 m
            let r = |x: f64| (x * 1e6).round() / 1e6;
            Some(format!("{},{}", r(lat), r(lon)))
        }
        ("speed_units", _) => {
            let units: Option<Vec<&str>> = v
                .as_array()
                .and_then(|a| a.iter().map(Value::as_str).collect());
            match units {
                Some(u) if (1..=3).contains(&u.len()) => Some(u.join(",")),
                _ => return Err("speed_units: a list of mph, kmh or ms".into()),
            }
        }
        ("map", _) => match text().as_deref() {
            Some(m @ ("on" | "off")) => Some(m.to_owned()),
            _ => return Err("map: on or off".into()),
        },
        // an empty name or zone is the default
        _ => match text() {
            Some(t) => Some(t).filter(|t| !t.is_empty()),
            None => return Err(format!("{key}: a text")),
        },
    })
}

fn refuse(status: StatusCode, text: impl Into<String>) -> Response {
    (status, text.into()).into_response()
}

/// `GET /api/setup`.
pub async fn api_get(State(st): State<St>) -> Json<Value> {
    Json(json!({"settings": st.setup.json(&st.cfg), "started_ms": st.started_ms}))
}

/// `POST /api/setup`: a JSON object with the settings to change; `null` gives the default again.
/// After a change the hub restarts, so that every part of it uses the new values.
pub async fn api_post(State(st): State<St>, headers: HeaderMap, body: String) -> Response {
    let code = headers
        .get(CODE_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(typed_code)
        .unwrap_or_default();
    let ok = match code.is_empty() {
        true => Some(false),
        false => GUESSES.check(&code, &st.setup.code).await,
    };
    match ok {
        Some(true) => {}
        Some(false) => return refuse(StatusCode::UNAUTHORIZED, "the setup code is not correct"),
        None => {
            return refuse(
                StatusCode::TOO_MANY_REQUESTS,
                "too many requests with a setup code: try again in some seconds",
            )
        }
    }
    let Ok(Value::Object(req)) = serde_json::from_str::<Value>(&body) else {
        return refuse(StatusCode::BAD_REQUEST, "not a JSON object");
    };
    let mut args = st.setup.args.clone();
    let mut changes: Vec<(&str, Option<String>)> = Vec::new();
    for (k, v) in &req {
        let Some(key) = KEYS.into_iter().find(|x| x == k) else {
            return refuse(StatusCode::BAD_REQUEST, format!("not a setting: {k}"));
        };
        if st.setup.source(key) == Source::Env {
            return refuse(
                StatusCode::CONFLICT,
                format!("{key} is set in the compose file or on the command line"),
            );
        }
        let text = match to_text(key, v) {
            Ok(t) => t,
            Err(e) => return refuse(StatusCode::BAD_REQUEST, e),
        };
        match &text {
            Some(t) => match put(&args, key, t) {
                Ok(a) => args = a,
                Err(e) => return refuse(StatusCode::BAD_REQUEST, format!("{e:#}")),
            },
            None => {
                let d = &st.setup.given;
                match key {
                    "position" => (args.lat, args.lon) = (d.lat.clone(), d.lon.clone()),
                    "station_label" => args.station_label = d.station_label.clone(),
                    "timezone" => args.timezone = d.timezone.clone(),
                    "map" => args.map = d.map.clone(),
                    _ => args.speed_units = d.speed_units.clone(),
                }
            }
        }
        changes.push((key, text));
    }
    let now = chrono::Utc::now().timestamp_millis();
    let saved = {
        let mut db = st.db.lock().unwrap();
        db.settings().and_then(|old| {
            changes.retain(|(k, v)| old.get(*k) != v.as_ref());
            // with a position, the map asks other servers about it: the choice must be a decision of
            // the user, not the default
            let position = changes.iter().any(|(k, v)| *k == "position" && v.is_some());
            let chosen = match req.get("map") {
                Some(m) => !m.is_null(),
                None => st.setup.source("map") == Source::Env || old.contains_key("map"),
            };
            if position && !chosen {
                return Ok(false);
            }
            if !changes.is_empty() {
                // the code works for one save: the hub makes a new one at its restart
                changes.push((CODE_KEY, None));
                db.save_settings(&changes, now)?;
                changes.pop();
            }
            Ok(true)
        })
    };
    match saved {
        Ok(true) => {}
        Ok(false) => {
            return refuse(
                StatusCode::BAD_REQUEST,
                "a position needs a choice for the map: on or off",
            )
        }
        Err(e) => return refuse(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
    let restart = !changes.is_empty();
    if restart {
        let keys: Vec<&str> = changes.iter().map(|c| c.0).collect();
        eprintln!("fredhub: settings saved: {}", keys.join(", "));
        st.restart.notify_one();
    }
    Json(json!({"restart": restart, "started_ms": st.started_ms})).into_response()
}

impl Db {
    /// The table `settings`, also with the setup code: never send it as it is.
    pub fn settings(&self) -> Result<BTreeMap<String, String>> {
        let mut st = self.conn.prepare("SELECT key, value FROM settings")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Store all of `changes` or none; `None` deletes the setting.
    pub fn save_settings(&mut self, changes: &[(&str, Option<String>)], now_ms: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (k, v) in changes {
            match v {
                Some(v) => tx.execute(
                    "INSERT OR REPLACE INTO settings (key, value, updated_ms) VALUES (?1, ?2, ?3)",
                    params![k, v, now_ms],
                )?,
                None => tx.execute("DELETE FROM settings WHERE key = ?1", [k])?,
            };
        }
        tx.commit()?;
        Ok(())
    }
}

/// How long the HTTP server may take for its open requests when the hub stops or restarts. A live
/// socket never ends by itself.
pub const DRAIN: Duration = Duration::from_secs(3);
/// How long to wait for a running database write (a train model update, a delete of old data).
pub const DB_WAIT: Duration = Duration::from_secs(20);

/// Close the database: the main connection last, so that SQLite writes its log file into the database.
/// No other thread can use it after that: this keeps the locks until the process ends. After
/// `end` the hub goes on without it, which is as safe as a loss of power (WAL).
pub fn close_db(st: &St, end: Instant) {
    let (closed, done) = std::sync::mpsc::channel();
    let st = st.clone();
    // a thread of its own, because it must wait in the line for the lock: a job that takes the
    // lock again and again (a catch-up) never leaves it free
    std::thread::spawn(move || {
        for m in st.readers.iter().chain(&st.model_reader) {
            close(m.lock());
        }
        close(st.db.lock());
        let _ = closed.send(());
    });
    if done
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .is_err()
    {
        eprintln!("fredhub: the database is busy: not closed");
    }
}

/// Close a connection and keep its lock.
fn close<G: std::ops::DerefMut<Target = Db>>(db: std::sync::LockResult<G>) {
    let mut db = db.unwrap_or_else(std::sync::PoisonError::into_inner);
    match rusqlite::Connection::open_in_memory() {
        Ok(empty) => {
            let old = std::mem::replace(&mut db.conn, empty);
            if let Err((_, e)) = old.close() {
                eprintln!("fredhub: database not closed: {e}");
            }
        }
        Err(e) => eprintln!("fredhub: database not closed: {e}"),
    }
    std::mem::forget(db);
}

/// Start the same program again in this process: same number, arguments and environment, so it works
/// the same under s6, tini, plain Docker or a shell. The sockets close by themselves (close-on-exec).
/// Returns only when that failed.
pub fn exec_again(program: &std::path::Path) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    std::process::Command::new(program)
        .args(std::env::args_os().skip(1))
        .exec()
}

#[cfg(test)]
pub(crate) mod tests;
