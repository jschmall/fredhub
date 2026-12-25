//! SQLite storage and train-pass detection.

use crate::counts::Deleted;
use crate::hot_repeat::probable_repeat_of;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS passes (
    id INTEGER PRIMARY KEY,
    unit_addr INTEGER NOT NULL,
    station TEXT,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    frames INTEGER NOT NULL,
    min_pressure INTEGER,
    max_pressure INTEGER,
    last_pressure INTEGER,
    moving_frames INTEGER NOT NULL DEFAULT 0,
    hot_frames INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS passes_unit ON passes(unit_addr, end_ms);
CREATE INDEX IF NOT EXISTS passes_end ON passes(end_ms);
CREATE TABLE IF NOT EXISTS frames (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    unit_addr INTEGER NOT NULL,
    pass_id INTEGER NOT NULL REFERENCES passes(id),
    station TEXT,
    pressure INTEGER,
    motion INTEGER,
    level_dbfs REAL,
    msg TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'eot'
);
CREATE INDEX IF NOT EXISTS frames_ts ON frames(ts_ms);
CREATE INDEX IF NOT EXISTS frames_unit ON frames(unit_addr, ts_ms);
-- Frames found on fredd probe channels (survey of unknown traffic, e.g. DPU); not part of passes.
CREATE TABLE IF NOT EXISTS probe_frames (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    station TEXT,
    freq_hz INTEGER NOT NULL,
    probe_as TEXT NOT NULL,
    inverted INTEGER NOT NULL,
    unit_addr INTEGER,
    level_dbfs REAL,
    freq_offset_hz REAL,
    msg TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS probe_frames_ts ON probe_frames(ts_ms);
-- Distributed power (DPU) messages.
CREATE TABLE IF NOT EXISTS dpu_messages (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    station TEXT,
    freq_hz INTEGER NOT NULL,
    train_key TEXT NOT NULL,
    addr TEXT NOT NULL,
    role TEXT NOT NULL,
    kind TEXT NOT NULL,
    msg TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS dpu_messages_ts ON dpu_messages(ts_ms);
-- ITC (220 MHz PTC radio) base stations, one row each: their beacons carry their position.
CREATE TABLE IF NOT EXISTS itc_bases (
    base_id TEXT PRIMARY KEY,
    lat REAL NOT NULL,
    lon REAL NOT NULL,
    local_channel INTEGER,
    util_raw INTEGER,
    channel INTEGER,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL,
    beacons INTEGER NOT NULL
);
";

/// IDs named in an `itc_packet` message's parsed fields: radio IDs of every kind, the wayside
/// (WIU) address and locomotive addresses. Without repeats, in the order found.
pub fn itc_ids(msg: &Value) -> Vec<String> {
    let f = &msg["fields"];
    let mut out: Vec<String> = Vec::new();
    let mut add = |v: &Value| {
        if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
            if !out.iter().any(|x| x == s) {
                out.push(s.to_string());
            }
        }
    };
    match f["kind"].as_str().unwrap_or("") {
        "qstat" | "ack" | "acq" | "cntl" => {
            for r in f["radios"]["v"].as_array().into_iter().flatten() {
                add(&r["id"]);
            }
        }
        "beacon" => add(&f["base_id"]["v"]),
        "time" => add(&f["radio"]["v"]),
        "wayside" => add(&f["address"]["v"]),
        "unicast" => {
            add(&f["src"]["v"]);
            add(&f["dst"]["v"]);
            add(&f["loco"]["v"]["radio"]);
            add(&f["loco"]["v"]["address"]);
        }
        _ => {}
    }
    out
}

/// Created after the migrations (it needs the `kind` column).
const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS frames_pass_kind ON frames(pass_id, kind, ts_ms);
-- versions before 0.32.0 had an index on `pass_id` alone: the one above does the same
DROP INDEX IF EXISTS frames_pass;
";

pub struct Db {
    pub(crate) conn: Connection,
    /// Frames from one unit closer together than this belong to one pass.
    pub pass_gap_ms: i64,
}

/// A frame as stored and broadcast.
#[derive(Debug, Clone, Serialize)]
pub struct Frame {
    pub id: i64,
    pub ts_ms: i64,
    pub unit_addr: i64,
    pub pass_id: i64,
    pub new_pass: bool,
    /// HOT: the id of the message that this one probably repeats (see [`crate::hot_repeat`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probable_repeat_of: Option<i64>,
    pub msg: Value,
}

#[derive(Debug, Serialize)]
pub struct Pass {
    pub id: i64,
    pub unit_addr: i64,
    pub station: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub frames: i64,
    pub min_pressure: Option<i64>,
    pub max_pressure: Option<i64>,
    pub last_pressure: Option<i64>,
    pub moving_frames: i64,
    /// HOT (head-of-train) commands addressed to this unit during the pass.
    pub hot_frames: i64,
    /// Frames (EOT and HOT) that passed the BCH check without correction.
    pub clean_frames: i64,
}

/// A stored DPU message.
#[derive(Debug, Clone, Serialize)]
pub struct DpuRow {
    pub id: i64,
    pub ts_ms: i64,
    #[serde(skip)]
    pub station: Option<String>,
    #[serde(skip)]
    pub freq_hz: i64,
    #[serde(skip)]
    pub train_key: String,
    pub addr: String,
    pub role: String,
    pub kind: String,
    /// The message as received from fredd.
    pub msg: Value,
}

/// ITC base stations kept. A receiver hears some dozens; more are made-up messages.
pub const MAX_ITC_BASES: i64 = 1_000;

/// An ITC base station: its position and latest beacon.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItcBase {
    pub base_id: String,
    pub lat: f64,
    pub lon: f64,
    pub local_channel: Option<i64>,
    pub util_raw: Option<i64>,
    /// Channel the latest beacon was heard on.
    pub channel: Option<i64>,
    pub first_ms: i64,
    pub last_ms: i64,
    pub beacons: i64,
}

const ITC_COLS: &str =
    "base_id, lat, lon, local_channel, util_raw, channel, first_ms, last_ms, beacons";

fn itc_row(r: &rusqlite::Row) -> rusqlite::Result<ItcBase> {
    Ok(ItcBase {
        base_id: r.get(0)?,
        lat: r.get(1)?,
        lon: r.get(2)?,
        local_channel: r.get(3)?,
        util_raw: r.get(4)?,
        channel: r.get(5)?,
        first_ms: r.get(6)?,
        last_ms: r.get(7)?,
        beacons: r.get(8)?,
    })
}

fn point_row(r: &rusqlite::Row) -> rusqlite::Result<Point> {
    Ok(Point {
        ts_ms: r.get(0)?,
        hot: r.get::<_, String>(1)? == "hot",
        freq_offset_hz: r.get(2)?,
        rf_dbfs: r.get(3)?,
        bch_corrected: r.get(4)?,
        pressure: r.get(5)?,
        motion: r.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
        raw: r.get(7)?,
        repeater: r.get(8)?,
        freq_quality: r.get(9)?,
    })
}

/// The train model reads the same frames every few seconds: one log line per hour is enough.
fn log_bad_frames(unit: i64, count: usize, id: i64, e: &rusqlite::Error) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(3600)) {
        return;
    }
    *last = Some(Instant::now());
    eprintln!(
        "fredhub: {count} stored messages of unit {unit} have a field of the wrong type and are not used for trains \
         (first: message {id}, {e}). This line comes at most once per hour."
    );
}

