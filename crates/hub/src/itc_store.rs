//! Compact storage of raw ITC packets (0.10.2): typed columns and blobs instead of the
//! message JSON. The parsed `fields` are rebuilt on read with the same parser fredd uses,
//! so a stored packet reads back as the `itc_packet` message fredd sent (without
//! `stream_offset_s`, which only means something inside one fredd run).

use crate::db::Db;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub const SCHEMA: &str = "
-- Every ITC packet with a good CRC from fredd. CNTL, QSTAT, ACK and wayside packets that did
-- not change a wayside's state are kept FREDHUB_ITC_RAW_DAYS, the rest FREDHUB_ITC_RETENTION_DAYS.
CREATE TABLE IF NOT EXISTS itc_packets (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    -- receive time minus ts_ms
    rx_delay_ms INTEGER,
    src INTEGER,
    -- ITC channel number (217.5875 MHz + n x 25 kHz), or Hz for a frequency off that grid
    channel INTEGER NOT NULL,
    -- 0 HR, 1 FR
    fr INTEGER NOT NULL,
    link_type INTEGER NOT NULL,
    len INTEGER NOT NULL,
    payload BLOB NOT NULL,
    tail BLOB,
    -- RS corrections per block (signed bytes)
    rs BLOB,
    sync_errors INTEGER,
    header_errors INTEGER,
    -- dB x 10 and Hz x 10
    level_d INTEGER,
    offset_d INTEGER
);
-- station and fredd name of the packets' sender
CREATE TABLE IF NOT EXISTS itc_sources (
    id INTEGER PRIMARY KEY,
    station TEXT,
    name TEXT,
    UNIQUE (station, name)
);
";

/// Created after [`migrate`] (an old table has other columns).
pub const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS itc_packets_type ON itc_packets(link_type, ts_ms);
";

/// Link types whose raw packets are kept only FREDHUB_ITC_RAW_DAYS (high volume; their content
/// lives on in sightings and visits).
pub const SHORT_TYPES: &str = "1, 3, 5";

/// `link_type` filter value for both wayside types (0x33 half rate, 0x34 full rate).
pub const ANY_WAYSIDE: i64 = -1;

const CH0: i64 = 217_587_500;

fn channel_of(hz: i64) -> i64 {
    if hz > CH0 && (hz - CH0) % 25_000 == 0 && (hz - CH0) / 25_000 < 100_000 {
        (hz - CH0) / 25_000
    } else {
        hz
    }
}