/// One frame of a unit, reduced to what train and speed analysis needs.
#[derive(Debug, Clone, Serialize)]
pub struct Point {
    pub ts_ms: i64,
    pub hot: bool,
    pub freq_offset_hz: Option<f64>,
    /// How even the carrier was, 0 to 1; `None`: not known (HOT, or fredd 0.28.0 and older).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freq_quality: Option<f64>,
    pub rf_dbfs: Option<f64>,
    pub bch_corrected: i64,
    pub pressure: Option<i64>,
    pub motion: bool,
    /// EOT: sent by a repeater (true) or by the train itself (false); `None`: not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeater: Option<bool>,
    /// The frame's raw bits (hex): frames of one transmission repeat the same message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// A pass counts (is shown, makes a unit) once it has a frame that needed no BCH correction, or
/// at least two frames: a single corrected frame from an otherwise unheard unit is often noise.
pub const CORROBORATED: &str = "(clean_frames > 0 OR frames + hot_frames >= 2)";

#[derive(Debug, Serialize)]
pub struct Unit {
    pub unit_addr: i64,
    pub first_ms: i64,
    pub last_ms: i64,
    pub passes: i64,
    pub frames: i64,
    pub last_pressure: Option<i64>,
}

#[derive(Debug, Default, Serialize)]
pub struct Totals {
    pub frames: i64,
    pub hot_frames: i64,
    pub passes: i64,
    pub units: i64,
    pub last_frame_ms: Option<i64>,
    pub probe_frames: i64,
    pub dpu_messages: i64,
}

fn pass_row(r: &rusqlite::Row) -> rusqlite::Result<Pass> {
    Ok(Pass {
        id: r.get(0)?,
        unit_addr: r.get(1)?,
        station: r.get(2)?,
        start_ms: r.get(3)?,
        end_ms: r.get(4)?,
        frames: r.get(5)?,
        min_pressure: r.get(6)?,
        max_pressure: r.get(7)?,
        last_pressure: r.get(8)?,
        moving_frames: r.get(9)?,
        hot_frames: r.get(10)?,
        clean_frames: r.get(11)?,
    })
}

const PASS_COLS: &str = "id, unit_addr, station, start_ms, end_ms, frames, min_pressure, max_pressure, last_pressure, moving_frames, hot_frames, clean_frames";

/// Read-only connections the API's GET handlers use ([`Db::open_reader`]).
pub const READERS: usize = 3;

impl Db {
    /// A read-only connection to the database file `path` (opened by [`Db::open`] first), for
    /// the API's GET handlers. With WAL, a read here does not wait for a write transaction on the
    /// main connection, such as a train model update; it reads the last committed state.
    /// `None` for an in-memory database, which only one connection can see.
    pub fn open_reader(path: &str, pass_gap_ms: i64) -> Result<Option<Self>> {
        use rusqlite::OpenFlags;
        if path.is_empty() || path == ":memory:" || path.contains("mode=memory") {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        crate::pack::views(&conn)?;
        Ok(Some(Self { conn, pass_gap_ms }))
    }

    pub fn open(path: &str, pass_gap_ms: i64) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(crate::itc::SCHEMA)?;
        conn.execute_batch(crate::itc_store::SCHEMA)?;
        conn.execute_batch(crate::itc_stats::SCHEMA)?;
        // network stats count every stored packet from the first one (older ones: itc_stats_catch_up)
        conn.execute(
            "INSERT OR IGNORE INTO itc_model (key, value) VALUES ('stats_cursor', 0)",
            [],
        )?;
        conn.execute_batch(crate::train_model::SCHEMA)?;
        conn.execute_batch(crate::setup::SCHEMA)?;
        conn.execute_batch(crate::pack::SCHEMA)?;
        // Columns added after the first release (CREATE TABLE IF NOT EXISTS keeps old tables as they were).
        let mut added = Vec::new();
        for (table, col, def) in [
            ("passes", "hot_frames", "INTEGER NOT NULL DEFAULT 0"),
            ("frames", "kind", "TEXT NOT NULL DEFAULT 'eot'"),
            ("frames", "freq_offset_hz", "REAL"),
            ("frames", "rf_dbfs", "REAL"),
            ("frames", "bch_corrected", "INTEGER NOT NULL DEFAULT 0"),
            ("frames", "repeater", "INTEGER"),
            ("frames", "freq_quality", "REAL"),
            ("passes", "clean_frames", "INTEGER NOT NULL DEFAULT 0"),
            ("itc_waysides", "position_source", "TEXT"),
            ("itc_waysides", "position_confidence", "TEXT"),
            ("itc_waysides", "position_error_m", "REAL"),
            ("itc_waysides", "imported_ms", "INTEGER"),
            ("itc_waysides", "layout", "TEXT"),
            ("itc_waysides", "layout_override", "TEXT"),
            ("itc_waysides", "layout_override_c", "TEXT"),
            ("itc_waysides", "signal_directions", "TEXT"),
            ("itc_waysides", "milepost_c", "TEXT"),
            ("itc_wayside_changes", "prev_ms", "INTEGER"),
            ("itc_wayside_changes", "burst_n", "INTEGER"),
            ("itc_wayside_changes", "burst_ms", "INTEGER"),
        ] {
            let has: bool = conn
                .prepare(&format!(
                    "SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"
                ))?
                .exists(params![col])?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {def}"))?;
                added.push(col);
            }
        }
        // Fill new columns from the stored messages (0.4.x databases).
        if added.contains(&"bch_corrected") {
            conn.execute_batch(
                "UPDATE frames SET bch_corrected = COALESCE(json_extract(msg, '$.bch_corrected'), 0),
                                   freq_offset_hz = COALESCE(freq_offset_hz, json_extract(msg, '$.freq_offset_hz'))",
            )?;
        }
        if added.contains(&"clean_frames") {
            conn.execute_batch(
                "UPDATE passes SET clean_frames = (SELECT COUNT(*) FROM frames f WHERE f.pass_id = passes.id AND f.bch_corrected = 0)",
            )?;
        }
        conn.execute_batch(INDEXES)?;
        if crate::itc_store::migrate(&mut conn)? {
            // the old packet table's pages are free now: give them back to the disk
            let t0 = Instant::now();
            conn.execute_batch("VACUUM")?;
            eprintln!(
                "fredhub: database compacted (VACUUM) in {:.1} s",
                t0.elapsed().as_secs_f64()
            );
        }
        conn.execute_batch(crate::itc_store::INDEXES)?;
        conn.execute_batch(crate::itc::INDEXES)?;
        crate::pack::views(&conn)?;
        Ok(Db { conn, pass_gap_ms })
    }

    /// Store one decoded EOT or HOT message (already validated), received at `ts_ms`.
    /// A HOT command joins (or opens) the pass of the EOT unit it addresses, but does not
    /// change that pass's EOT frame count or pressure figures.
    pub fn insert(&mut self, ts_ms: i64, msg: Value) -> Result<Frame> {
        let is_hot = msg["type"] == "hot";
        let kind = if is_hot { "hot" } else { "eot" };
        let eot = &msg[kind];
        let unit = eot["unit_addr"].as_i64().unwrap_or(-1);
        let pressure = if is_hot {
            None
        } else {
            eot["pressure_psig"].as_i64()
        };
        let motion = !is_hot && eot["motion"].as_bool().unwrap_or(false);
        let station = msg["station"].as_str().map(str::to_owned);
        let level = msg["level_dbfs"].as_f64();
        let corrected = msg["bch_corrected"].as_i64().unwrap_or(0);
        let clean = (corrected == 0) as i64;

        let tx = self.conn.transaction()?;
        let open: Option<i64> = tx
            .query_row(
                "SELECT id FROM passes WHERE unit_addr = ?1 AND end_ms >= ?2 ORDER BY end_ms DESC LIMIT 1",
                params![unit, ts_ms - self.pass_gap_ms],
                |r| r.get(0),
            )
            .optional()?;
        let (pass_id, new_pass) = match open {
            Some(id) if is_hot => {
                tx.execute(
                    "UPDATE passes SET end_ms = MAX(end_ms, ?2), hot_frames = hot_frames + 1, clean_frames = clean_frames + ?3 WHERE id = ?1",
                    params![id, ts_ms, clean],
                )?;
                (id, false)
            }
            None if is_hot => {
                tx.execute(
                    "INSERT INTO passes (unit_addr, station, start_ms, end_ms, frames, hot_frames, clean_frames) VALUES (?1, ?2, ?3, ?3, 0, 1, ?4)",
                    params![unit, station, ts_ms, clean],
                )?;
                (tx.last_insert_rowid(), true)
            }
            Some(id) => {
                tx.execute(
                    "UPDATE passes SET end_ms = MAX(end_ms, ?2), frames = frames + 1,
                       min_pressure = MIN(COALESCE(min_pressure, ?3), ?3), max_pressure = MAX(COALESCE(max_pressure, ?3), ?3),
                       last_pressure = ?3, moving_frames = moving_frames + ?4, clean_frames = clean_frames + ?5 WHERE id = ?1",
                    params![id, ts_ms, pressure, motion as i64, clean],
                )?;
                (id, false)
            }
            None => {
                tx.execute(
                    "INSERT INTO passes (unit_addr, station, start_ms, end_ms, frames, min_pressure, max_pressure, last_pressure, moving_frames, clean_frames)
                     VALUES (?1, ?2, ?3, ?3, 1, ?4, ?4, ?4, ?5, ?6)",
                    params![unit, station, ts_ms, pressure, motion as i64, clean],
                )?;
                (tx.last_insert_rowid(), true)
            }
        };
        tx.execute(
            "INSERT INTO frames (ts_ms, unit_addr, pass_id, station, pressure, motion, level_dbfs, msg, kind, freq_offset_hz, rf_dbfs, bch_corrected, repeater, freq_quality)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![ts_ms, unit, pass_id, station, pressure, motion as i64, level, msg.to_string(), kind,
                    msg["freq_offset_hz"].as_f64(), msg["rf_dbfs"].as_f64(), corrected, msg["repeater"].as_bool(),
                    msg["freq_quality"].as_f64()],
        )?;
        let id = tx.last_insert_rowid();
        let probable_repeat_of = probable_repeat_of(&tx, id, ts_ms, unit, &msg)?;
        tx.commit()?;
        Ok(Frame {
            id,
            ts_ms,
            unit_addr: unit,
            pass_id,
            new_pass,
            probable_repeat_of,
            msg,
        })
    }

    /// Store one probe-channel frame (already validated).
    pub fn insert_probe(&mut self, ts_ms: i64, msg: &Value) -> Result<i64> {
        let probe_as = msg["probe_as"].as_str().unwrap_or("eot");
        self.conn.execute(
            "INSERT INTO probe_frames (ts_ms, station, freq_hz, probe_as, inverted, unit_addr, level_dbfs, freq_offset_hz, msg)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                ts_ms,
                msg["station"].as_str(),
                msg["freq_hz"].as_i64(),
                probe_as,
                msg["inverted"].as_bool().unwrap_or(false) as i64,
                msg[probe_as]["unit_addr"].as_i64(),
                msg["level_dbfs"].as_f64(),
                msg["freq_offset_hz"].as_f64(),
                msg.to_string()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Newest probe-channel frames first (the stored messages, with `id` and `ts_ms` added).
    pub fn probe_frames(&self, limit: i64) -> Result<Vec<Value>> {
        let mut st = self.conn.prepare(
            "SELECT id, ts_ms, msg FROM probe_frames ORDER BY ts_ms DESC, id DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit], |r| {
            let mut v: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null);
            v["id"] = r.get::<_, i64>(0)?.into();
            v["ts_ms"] = r.get::<_, i64>(1)?.into();
            Ok(v)
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Store one DPU message (already validated).
    pub fn insert_dpu(&mut self, ts_ms: i64, msg: &Value) -> Result<i64> {
        let d = &msg["dpu"];
        self.conn.execute(
            "INSERT INTO dpu_messages (ts_ms, station, freq_hz, train_key, addr, role, kind, msg)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                ts_ms,
                msg["station"].as_str(),
                msg["freq_hz"].as_i64(),
                d["train_key"].as_str(),
                d["addr"].as_str(),
                d["role"].as_str(),
                d["kind"].as_str(),
                msg.to_string()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Record one ITC beacon (already validated), sent at `ts_ms`: the base station as it now
    /// stands. A beacon older than the latest one counts but changes nothing else. A new base takes
    /// the place of another one when there are [`MAX_ITC_BASES`]: the one with the fewest beacons,
    /// so one-time names go before a real base.
    pub fn insert_itc_beacon(&mut self, ts_ms: i64, msg: &Value) -> Result<ItcBase> {
        let b = &msg["itc"];
        let base = self.conn.query_row(
            &format!(
                "INSERT INTO itc_bases ({ITC_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, 1)
                 ON CONFLICT(base_id) DO UPDATE SET
                     lat = IIF(excluded.last_ms >= last_ms, excluded.lat, lat),
                     lon = IIF(excluded.last_ms >= last_ms, excluded.lon, lon),
                     local_channel = IIF(excluded.last_ms >= last_ms, COALESCE(excluded.local_channel, local_channel), local_channel),
                     util_raw = IIF(excluded.last_ms >= last_ms, excluded.util_raw, util_raw),
                     channel = IIF(excluded.last_ms >= last_ms, excluded.channel, channel),
                     first_ms = MIN(first_ms, excluded.first_ms),
                     last_ms = MAX(last_ms, excluded.last_ms), beacons = beacons + 1
                 RETURNING {ITC_COLS}"
            ),
            params![
                b["base_id"].as_str(),
                b["lat"].as_f64(),
                b["lon"].as_f64(),
                b["local_channel"].as_i64(),
                b["util_raw"].as_i64(),
                b["channel"].as_i64(),
                ts_ms
            ],
            itc_row,
        )?;
        if base.beacons == 1 {
            self.conn.execute(
                "DELETE FROM itc_bases WHERE base_id IN (SELECT base_id FROM itc_bases WHERE base_id <> ?1
                   ORDER BY beacons, last_ms LIMIT MAX(0, (SELECT COUNT(*) FROM itc_bases) - ?2))",
                params![base.base_id, MAX_ITC_BASES],
            )?;
        }
        Ok(base)
    }

    /// Every ITC base station heard.
    pub fn itc_bases(&self) -> Result<Vec<ItcBase>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {ITC_COLS} FROM itc_bases ORDER BY base_id"
        ))?;
        let rows = st.query_map([], itc_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn dpu_where(&self, clause: &str, p: impl rusqlite::Params) -> Result<Vec<DpuRow>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT id, ts_ms, station, freq_hz, train_key, addr, role, kind, msg FROM dpu_messages {clause} ORDER BY ts_ms, id"
        ))?;
        let rows = st.query_map(p, |r| {
            Ok(DpuRow {
                id: r.get(0)?,
                ts_ms: r.get(1)?,
                station: r.get(2)?,
                freq_hz: r.get(3)?,
                train_key: r.get(4)?,
                addr: r.get(5)?,
                role: r.get(6)?,
                kind: r.get(7)?,
                msg: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or(Value::Null),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// DPU messages since `from_ms`, oldest first.
    #[cfg(test)]
    pub fn dpu_since(&self, from_ms: i64) -> Result<Vec<DpuRow>> {
        self.dpu_where("WHERE ts_ms >= ?1", params![from_ms])
    }

    /// The DPU train whose first message is `id`: its messages, oldest first (empty if unknown).
    pub fn dpu_train(&self, id: i64, gap_ms: i64) -> Result<Vec<DpuRow>> {
        let mut rows = self.dpu_where(
            "WHERE EXISTS (SELECT 1 FROM dpu_messages f WHERE f.id = ?1
               AND dpu_messages.freq_hz = f.freq_hz AND dpu_messages.train_key = f.train_key
               AND dpu_messages.station IS f.station
               AND (dpu_messages.ts_ms, dpu_messages.id) >= (f.ts_ms, f.id))",
            params![id],
        )?;
        let end = rows
            .windows(2)
            .position(|w| w[1].ts_ms - w[0].ts_ms > gap_ms);
        rows.truncate(end.map_or(rows.len(), |i| i + 1));
        Ok(rows)
    }

    fn frames_where(&self, clause: &str, p: impl rusqlite::Params) -> Result<Vec<Frame>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT id, ts_ms, unit_addr, pass_id, msg FROM frames {clause}"
        ))?;
        let rows = st.query_map(p, |r| {
            let msg: String = r.get(4)?;
            let msg = serde_json::from_str(&msg).unwrap_or(Value::Null);
            let (id, ts_ms, unit_addr) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(Frame {
                id,
                ts_ms,
                unit_addr,
                pass_id: r.get(3)?,
                new_pass: false,
                probable_repeat_of: probable_repeat_of(&self.conn, id, ts_ms, unit_addr, &msg)?,
                msg,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pass_frames(&self, pass_id: i64) -> Result<Vec<Frame>> {
        self.frames_where("WHERE pass_id = ?1 ORDER BY ts_ms", params![pass_id])
    }

    pub fn recent_passes(&self, limit: i64) -> Result<Vec<Pass>> {
        self.passes_page(limit, 0)
    }

    /// Passes ordered by latest activity, newest first.
    pub fn passes_page(&self, limit: i64, offset: i64) -> Result<Vec<Pass>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {PASS_COLS} FROM passes WHERE {CORROBORATED} ORDER BY end_ms DESC, id DESC LIMIT ?1 OFFSET ?2"
        ))?;
        let rows = st.query_map(params![limit, offset], pass_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pass(&self, id: i64) -> Result<Option<Pass>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {PASS_COLS} FROM passes WHERE id = ?1"),
                params![id],
                pass_row,
            )
            .optional()?)
    }

    pub fn unit_passes(&self, unit: i64, limit: i64) -> Result<Vec<Pass>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {PASS_COLS} FROM passes WHERE unit_addr = ?1 ORDER BY end_ms DESC LIMIT ?2"
        ))?;
        let rows = st.query_map(params![unit, limit], pass_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn units(&self, limit: i64) -> Result<Vec<Unit>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT unit_addr, MIN(start_ms), MAX(end_ms), COUNT(*), SUM(frames),
                    (SELECT last_pressure FROM passes p2 WHERE p2.unit_addr = p.unit_addr ORDER BY end_ms DESC LIMIT 1)
             FROM passes p WHERE {CORROBORATED} GROUP BY unit_addr ORDER BY MAX(end_ms) DESC LIMIT ?1",
        ))?;
        let rows = st.query_map(params![limit], |r| {
            Ok(Unit {
                unit_addr: r.get(0)?,
                first_ms: r.get(1)?,
                last_ms: r.get(2)?,
                passes: r.get(3)?,
                frames: r.get(4)?,
                last_pressure: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Corroborated passes overlapping [from_ms, to_ms], oldest first.
    pub fn passes_between(&self, from_ms: i64, to_ms: i64) -> Result<Vec<Pass>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {PASS_COLS} FROM passes WHERE end_ms >= ?1 AND start_ms <= ?2 AND {CORROBORATED} ORDER BY start_ms, id"
        ))?;
        let rows = st.query_map(params![from_ms, to_ms], pass_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// [`Db::passes_between`], with the passes before and after it that belong to the same
    /// presence of a unit (gaps up to `gap_ms`): each presence is whole, so its start does not
    /// move with the window.
    pub fn whole_presences(&self, from_ms: i64, to_ms: i64, gap_ms: i64) -> Result<Vec<Pass>> {
        let mut out = self.passes_between(from_ms, to_ms)?;
        let mut units: std::collections::BTreeMap<i64, (i64, i64)> = Default::default();
        for p in &out {
            let u = units.entry(p.unit_addr).or_insert((p.start_ms, p.end_ms));
            *u = (u.0.min(p.start_ms), u.1.max(p.end_ms));
        }
        let mut before = self.conn.prepare_cached(&format!(
            "SELECT {PASS_COLS} FROM passes
             WHERE unit_addr = ?1 AND end_ms >= ?2 AND end_ms < ?3 AND {CORROBORATED}"
        ))?;
        let mut after = self.conn.prepare_cached(&format!(
            "SELECT {PASS_COLS} FROM passes
             WHERE unit_addr = ?1 AND end_ms > ?2 AND start_ms > ?2 AND start_ms <= ?3 AND {CORROBORATED}"
        ))?;
        for (unit, (mut start, mut end)) in units {
            let mut read_from = from_ms;
            while start - gap_ms < read_from {
                let n = out.len();
                for p in before.query_map(params![unit, start - gap_ms, read_from], pass_row)? {
                    out.push(p?);
                }
                read_from = start - gap_ms;
                start = out[n..].iter().map(|p| p.start_ms).fold(start, i64::min);
            }
            let mut read_to = to_ms;
            while end.saturating_add(gap_ms) > read_to {
                let n = out.len();
                for p in after.query_map(params![unit, read_to, end + gap_ms], pass_row)? {
                    out.push(p?);
                }
                read_to = end + gap_ms;
                end = out[n..].iter().map(|p| p.end_ms).fold(end, i64::max);
            }
        }
        out.sort_by_key(|p| (p.start_ms, p.id));
        Ok(out)
    }

    /// The newest DPU trains with a message since `from_ms`, newest first, and whether there are more
    /// of them than `limit`. It reads one day at a time, so a long time does not need much memory.
    pub fn dpu_trains(
        &self,
        from_ms: i64,
        now_ms: i64,
        gap_ms: i64,
        limit: usize,
    ) -> Result<(Vec<crate::dpu::Train>, bool)> {
        const DAY: i64 = 86_400_000;
        let mut out = Vec::new();
        let mut day = now_ms - DAY;
        // (the clock of a receiver can be ahead)
        let mut end = i64::MAX;
        loop {
            let start = day.max(from_ms);
            let rows = self.whole_dpu_between(start, end, gap_ms)?;
            let mut part = crate::dpu::group(&rows, gap_ms);
            part.retain(|t| t.end_ms >= start && t.end_ms <= end);
            part.sort_by_key(|t| std::cmp::Reverse((t.end_ms, t.id)));
            out.extend(part);
            if out.len() > limit {
                out.truncate(limit);
                return Ok((out, true));
            }
            if start == from_ms {
                return Ok((out, false));
            }
            (end, day) = (start - 1, start - DAY);
        }
    }

    /// DPU messages in [from_ms, to_ms], oldest first, with the earlier and later ones of the
    /// trains heard at its ends (gaps up to `gap_ms`): each train is whole.
    pub fn whole_dpu_between(&self, from_ms: i64, to_ms: i64, gap_ms: i64) -> Result<Vec<DpuRow>> {
        // a train can have messages before and after the range, and none in it
        let from_ms = from_ms - gap_ms;
        let mut out =
            self.dpu_where("WHERE ts_ms >= ?1 AND ts_ms <= ?2", params![from_ms, to_ms])?;
        type Train = (Option<String>, i64, String);
        let key = |r: &DpuRow| (r.station.clone(), r.freq_hz, r.train_key.clone());
        let mut first: std::collections::BTreeMap<Train, i64> = Default::default();
        for r in out.iter().take_while(|r| r.ts_ms - gap_ms < from_ms) {
            first.entry(key(r)).or_insert(r.ts_ms);
        }
        let mut last: std::collections::BTreeMap<Train, i64> = Default::default();
        let near = |r: &&DpuRow| r.ts_ms.saturating_add(gap_ms) > to_ms;
        for r in out.iter().rev().take_while(near) {
            last.entry(key(r)).or_insert(r.ts_ms);
        }
        for ((station, freq, key), mut end) in last {
            let mut read_to = to_ms;
            while end.saturating_add(gap_ms) > read_to {
                let rows = self.dpu_where(
                    "WHERE ts_ms > ?1 AND ts_ms <= ?2 AND station IS ?3 AND freq_hz = ?4 AND train_key = ?5",
                    params![read_to, end + gap_ms, station, freq, key],
                )?;
                read_to = end + gap_ms;
                end = rows.last().map_or(end, |r| r.ts_ms);
                out.extend(rows);
            }
        }
        for ((station, freq, key), mut start) in first {
            let mut read_from = from_ms;
            while start - gap_ms < read_from {
                let rows = self.dpu_where(
                    "WHERE ts_ms >= ?1 AND ts_ms < ?2 AND station IS ?3 AND freq_hz = ?4 AND train_key = ?5",
                    params![start - gap_ms, read_from, station, freq, key],
                )?;
                read_from = start - gap_ms;
                start = rows.first().map_or(start, |r| r.ts_ms);
                out.extend(rows);
            }
        }
        out.sort_by_key(|r| (r.ts_ms, r.id));
        Ok(out)
    }

    /// The frames of one unit in [from_ms, to_ms], oldest first, reduced to [`Point`]s.
    pub fn unit_points(&self, unit: i64, from_ms: i64, to_ms: i64) -> Result<Vec<Point>> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts_ms, kind, freq_offset_hz, rf_dbfs, bch_corrected, pressure, motion,
                    json_extract(msg, '$.raw'), repeater, freq_quality, id FROM frames
             WHERE unit_addr = ?1 AND ts_ms BETWEEN ?2 AND ?3 ORDER BY ts_ms, id",
        )?;
        let mut rows = st.query(params![unit, from_ms, to_ms])?;
        let (mut out, mut bad) = (Vec::new(), Vec::new());
        while let Some(r) = rows.next()? {
            // a frame with a field of the wrong type must not stop the train model: left out
            match point_row(r) {
                Ok(p) => out.push(p),
                Err(e) => bad.push((r.get::<_, i64>(10)?, e)),
            }
        }
        if let Some((id, e)) = bad.first() {
            log_bad_frames(unit, bad.len(), *id, e);
        }
        Ok(out)
    }

    /// The EOT messages of a unit in a time range, HOT commands to it left out: the time of the first
    /// and of the newest one, and whether the newest reports motion.
    pub fn eot_heard(&self, unit: i64, from: i64, to: i64) -> Result<Option<(i64, i64, bool)>> {
        let one = |order: &str| {
            self.conn
                .prepare_cached(&format!(
                    "SELECT ts_ms, motion FROM frames
                     WHERE unit_addr = ?1 AND ts_ms BETWEEN ?2 AND ?3 AND kind IS NOT 'hot'
                     ORDER BY ts_ms {order}, id {order} LIMIT 1"
                ))?
                .query_row(params![unit, from, to], |r| {
                    let motion = r.get::<_, Option<i64>>(1)?.unwrap_or(0) != 0;
                    Ok((r.get::<_, i64>(0)?, motion))
                })
                .optional()
        };
        let (Some((first, _)), Some((last, motion))) = (one("ASC")?, one("DESC")?) else {
            return Ok(None);
        };
        Ok(Some((first, last, motion)))
    }

    /// When an EOT unit stood still in a time range. Copies of a repeater count: they have the same
    /// data. A silence longer than `gap_ms` ends a standstill: the unit could have moved.
    pub fn still(&self, unit: i64, from: i64, to: i64, gap_ms: i64, min_ms: i64) -> Result<Still> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts_ms, motion FROM frames
             WHERE unit_addr = ?1 AND ts_ms BETWEEN ?2 AND ?3 AND kind IS NOT 'hot'
             ORDER BY ts_ms DESC, id DESC",
        )?;
        let mut rows = st.query(params![unit, from, to])?;
        let mut out = Still::default();
        // the run of frames without motion that the walk back in time is in: (first, last) time
        let mut run: Option<(i64, i64)> = None;
        let mut newest = true;
        loop {
            let row = rows.next()?;
            let f: Option<(i64, bool)> = match row {
                Some(r) => Some((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0) != 0)),
                None => None,
            };
            if let Some((ts, _)) = f {
                out.heard_ms.get_or_insert(ts);
            }
            if let (Some((first, last)), Some((ts, false))) = (run, f) {
                if first - ts <= gap_ms {
                    run = Some((ts, last));
                    continue;
                }
            }
            // the run ends here
            if let Some(r) = run.take() {
                if newest {
                    out.now = Some(r);
                } else if r.1 - r.0 >= min_ms {
                    out.before = Some(r);
                }
            }
            match f {
                None => break,
                Some(_) if out.before.is_some() => break,
                Some((ts, false)) => {
                    newest = newest && out.heard_ms == Some(ts);
                    run = Some((ts, ts));
                }
                Some(_) => newest = false,
            }
        }
        Ok(out)
    }

    /// Delete frames and passes that ended before `cutoff_ms`.
    pub fn prune(&mut self, cutoff_ms: i64) -> Result<Deleted> {
        let mut d = Deleted::default();
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare(
                "DELETE FROM frames WHERE pass_id IN (SELECT id FROM passes WHERE end_ms < ?1)
                 RETURNING kind",
            )?;
            let mut rows = st.query(params![cutoff_ms])?;
            while let Some(r) = rows.next()? {
                *d.frames.entry(r.get(0)?).or_default() += 1;
            }
        }
        d.passes = tx.execute("DELETE FROM passes WHERE end_ms < ?1", params![cutoff_ms])?;
        d.probes = tx.execute(
            "DELETE FROM probe_frames WHERE ts_ms < ?1",
            params![cutoff_ms],
        )? as i64;
        d.dpu = tx.execute(
            "DELETE FROM dpu_messages WHERE ts_ms < ?1",
            params![cutoff_ms],
        )? as i64;
        tx.execute(
            "DELETE FROM itc_bases WHERE last_ms < ?1",
            params![cutoff_ms],
        )?;
        tx.commit()?;
        Ok(d)
    }
}