fn hz_of(channel: i64) -> i64 {
    if channel < 100_000 {
        CH0 + 25_000 * channel
    } else {
        channel
    }
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn tenths(v: Option<f64>) -> Option<i64> {
    v.map(|x| (x * 10.0).round() as i64)
}

/// The parsed fields of a packet, as fredd makes them.
pub fn parse_fields(link_type: i64, payload: &[u8]) -> Value {
    serde_json::to_value(fredhub_core::itc::link::parse(link_type as u8, payload))
        .unwrap_or(Value::Null)
}

/// One stored packet, as read back.
pub struct Raw {
    pub id: i64,
    pub ts_ms: i64,
    pub rx_delay_ms: Option<i64>,
    pub station: Option<String>,
    pub name: Option<String>,
    pub channel_hz: i64,
    pub fr: bool,
    pub link_type: i64,
    pub len: i64,
    pub payload: Vec<u8>,
    pub tail: Option<Vec<u8>>,
    pub rs: Option<Vec<u8>>,
    pub sync_errors: Option<i64>,
    pub header_errors: Option<i64>,
    pub level_d: Option<i64>,
    pub offset_d: Option<i64>,
}

pub const RAW_COLS: &str =
    "p.id, p.ts_ms, p.rx_delay_ms, s.station, s.name, p.channel, p.fr, p.link_type,
    p.len, p.payload, p.tail, p.rs, p.sync_errors, p.header_errors, p.level_d, p.offset_d";
pub const RAW_FROM: &str = "itc_packets p LEFT JOIN itc_sources s ON s.id = p.src";

pub fn raw_row(r: &rusqlite::Row) -> rusqlite::Result<Raw> {
    Ok(Raw {
        id: r.get(0)?,
        ts_ms: r.get(1)?,
        rx_delay_ms: r.get(2)?,
        station: r.get(3)?,
        name: r.get(4)?,
        channel_hz: hz_of(r.get(5)?),
        fr: r.get::<_, i64>(6)? != 0,
        link_type: r.get(7)?,
        len: r.get(8)?,
        payload: r.get(9)?,
        tail: r.get(10)?,
        rs: r.get(11)?,
        sync_errors: r.get(12)?,
        header_errors: r.get(13)?,
        level_d: r.get(14)?,
        offset_d: r.get(15)?,
    })
}

impl Raw {
    /// Payload and tail as the current decoder splits them. fredd before 0.11.0 kept the last 4
    /// body bytes of a type 0x07 packet apart as a tail; a length-10 0x07 has none (its payload
    /// is L-2 = 8 bytes), so the stored blobs are joined again here.
    pub fn body(&self) -> (Vec<u8>, &[u8]) {
        let tail = self.tail.as_deref().unwrap_or_default();
        if self.link_type == fredhub_core::itc::link::BASE_TIMING as i64
            && self.len == 10
            && self.payload.len() == 4
            && tail.len() == 4
        {
            return ([&self.payload[..], tail].concat(), &[]);
        }
        (self.payload.clone(), tail)
    }

    /// The `itc_packet` message, with `fields` parsed again from the payload.
    pub fn message(&self) -> Value {
        let rs: Vec<i64> = self
            .rs
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|&b| b as i8 as i64)
            .collect();
        let time = chrono::DateTime::from_timestamp_millis(self.ts_ms)
            .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        let (payload, tail) = self.body();
        json!({
            "schema": 1, "type": "itc_packet", "time": time,
            "station": self.station, "name": self.name, "channel_hz": self.channel_hz,
            "mode": if self.fr { "FR" } else { "HR" }, "link_type": self.link_type,
            "link_type_name": crate::itc::type_name(self.link_type), "len": self.len,
            "payload": hex(&payload), "tail": hex(tail),
            "rs": rs, "rs_corrected": rs.iter().map(|&c| c.max(0)).sum::<i64>(),
            "sync_errors": self.sync_errors, "header_errors": self.header_errors,
            "level_dbfs": self.level_d.map(|v| v as f64 / 10.0),
            "freq_offset_hz": self.offset_d.map(|v| v as f64 / 10.0),
            "fields": parse_fields(self.link_type, &payload),
            "id": self.id, "ts_ms": self.ts_ms,
            "rx_ms": self.rx_delay_ms.map(|d| self.ts_ms + d),
        })
    }
}