/// The standstills of a rear device, see [`Db::still`]. Each is the (first, last) time.
#[derive(Debug, Default, PartialEq)]
pub struct Still {
    /// The newest EOT frame.
    pub heard_ms: Option<i64>,
    /// The one that the newest frame is in, however short.
    pub now: Option<(i64, i64)>,
    /// The latest one before that, of `min_ms` or longer.
    pub before: Option<(i64, i64)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(unit: i64, p: i64, motion: bool) -> Value {
        json!({"schema":1,"type":"eot","station":"test","eot":{"unit_addr":unit,"pressure_psig":p,"motion":motion}})
    }

    #[test]
    fn standstills_of_a_unit() {
        let min = 60_000;
        let still = |frames: &[(i64, bool)]| {
            let mut db = Db::open(":memory:", 120_000).unwrap();
            for (t, m) in frames {
                db.insert(t * min, msg(7, 80, *m)).unwrap();
            }
            let s = db.still(7, 0, 1_000 * min, 10 * min, 30 * min).unwrap();
            let m = |r: Option<(i64, i64)>| r.map(|r| (r.0 / min, r.1 / min));
            (s.heard_ms.map(|t| t / min), m(s.now), m(s.before))
        };
        let run = |a: i64, b: i64, m: bool| (a..=b).step_by(5).map(move |t| (t, m));
        assert_eq!(still(&[]), (None, None, None));
        // stands now, and stood long before that
        let mut f: Vec<_> = run(5, 45, false).chain([(50, true)]).collect();
        assert_eq!(still(&f), (Some(50), None, Some((5, 45))));
        f.extend(run(55, 65, false));
        assert_eq!(still(&f), (Some(65), Some((55, 65)), Some((5, 45))));
        // a silence ends a standstill; a short one is not kept
        let f: Vec<_> = run(5, 40, false).chain(run(60, 80, false)).collect();
        assert_eq!(still(&f), (Some(80), Some((60, 80)), Some((5, 40))));
        let f: Vec<_> = run(5, 25, false).chain([(30, true)]).collect();
        assert_eq!(still(&f), (Some(30), None, None));
    }