/// The id of a source (station, fredd name), made on first use.
fn source_id(conn: &Connection, station: Option<&str>, name: Option<&str>) -> Result<i64> {
    let find = || -> rusqlite::Result<Option<i64>> {
        conn.prepare_cached("SELECT id FROM itc_sources WHERE station IS ?1 AND name IS ?2")?
            .query_row(params![station, name], |r| r.get(0))
            .optional()
    };
    if let Some(id) = find()? {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO itc_sources (station, name) VALUES (?1, ?2)",
        params![station, name],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Store one packet message (with `id` given: keep that id, as the migration does).
pub fn insert(
    conn: &Connection,
    id: Option<i64>,
    rx_ms: i64,
    ts_ms: i64,
    msg: &Value,
) -> Result<i64> {
    let src = source_id(conn, msg["station"].as_str(), msg["name"].as_str())?;
    let payload = msg["payload"].as_str().and_then(unhex).unwrap_or_default();
    let tail = msg["tail"]
        .as_str()
        .and_then(unhex)
        .filter(|t| !t.is_empty());
    let rs: Option<Vec<u8>> = msg["rs"].as_array().map(|a| {
        a.iter()
            .map(|v| v.as_i64().unwrap_or(0).clamp(-128, 127) as i8 as u8)
            .collect()
    });
    conn.prepare_cached(
        "INSERT INTO itc_packets (id, ts_ms, rx_delay_ms, src, channel, fr, link_type, len, payload, tail, rs,
                                  sync_errors, header_errors, level_d, offset_d)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
    )?
    .execute(params![
        id,
        ts_ms,
        rx_ms - ts_ms,
        src,
        channel_of(msg["channel_hz"].as_i64().unwrap_or(0)),
        (msg["mode"] == "FR") as i64,
        msg["link_type"].as_i64(),
        msg["len"].as_i64(),
        payload,
        tail,
        rs,
        msg["sync_errors"].as_i64(),
        msg["header_errors"].as_i64(),
        tenths(msg["level_dbfs"].as_f64()),
        tenths(msg["freq_offset_hz"].as_f64()),
    ])?;
    Ok(conn.last_insert_rowid())
}

/// An id bound for a time: packets below it were sent before `ts_ms`, packets from it on at or
/// after (packets are stored in arrival order, so their times rise with the id, give or take the
/// few seconds fredd holds a packet).
pub fn id_at(conn: &Connection, ts_ms: i64) -> Result<i64> {
    if ts_ms <= 0 {
        return Ok(0);
    }
    // two subqueries: SQLite reads MIN and MAX from the key only one aggregate at a time
    // (`SELECT MIN(id), MAX(id)` scans the whole table: 70 ms at 0.9 M packets)
    let bounds: (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT (SELECT MIN(id) FROM itc_packets), (SELECT MAX(id) FROM itc_packets)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (Some(mut lo), Some(max)) = bounds else {
        return Ok(0);
    };
    let mut hi = max + 1;
    let mut st = conn
        .prepare_cached("SELECT id, ts_ms FROM itc_packets WHERE id >= ?1 ORDER BY id LIMIT 1")?;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let row: Option<(i64, i64)> = st
            .query_row([mid], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match row {
            Some((id, ts)) if ts < ts_ms => lo = id + 1,
            _ => hi = mid,
        }
    }
    Ok(lo)
}

/// Bytes of an ID as it appears in a payload: a radio ID (6 hex digits) as 3 bytes, a WIU
/// address (12 digits) as 5 bytes, anything else (addresses) as its text.
pub fn id_bytes(id: &str) -> Vec<u8> {
    if id.len() == 6 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return unhex(id).unwrap_or_default();
    }
    if id.len() == 12 && id.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(v) = id.parse::<u64>() {
            return v.to_be_bytes()[3..].to_vec();
        }
    }
    id.as_bytes().to_vec()
}

/// Was this database's packet table made by 0.10.0/0.10.1 (with the message JSON)?
fn has_column(conn: &Connection, table: &str, col: &str) -> Result<bool> {
    Ok(conn
        .prepare(&format!(
            "SELECT 1 FROM pragma_table_info('{table}') WHERE name = ?1"
        ))?
        .exists([col])?)
}

/// Bring the ITC tables of an older database to this version, in place: the packets of
/// 0.10.0/0.10.1 (message JSON) to the compact table (ids kept), and the sightings to their
/// condensed form (rebuilt by the model, see `itc::MODEL_VERSION`). Returns whether the
/// packets were converted (then the caller can VACUUM).
pub fn migrate(conn: &mut Connection) -> Result<bool> {
    if has_column(conn, "itc_sightings", "offset")? {
        conn.execute_batch("DROP TABLE itc_sightings;")?;
        conn.execute_batch(crate::itc::SCHEMA)?;
    }
    if !has_column(conn, "itc_packets", "msg")? {
        return Ok(false);
    }
    let t0 = std::time::Instant::now();
    let tx = conn.transaction()?;
    tx.execute_batch(
        "ALTER TABLE itc_packets RENAME TO itc_packets_v1;
         DROP INDEX IF EXISTS itc_packets_ts; DROP INDEX IF EXISTS itc_packets_type;",
    )?;
    tx.execute_batch(SCHEMA)?;
    let mut n = 0u64;
    {
        let mut st = tx.prepare("SELECT id, ts_ms, rx_ms, msg FROM itc_packets_v1 ORDER BY id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (id, ts, rx, msg): (i64, i64, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            if let Ok(v) = serde_json::from_str::<Value>(&msg) {
                insert(&tx, Some(id), rx, ts, &v)?;
                n += 1;
            }
        }
    }
    tx.execute_batch("DROP TABLE itc_packets_v1; DROP TABLE IF EXISTS itc_packet_ids;")?;
    tx.commit()?;
    eprintln!(
        "fredhub: ITC packets converted to the compact table: {n} in {:.1} s",
        t0.elapsed().as_secs_f64()
    );
    Ok(true)
}

impl Db {
    /// Store one `itc_packet` message without the model (tests that apply it later). Returns its id.
    #[cfg(test)]
    pub fn insert_itc_packet(&mut self, rx_ms: i64, ts_ms: i64, msg: &Value) -> Result<i64> {
        let id = insert(&self.conn, None, rx_ms, ts_ms, msg)?;
        crate::itc_stats::count_new(&self.conn, id, ts_ms, msg)?;
        Ok(id)
    }

    /// Stored ITC packets per link type, ascending type.
    pub fn itc_type_counts(&self) -> Result<Vec<(i64, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT link_type, COUNT(*) FROM itc_packets GROUP BY link_type ORDER BY link_type",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Delete raw ITC packets: CNTL, QSTAT, ACK, and wayside packets that changed no state,
    /// sent before `raw_cutoff_ms`; every packet sent before `cutoff_ms`. Returns how many.
    pub fn prune_itc(&mut self, cutoff_ms: i64, raw_cutoff_ms: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = tx.execute(
            &format!("DELETE FROM itc_packets WHERE link_type IN ({SHORT_TYPES}) AND ts_ms < ?1"),
            [raw_cutoff_ms],
        )?;
        n += tx.execute(
            "DELETE FROM itc_packets WHERE link_type IN (51, 52) AND ts_ms < ?1
             AND id NOT IN (SELECT packet_id FROM itc_wayside_changes WHERE packet_id IS NOT NULL)",
            [raw_cutoff_ms],
        )?;
        let cut = id_at(&tx, cutoff_ms)?;
        n += tx.execute("DELETE FROM itc_packets WHERE id < ?1", [cut])?;
        tx.commit()?;
        Ok(n)
    }

    /// Stored packets, newest first, paged by id (`before`): of one link type, after `since`,
    /// naming one ID (searched in the payload, then checked in the parsed fields). A search by
    /// ID without `since` looks at the last day before the newest packet.
    pub fn itc_packets(
        &self,
        link_type: Option<i64>,
        since: Option<i64>,
        id: Option<&str>,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Value>> {
        self.itc_packets_on(link_type, None, since, id, before, limit)
    }

    /// As [`Db::itc_packets`], on one channel (Hz) only when `channel_hz` is given.
    pub fn itc_packets_on(
        &self,
        link_type: Option<i64>,
        channel_hz: Option<i64>,
        since: Option<i64>,
        id: Option<&str>,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Value>> {
        let since = match (since, id) {
            (Some(s), _) => s,
            (None, Some(_)) => {
                let newest: Option<i64> = self
                    .conn
                    .query_row(
                        "SELECT ts_ms FROM itc_packets ORDER BY id DESC LIMIT 1",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                newest.map_or(0, |t| t - 86_400_000)
            }
            (None, None) => 0,
        };
        // with a link type the type index finds the rows; the id bound only helps without one
        let first = if link_type.is_some() && since == 0 {
            0
        } else {
            id_at(&self.conn, since)?
        };
        let pat = id.map(id_bytes);
        let mut st = self.conn.prepare(&format!(
            "SELECT {RAW_COLS} FROM {RAW_FROM}
             WHERE (?1 IS NULL OR p.link_type = ?1 OR (?1 = -1 AND p.link_type IN (51, 52))) AND p.ts_ms >= ?2 AND p.id >= ?3 AND p.id < ?4
               AND (?5 IS NULL OR instr(p.payload, ?5) > 0)
               AND (?6 IS NULL OR p.channel = ?6)
             ORDER BY p.id DESC"
        ))?;
        let mut rows = st.query(params![
            link_type,
            since,
            first,
            before.unwrap_or(i64::MAX),
            pat,
            channel_hz.map(channel_of)
        ])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let m = raw_row(r)?.message();
            if let Some(id) = id {
                if !crate::db::itc_ids(&m).iter().any(|x| x == id) {
                    continue;
                }
            }
            out.push(m);
            if out.len() as i64 >= limit {
                break;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_read_back_as_sent() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let fields = parse_fields(5, &unhex("48aa01fd00040000c100000049aaaa04").unwrap());
        let msg = json!({"schema":1,"type":"itc_packet","time":"2026-12-10T23:17:55.479Z","station":"my-station",
            "name":"itc","channel_hz":220712500,"mode":"FR","link_type":5,"link_type_name":"cntl","len":18,
            "payload":"48aa01fd00040000c100000049aaaa04","tail":"","rs":[0,-1],"rs_corrected":0,"sync_errors":2,
            "header_errors":1,"level_dbfs":-42.3,"freq_offset_hz":-54.1,"fields":fields});
        let ts = 1_796_944_675_479;
        let id = db.insert_itc_packet(ts + 30, ts, &msg).unwrap();
        let mut back = db
            .itc_packets(None, None, Some("49aaaa"), None, 10)
            .unwrap();
        assert_eq!(back.len(), 1);
        let b = back[0].as_object_mut().unwrap();
        assert_eq!(b.remove("id"), Some(json!(id)));
        assert_eq!(b.remove("ts_ms"), Some(json!(ts)));
        assert_eq!(b.remove("rx_ms"), Some(json!(ts + 30)));
        assert_eq!(Value::Object(b.clone()), msg);
        // the ID is searched in the payload, then checked in the fields
        assert!(db
            .itc_packets(None, None, Some("aaaa04"), None, 10)
            .unwrap()
            .is_empty());
        assert!(db
            .itc_packets(Some(1), None, None, None, 10)
            .unwrap()
            .is_empty());
        assert_eq!(id_bytes("780299901203"), 780299901203u64.to_be_bytes()[3..]);
        // an off-grid frequency keeps its Hz
        assert_eq!(hz_of(channel_of(220_700_000)), 220_700_000);
        assert_eq!(channel_of(220_712_500), 125);
    }

    /// fredd before 0.11.0 split a 0x07 body into a 4-byte payload and a 4-byte tail; the stored
    /// blobs read back as one 8-byte payload with the base timing fields.
    #[test]
    fn stored_base_timing_packets_are_parsed_again() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let old = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":10,
            "payload":"480ff1b7","tail":"00077100","rs":[3]});
        let new = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":10,
            "payload":"480ff1b800057100","tail":"","rs":[0]});
        let odd = json!({"channel_hz":220412500,"mode":"FR","link_type":7,"len":14,
            "payload":"480ff1b80005710011","tail":"aabbccdd","rs":[0, 0]});
        for (t, m) in [(1, &old), (2, &new), (3, &odd)] {
            db.insert_itc_packet(t, t, m).unwrap();
        }
        let back = db.itc_packets(Some(7), None, None, None, 10).unwrap();
        let f = |i: usize| &back[i]["fields"];
        // newest first
        assert_eq!(f(2)["kind"], "base_timing");
        assert_eq!(back[2]["payload"], "480ff1b700077100");
        assert_eq!(back[2]["tail"], "");
        assert_eq!(
            (f(2)["seq"]["v"].as_i64(), f(2)["offset_ms"]["v"].as_i64()),
            (Some(0xb7), Some(28))
        );
        assert_eq!(f(2)["base_id"]["v"], "480ff1");
        assert_eq!(f(1)["seq"]["v"].as_i64(), Some(0xb8));
        assert_eq!(f(1)["local_channel"]["v"].as_i64(), Some(113));
        // other lengths stay raw
        assert_eq!(f(0)["kind"], "raw");
        assert_eq!(back[0]["tail"], "aabbccdd");
        assert_eq!(back[0]["link_type_name"], "base_timing");
    }