    #[test]
    fn passes_split_on_gap() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let a1 = db.insert(1_000, msg(7, 80, true)).unwrap();
        let a2 = db.insert(60_000, msg(7, 70, true)).unwrap();
        let b1 = db.insert(61_000, msg(9, 90, false)).unwrap();
        let a3 = db.insert(60_000 + 121_000, msg(7, 85, false)).unwrap();
        assert!(a1.new_pass && !a2.new_pass && b1.new_pass && a3.new_pass);
        assert_eq!(a1.pass_id, a2.pass_id);
        assert_ne!(a2.pass_id, a3.pass_id);
        let p = db.pass(a1.pass_id).unwrap().unwrap();
        assert_eq!(
            (
                p.frames,
                p.min_pressure,
                p.max_pressure,
                p.last_pressure,
                p.moving_frames
            ),
            (2, Some(70), Some(80), Some(70), 2)
        );
        assert_eq!(
            db.units(10)
                .unwrap()
                .iter()
                .map(|u| u.unit_addr)
                .collect::<Vec<_>>(),
            vec![7, 9]
        );
        let t = db.totals().unwrap();
        assert_eq!((t.frames, t.passes, t.units), (4, 3, 2));
        assert_eq!(db.pass_frames(a1.pass_id).unwrap().len(), 2);
        let page2: Vec<i64> = db.passes_page(2, 2).unwrap().iter().map(|p| p.id).collect();
        assert_eq!(page2, vec![a1.pass_id]);
        assert_eq!(db.prune(100_000).unwrap().passes, 2);
        assert_eq!(db.totals().unwrap().frames, 1);
    }

    /// Fields of the wrong type in stored messages: the train model leaves these frames out and
    /// goes on, and the other trains stay the same.
    #[test]
    fn bad_stored_messages_do_not_stop_the_train_model() {
        use crate::train_model::{rebuild_all, update, Update};
        const NOW: i64 = 1_800_000_000_000;
        let t0 = NOW - 600_000;
        let frame = |unit: i64, raw: Value| {
            let mut m = msg(unit, 80, true);
            m["freq_offset_hz"] = json!(-40.0);
            m["rf_dbfs"] = json!(-50.0);
            m["raw"] = raw;
            m
        };
        let build = |bad: bool| {
            let mut db = Db::open(":memory:", 120_000).unwrap();
            for i in 0..12 {
                db.insert(t0 + i * 10_000, frame(7, json!("01ab"))).unwrap();
                let d = json!({"type": "dpu", "freq_hz": 457_925_000, "raw": "01", "dpu": {"train_key": "55",
                    "addr": "0102", "role": "remote", "kind": "status", "status": {"brake_pipe_psi": 90.0}}});
                db.insert_dpu(t0 + i * 10_000, &d).unwrap();
            }
            if bad {
                for (i, raw) in [json!(12), json!(1.5), json!(true), json!({}), json!([1])]
                    .into_iter()
                    .enumerate()
                {
                    let i = i as i64;
                    db.insert(t0 + i * 10_000, frame(9, raw.clone())).unwrap();
                    let d = json!({"type": "dpu", "freq_hz": 457_950_000, "raw": raw, "freq_offset_hz": "x", "dpu": {"train_key": "66",
                        "addr": "0304", "role": "remote", "kind": "status", "status": raw}});
                    db.insert_dpu(t0 + i * 10_000, &d).unwrap();
                }
                // every other column that is read, with text that is no number
                for col in [
                    "freq_offset_hz",
                    "rf_dbfs",
                    "bch_corrected",
                    "pressure",
                    "motion",
                    "repeater",
                    "freq_quality",
                ] {
                    let f = db.insert(t0 + 60_000, frame(9, json!("01ab"))).unwrap();
                    db.conn
                        .execute(
                            &format!("UPDATE frames SET {col} = 'x' WHERE id = ?1"),
                            params![f.id],
                        )
                        .unwrap();
                }
                db.insert(t0 + 70_000, frame(9, json!("01ab"))).unwrap();
            }
            Mutex::new(db)
        };
        // the records without their ids; those of the bad messages apart
        let records = |db: &Mutex<Db>| {
            let mut all = db.lock().unwrap().train_records(0, 100).unwrap();
            for r in &mut all {
                r.as_object_mut().unwrap().remove("id");
            }
            all.retain(|r| r["unit_addr"] != 9 && !r["dpu"].to_string().contains("66"));
            all.sort_by_key(|r| r.to_string());
            for r in &mut all {
                r.as_object_mut().unwrap().remove("parts"); // row ids
            }
            all
        };
        let (good, bad) = (build(false), build(true));
        for db in [&good, &bad] {
            rebuild_all(db, NOW, 0, 120_000, &[], None).unwrap();
        }
        let want = records(&good);
        assert!(!want.is_empty());
        assert_eq!(records(&bad), want);
        for how in [Update::Fast, Update::Full] {
            update(&bad, how, NOW, 120_000, &[], None).unwrap();
            assert_eq!(records(&bad), want);
        }
        // the good frame of the same unit is still used (`{}` and `[1]` are read as text)
        let pts = bad.lock().unwrap().unit_points(9, 0, NOW).unwrap();
        assert_eq!(pts.len(), 3);
    }

    fn hot(unit: i64) -> Value {
        json!({"schema":1,"type":"hot","station":"test","hot":{"unit_addr":unit,"command":"status_request"}})
    }

    #[test]
    fn hot_joins_unit_pass_without_touching_eot_figures() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let e = db.insert(1_000, msg(7, 80, true)).unwrap();
        let h = db.insert(2_000, hot(7)).unwrap();
        assert_eq!((h.pass_id, h.new_pass), (e.pass_id, false));
        let p = db.pass(e.pass_id).unwrap().unwrap();
        assert_eq!(
            (p.frames, p.hot_frames, p.last_pressure, p.end_ms),
            (1, 1, Some(80), 2_000)
        );
        // HOT for an unheard unit opens a pass; a later EOT reply joins it
        let h2 = db.insert(3_000, hot(9)).unwrap();
        assert!(h2.new_pass);
        let e2 = db.insert(4_000, msg(9, 70, false)).unwrap();
        assert_eq!(e2.pass_id, h2.pass_id);
        let p = db.pass(h2.pass_id).unwrap().unwrap();
        assert_eq!((p.frames, p.hot_frames, p.min_pressure), (1, 1, Some(70)));
        let t = db.totals().unwrap();
        assert_eq!((t.frames, t.hot_frames), (2, 2));
    }

    #[test]
    fn single_corrected_frame_waits_for_corroboration() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let mut m = msg(51293, 112, false);
        m["bch_corrected"] = json!(1);
        db.insert(1_000, m.clone()).unwrap();
        assert!(db.recent_passes(10).unwrap().is_empty());
        assert_eq!(db.totals().unwrap().units, 0);
        // a second frame from the unit confirms it, corrected or not
        db.insert(2_000, m).unwrap();
        assert_eq!(db.recent_passes(10).unwrap().len(), 1);
        // a single clean frame counts at once
        let mut c = msg(7, 80, true);
        c["freq_offset_hz"] = json!(280.5);
        c["rf_dbfs"] = json!(-41.2);
        c["repeater"] = json!(true);
        c["freq_quality"] = json!(0.71);
        db.insert(3_000, c).unwrap();
        let p = db.recent_passes(10).unwrap();
        assert_eq!((p.len(), p[0].clean_frames), (2, 1));
        let pts = db.unit_points(7, 0, 10_000).unwrap();
        assert_eq!(
            (pts[0].freq_offset_hz, pts[0].rf_dbfs, pts[0].motion),
            (Some(280.5), Some(-41.2), true)
        );
        // the sender: as stored, unknown for a message without it
        assert_eq!(pts[0].repeater, Some(true));
        assert_eq!(pts[0].freq_quality, Some(0.71));
        assert_eq!(db.unit_points(51293, 0, 10_000).unwrap()[0].repeater, None);
        assert_eq!(db.passes_between(2_500, 3_500).unwrap().len(), 1);
    }

    /// Run the train analysis over frames exported from a hub (`/api/passes/{id}` JSON files in
    /// $FREDHUB_REPLAY): `scripts/cargo.sh test -p fredhub replay -- --ignored --nocapture`.
    /// $FREDHUB_REPLAY_DB keeps the database in that file.
    #[test]
    #[ignore]
    fn replay() {
        let Ok(dir) = std::env::var("FREDHUB_REPLAY") else {
            return;
        };
        let mut frames: Vec<(i64, Value)> = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let v: Value =
                serde_json::from_slice(&std::fs::read(e.unwrap().path()).unwrap()).unwrap();
            for f in v["frames"].as_array().unwrap() {
                frames.push((f["ts_ms"].as_i64().unwrap(), f["msg"].clone()));
            }
        }
        frames.sort_by_key(|f| f.0);
        let path = std::env::var("FREDHUB_REPLAY_DB").unwrap_or(":memory:".into());
        let mut db = Db::open(&path, 120_000).unwrap();
        for (ts, m) in frames {
            db.insert(ts, m).unwrap();
        }
        // one distance, or several with commas
        let d: Vec<f64> = std::env::var("FREDHUB_TRACK_DISTANCE_M")
            .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
            .unwrap_or_default();
        let passes = db.passes_between(0, i64::MAX).unwrap();
        for t in crate::trains::group(&passes, 15 * 60_000) {
            let pts = db.unit_points(t.unit_addr, t.start_ms, t.end_ms).unwrap();
            let a = crate::trains::analyse(&pts, t.kind, &d);
            println!(
                "{:>6} {:?} {} +{:>4} min  eot {:>4} hot {:>3} moving {:>4}  tx {:?}  speed {:?}",
                t.unit_addr,
                t.kind,
                chrono::DateTime::from_timestamp_millis(t.start_ms)
                    .unwrap()
                    .format("%H:%M"),
                (t.end_ms - t.start_ms) / 60_000,
                t.eot_frames,
                t.hot_frames,
                t.moving_frames,
                a.transmitters
                    .iter()
                    .map(|x| (x.via, x.offset_hz, x.bursts, x.frames_per_burst))
                    .collect::<Vec<_>>(),
                a.doppler()
                    .trial
                    .map(|s| (s.speed_mph, s.rms_hz, s.ratio))
                    .ok_or(a.doppler().json),
            );
        }
    }

    #[test]
    fn migrates_old_schema() {
        let dir = std::env::temp_dir().join(format!("fredhub-mig-{}.sqlite", std::process::id()));
        let path = dir.to_str().unwrap();
        {
            let c = Connection::open(path).unwrap();
            c.execute_batch(
                "CREATE TABLE passes (id INTEGER PRIMARY KEY, unit_addr INTEGER NOT NULL, station TEXT, start_ms INTEGER NOT NULL,
                   end_ms INTEGER NOT NULL, frames INTEGER NOT NULL, min_pressure INTEGER, max_pressure INTEGER, last_pressure INTEGER,
                   moving_frames INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE frames (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL, unit_addr INTEGER NOT NULL, pass_id INTEGER NOT NULL,
                   station TEXT, pressure INTEGER, motion INTEGER, level_dbfs REAL, msg TEXT NOT NULL);
                 INSERT INTO passes VALUES (1, 7, 's', 1, 1, 1, 80, 80, 80, 0);
                 INSERT INTO frames VALUES (1, 1, 7, 1, 's', 80, 0, -3, '{}');",
            )
            .unwrap();
        }
        let mut db = Db::open(path, 120_000).unwrap();
        assert_eq!(db.pass(1).unwrap().unwrap().hot_frames, 0);
        db.insert(2, hot(7)).unwrap();
        let t = db.totals().unwrap();
        assert_eq!((t.frames, t.hot_frames), (1, 1));
        drop(db);
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{path}{ext}"));
        }
    }

    #[test]
    fn itc_packets_two_retentions() {
        let mut db = Db::open(":memory:", 600_000).unwrap();
        let qstat = json!({"schema":1,"type":"itc_packet","channel_hz":220137500,"mode":"HR","link_type":1,"len":11,
            "payload":"4900014800020000","tail":"","fields":{"kind":"qstat","radios":{"v":[{"id":"490001","kind":"up_loco","offset":0},
            {"id":"480002","kind":"base","offset":3}],"c":"confirmed"}}});
        let uni = json!({"schema":1,"type":"itc_packet","channel_hz":220712500,"mode":"FR","link_type":0x70,"len":40,
            "payload":"00","fields":{"kind":"unicast","src":{"v":"480002","c":"probable"},"dst":{"v":"490001","c":"probable"},
            "loco":{"v":{"radio":"490001","railroad":"up","number":"1234","address":"l.up.up+1234"},"c":"confirmed"}}});
        let ws = json!({"schema":1,"type":"itc_packet","channel_hz":220712500,"mode":"FR","link_type":0x34,"len":16,
            "payload":"b5a98a7ba78203e57300","tail":"a1b2c3d4"});
        assert_eq!(itc_ids(&qstat), ["490001", "480002"]);
        assert_eq!(itc_ids(&uni), ["480002", "490001", "l.up.up+1234"]);
        db.insert_itc_packet(1_100, 1_000, &qstat).unwrap();
        db.insert_itc_packet(2_100, 2_000, &uni).unwrap();
        let changed = db.insert_itc_packet(2_200, 2_100, &ws).unwrap();
        db.insert_itc_packet(2_300, 2_200, &ws).unwrap();
        db.insert_itc_packet(3_100, 3_000, &qstat).unwrap();
        db.conn
            .execute(
                "INSERT INTO itc_wayside_changes (wiu, ts_ms, packet_id, link_type, status, devices, changed)
                 VALUES ('x', 2100, ?1, 52, '', '[]', '[]')",
                [changed],
            )
            .unwrap();
        assert_eq!(
            db.itc_type_counts().unwrap(),
            [(1, 2), (0x34, 2), (0x70, 1)]
        );
        // raw cut at 2.5 s: the first QSTAT and the wayside repeat go; the unicast and the
        // wayside change stay
        assert_eq!(db.prune_itc(0, 2_500).unwrap(), 2);
        assert_eq!(
            db.itc_type_counts().unwrap(),
            [(1, 1), (0x34, 1), (0x70, 1)]
        );
        assert_eq!(db.prune_itc(2_150, 0).unwrap(), 2);
        assert_eq!(db.itc_type_counts().unwrap(), [(1, 1)]);
        // the general prune leaves ITC packets alone (they have their own retention)
        db.prune(10_000).unwrap();
        assert_eq!(db.itc_type_counts().unwrap(), [(1, 1)]);
    }

    #[test]
    fn itc_beacons_update_one_row_per_base() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let m = |base: &str, rx: i64, util: i64| {
            json!({"schema":1,"type":"itc","itc":{"kind":"beacon","base_id":base,"lat":45.5,"lon":-100.25,
                   "channel":rx,"local_channel":113,"util_raw":util}})
        };
        db.insert_itc_beacon(1_000, &m("aa0001", 102, 5)).unwrap();
        db.insert_itc_beacon(1_500, &m("aa0002", 102, 5)).unwrap();
        let b = db.insert_itc_beacon(2_000, &m("aa0001", 113, 9)).unwrap();
        assert_eq!((b.first_ms, b.last_ms, b.beacons), (1_000, 2_000, 2));
        assert_eq!((b.channel, b.util_raw), (Some(113), Some(9)));
        // late arrival: counted, but the newer figures stay
        let mut old = m("aa0001", 102, 1);
        old["itc"]["lat"] = json!(44.0);
        let b = db.insert_itc_beacon(900, &old).unwrap();
        assert_eq!((b.first_ms, b.last_ms, b.beacons), (900, 2_000, 3));
        assert_eq!((b.channel, b.util_raw), (Some(113), Some(9)));
        assert_eq!((b.lat, b.lon), (45.5, -100.25));
        let all = db.itc_bases().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], b);
        db.prune(1_800).unwrap();
        assert_eq!(db.itc_bases().unwrap(), [b]);
    }

    #[test]
    fn made_up_bases_do_not_fill_the_table() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let m = |base: String| json!({"schema":1,"type":"itc","itc":{"kind":"beacon","base_id":base,"lat":45.5,"lon":-100.25,"channel":102}});
        for t in 1..=2 {
            db.insert_itc_beacon(t, &m("48f001".into())).unwrap();
        }
        db.conn.execute_batch("BEGIN").unwrap();
        for i in 0..MAX_ITC_BASES + 50 {
            db.insert_itc_beacon(10 + i, &m(format!("{i:06x}")))
                .unwrap();
        }
        db.conn.execute_batch("COMMIT").unwrap();
        let all = db.itc_bases().unwrap();
        assert_eq!(all.len() as i64, MAX_ITC_BASES);
        assert!(all.iter().any(|b| b.base_id == "48f001" && b.beacons == 2));
        let newest = format!("{:06x}", MAX_ITC_BASES + 49);
        assert!(all.iter().any(|b| b.base_id == newest));
    }

    /// The messages of a time range, with the whole trains at its ends: the same trains as from all
    /// messages, without a read of all of them.
    #[test]
    fn dpu_trains_of_a_time_range_are_whole() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let mut x = 1u64;
        let mut t = 0;
        for _ in 0..600 {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let r = (x >> 33) as i64;
            t += r % 700;
            let m = json!({"schema":1,"type":"dpu","freq_hz":457_925_000 + r / 7 % 2,
                "dpu":{"role":"lead","kind":"poll","addr":"0102","train_key":format!("{}", r / 50 % 3)}});
            db.insert_dpu(t, &m).unwrap();
        }
        let gap = 1_500;
        let trains = |rows: &[DpuRow], lo: i64, hi: i64| {
            let mut v: Vec<(i64, i64, usize)> = crate::dpu::group(rows, gap)
                .iter()
                .filter(|d| d.end_ms >= lo && d.start_ms <= hi)
                .map(|d| (d.start_ms, d.end_ms, d.messages))
                .collect();
            v.sort();
            v
        };
        let all = db.dpu_since(0).unwrap();
        let mut some = 0;
        for lo in (0..t).step_by(7_919) {
            for hi in [lo, lo + 900, lo + 20_000] {
                let part = db.whole_dpu_between(lo, hi, gap).unwrap();
                assert_eq!(trains(&part, lo, hi), trains(&all, lo, hi), "{lo} {hi}");
                some += usize::from(part.len() < all.len() / 2);
            }
        }
        assert!(some > 20, "most ranges read a small part only");
        // the list of trains, read in days (here: the times are 200 times as long)
        db.conn
            .execute("UPDATE dpu_messages SET ts_ms = ts_ms * 20000", [])
            .unwrap();
        let (all, t, gap) = (db.dpu_since(0).unwrap(), t * 20_000, gap * 20_000);
        for from in [0, t / 3, t - 1] {
            let mut want = crate::dpu::group(&all, gap);
            want.retain(|d| d.end_ms >= from);
            want.sort_by_key(|d| std::cmp::Reverse((d.end_ms, d.id)));
            let (got, more) = db.dpu_trains(from, t, gap, 10_000).unwrap();
            assert!(!more && !want.is_empty());
            assert_eq!(json!(got), json!(want), "{from}");
            let (few, more) = db.dpu_trains(from, t, gap, 3).unwrap();
            assert_eq!(
                (json!(few), more),
                (json!(want[..want.len().min(3)]), want.len() > 3)
            );
        }
    }

    #[test]
    fn dpu_messages_by_train() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let m = |freq: i64, key: &str, role: &str| {
            json!({"schema":1,"type":"dpu","station":"test","freq_hz":freq,
                   "dpu":{"role":role,"kind":"poll","addr":"0102","train_key":key,"seq":1}})
        };
        let a = db.insert_dpu(1_000, &m(452_925_000, "55", "lead")).unwrap();
        db.insert_dpu(1_500, &m(457_925_000, "55", "lead")).unwrap();
        db.insert_dpu(2_000, &m(452_925_000, "55", "remote"))
            .unwrap();
        db.insert_dpu(9_000, &m(452_925_000, "55", "lead")).unwrap();
        let t = db.dpu_train(a, 5_000).unwrap();
        let got: Vec<_> = t.iter().map(|r| (r.ts_ms, r.role.as_str())).collect();
        assert_eq!(got, [(1_000, "lead"), (2_000, "remote")]);
        assert!(db.dpu_train(99, 5_000).unwrap().is_empty());
        assert_eq!(db.dpu_since(1_500).unwrap().len(), 3);
        assert_eq!(db.totals().unwrap().dpu_messages, 4);
        db.prune(2_000).unwrap();
        assert_eq!(db.totals().unwrap().dpu_messages, 2);
    }

    #[test]
    fn probe_frames_are_kept_apart_from_passes() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let mut m = msg(7, 90, true);
        m["freq_offset_hz"] = json!(-12.5);
        db.insert(1_000, m).unwrap();
        let off: Option<f64> = db
            .conn
            .query_row("SELECT freq_offset_hz FROM frames", [], |r| r.get(0))
            .unwrap();
        assert_eq!(off, Some(-12.5));
        let p = json!({"schema":1,"type":"probe","station":"test","freq_hz":457925000,"probe_as":"eot",
                       "inverted":true,"freq_offset_hz":3.0,"level_dbfs":-20.0,"eot":{"unit_addr":4242}});
        db.insert_probe(2_000, &p).unwrap();
        let t = db.totals().unwrap();
        assert_eq!((t.frames, t.probe_frames, t.passes, t.units), (1, 1, 1, 1));
        let rows = db.probe_frames(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["eot"]["unit_addr"], 4242);
        assert_eq!(rows[0]["ts_ms"], 2_000);
        db.prune(3_000).unwrap();
        assert_eq!(db.totals().unwrap().probe_frames, 0);
    }
}