    #[test]
    fn id_at_splits_the_packets_at_a_time() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        assert_eq!(id_at(&db.conn, 5).unwrap(), 0);
        let m = json!({"channel_hz":220712500,"mode":"HR","link_type":2,"len":3,"payload":"00"});
        for t in [10, 20, 20, 30, 40] {
            db.insert_itc_packet(t, t, &m).unwrap();
        }
        db.conn
            .execute("DELETE FROM itc_packets WHERE id = 2", [])
            .unwrap();
        let count =
            |sql: &str, v: i64| -> i64 { db.conn.query_row(sql, [v], |r| r.get(0)).unwrap() };
        for t in [0, 10, 15, 20, 25, 40, 41] {
            let b = id_at(&db.conn, t).unwrap();
            assert_eq!(
                count("SELECT COUNT(*) FROM itc_packets WHERE id >= ?1", b),
                count("SELECT COUNT(*) FROM itc_packets WHERE ts_ms >= ?1", t),
                "t {t}"
            );
        }
    }

    #[test]
    fn a_0_10_1_database_is_converted_in_place() {
        let path =
            std::env::temp_dir().join(format!("fredhub-itc-0101-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let c = Connection::open(&path).unwrap();
            // the 0.10.1 tables that change
            c.execute_batch(
                "CREATE TABLE itc_packets (id INTEGER PRIMARY KEY, ts_ms INTEGER NOT NULL, rx_ms INTEGER NOT NULL,
                   station TEXT, name TEXT, channel_hz INTEGER NOT NULL, mode TEXT NOT NULL, link_type INTEGER NOT NULL,
                   len INTEGER NOT NULL, payload TEXT NOT NULL, tail TEXT, level_dbfs REAL, freq_offset_hz REAL, msg TEXT NOT NULL);
                 CREATE INDEX itc_packets_ts ON itc_packets(ts_ms);
                 CREATE INDEX itc_packets_type ON itc_packets(link_type, ts_ms);
                 CREATE TABLE itc_packet_ids (packet_id INTEGER NOT NULL, id TEXT NOT NULL, ts_ms INTEGER NOT NULL);
                 CREATE TABLE itc_sightings (ts_ms INTEGER NOT NULL, radio_id TEXT NOT NULL, base_id TEXT,
                   channel_hz INTEGER NOT NULL, link_type INTEGER NOT NULL, offset INTEGER, packet_id INTEGER NOT NULL);
                 CREATE INDEX itc_sightings_ts ON itc_sightings(ts_ms);",
            )
            .unwrap();
            c.execute_batch(crate::itc::SCHEMA).unwrap();
            c.execute_batch(
                "INSERT INTO itc_model VALUES ('version', 1), ('cursor', 9);
                 INSERT INTO itc_locos (radio_id, railroad, number, address, first_ms, last_ms, packets, source)
                   VALUES ('49aaaa', 'xx', '100', 'l.xx.xx+100', 1, 2, 3, 'import');
                 INSERT INTO itc_sightings VALUES (1, '49aaaa', '48aa01', 220712500, 5, 12, 9);",
            )
            .unwrap();
            let msg = json!({"schema":1,"type":"itc_packet","time":"2026-12-10T23:17:55.479Z","channel_hz":220712500,
                "mode":"FR","link_type":5,"len":18,"payload":"48aa01fd00040000c100000049aaaa04","tail":"","rs":[0,0]});
            c.execute(
                "INSERT INTO itc_packets (id, ts_ms, rx_ms, channel_hz, mode, link_type, len, payload, msg)
                 VALUES (9, 1000, 1100, 220712500, 'FR', 5, 18, '', ?1)",
                [msg.to_string()],
            )
            .unwrap();
        }
        let mut db = Db::open(path.to_str().unwrap(), 120_000).unwrap();
        assert!(!has_column(&db.conn, "itc_packets", "msg").unwrap());
        assert!(!has_column(&db.conn, "itc_sightings", "offset").unwrap());
        let gone: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('itc_packet_ids', 'itc_packets_v1', 'itc_packets_ts')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(gone, 0);
        // the imported locomotive is kept; the model starts again from the stored packets
        assert_eq!(
            db.itc_binding_at("49aaaa", 5).unwrap().unwrap().source,
            "import"
        );
        assert_eq!(db.itc_model_prepare().unwrap(), 0);
        let p = db.itc_packets(None, Some(0), None, None, 10).unwrap();
        assert_eq!(
            (p.len(), p[0]["id"].as_i64(), p[0]["rx_ms"].as_i64()),
            (1, Some(9), Some(1100))
        );
        assert_eq!(db.itc_model_catch_up(0, 10, 600_000).unwrap(), (9, 1));
        let v = db.itc_visits(Some("49aaaa"), None, None, 1, 10).unwrap();
        assert_eq!(v[0]["loco"]["number"], "100");
        drop(db);
        let _ = std::fs::remove_file(&path);
    }
}
