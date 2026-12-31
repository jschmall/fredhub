//! ITC data model, built from the stored `itc_packets`: locomotives (radio ID -> road number,
//! each binding with its time range), sightings of radios, visits (sightings grouped by a gap)
//! with the base handover in each, and waysides with their latest state and a history of
//! state changes.
//!
//! Every packet is applied once, in id order. A cursor in `itc_model` remembers the last one,
//! so a new version of the model (or a database from 0.10.0) catches up from the stored packets
//! at start-up; live packets are applied as they arrive once it has caught up.

use crate::db::Db;
use anyhow::Result;
use fredhub_core::itc::link::{self, detect_layout, Layout};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};

pub mod inferred;

/// Bump to rebuild the derived tables (sightings, visits, wayside state and history) from the
/// stored packets. What is older than those stays (see [`Db::itc_model_prepare`]), as do locomotive
/// bindings, known bases and wayside registry rows.
pub const MODEL_VERSION: i64 = 6;

/// A wayside repeats its status every 4 s for 120 s after a change (then about every 15 min):
/// the transmissions of the new state within this time of its first packet are counted
/// (`burst_n`, `burst_ms` of `itc_wayside_changes`), so the train model can tell a change heard
/// as it happened from one first heard in a later keepalive.
pub const BURST_MS: i64 = 130_000;

/// A number that a radio gave before, and gives again within this time, is the same binding: two
/// locomotives with one radio ID take turns for as long as both are near.
const RETURN_MS: i64 = 12 * 3_600_000;

pub const SCHEMA: &str = "
-- Locomotive radio ID -> road number. One row per binding: a radio that is heard with a new
-- number (or a number on a new radio) gets a new row; old rows keep their time range. The ranges
-- of a radio that gives two numbers at the same time overlap. Older versions gave such
-- a radio a row for each change: `bindings_of` reads them together.
CREATE TABLE IF NOT EXISTS itc_locos (
    id INTEGER PRIMARY KEY,
    radio_id TEXT NOT NULL,
    railroad TEXT NOT NULL,
    number TEXT NOT NULL,
    address TEXT NOT NULL,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL,
    packets INTEGER NOT NULL,
    source TEXT NOT NULL
);
-- Base stations, learned from beacons, base timing and CNTL packets (which only a base sends).
-- `n` stops at 2, which makes it known: one damaged packet that passes the CRC teaches nothing.
CREATE TABLE IF NOT EXISTS itc_known_bases (
    radio_id TEXT PRIMARY KEY,
    n INTEGER NOT NULL
) WITHOUT ROWID;
-- Every radio (not a base) named by a QSTAT, ACK, ACQ, CNTL or unicast packet. A run of
-- sightings of one radio by one base, link type and channel, no more than SIGHTING_MERGE_MS
-- apart, is one row with its count.
CREATE TABLE IF NOT EXISTS itc_sightings (
    radio_id TEXT NOT NULL,
    base_id TEXT,
    channel_hz INTEGER NOT NULL,
    link_type INTEGER NOT NULL,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL,
    n INTEGER NOT NULL,
    packet_id INTEGER NOT NULL
);
-- Locomotive presence: sightings no more than the visit gap apart.
CREATE TABLE IF NOT EXISTS itc_visits (
    id INTEGER PRIMARY KEY,
    radio_id TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    sightings INTEGER NOT NULL,
    base_id TEXT,
    cand_base TEXT,
    cand_n INTEGER NOT NULL DEFAULT 0,
    cand_ms INTEGER
);
-- The serving base during a visit, in order: the base handover.
CREATE TABLE IF NOT EXISTS itc_visit_bases (
    visit_id INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    base_id TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    sightings INTEGER NOT NULL,
    via INTEGER NOT NULL,
    PRIMARY KEY (visit_id, seq)
);
-- The same for the radios that nothing shows to be locomotives (yet): waysides, and locomotives with
-- an unknown prefix that did not give an address. Pages and routes read them only for a radio ID that
-- suggests a road number (`itc/inferred.rs`). When such a
-- radio turns out to be a locomotive, its rows move to `itc_visits` (`prove_loco`).
CREATE TABLE IF NOT EXISTS itc_radio_visits (
    id INTEGER PRIMARY KEY,
    radio_id TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    sightings INTEGER NOT NULL,
    base_id TEXT,
    cand_base TEXT,
    cand_n INTEGER NOT NULL DEFAULT 0,
    cand_ms INTEGER
);
CREATE TABLE IF NOT EXISTS itc_radio_visit_bases (
    visit_id INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    base_id TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    sightings INTEGER NOT NULL,
    via INTEGER NOT NULL,
    PRIMARY KEY (visit_id, seq)
);
-- Radios that gave a locomotive address without a readable number (cut off, for example).
CREATE TABLE IF NOT EXISTS itc_loco_radios (radio_id TEXT PRIMARY KEY) WITHOUT ROWID;
-- Waysides by WIU address. Name, subdivision, milepost, position and a layout override come from
-- an import (`--import-waysides`); the state from the packets.
CREATE TABLE IF NOT EXISTS itc_waysides (
    wiu TEXT PRIMARY KEY,
    railroad INTEGER,
    line INTEGER,
    grp INTEGER,
    ss INTEGER,
    subdivision TEXT,
    name TEXT,
    milepost REAL,
    lat REAL,
    lon REAL,
    first_ms INTEGER,
    last_ms INTEGER,
    messages INTEGER NOT NULL DEFAULT 0,
    link_type INTEGER,
    status TEXT,
    devices TEXT,
    layout_c TEXT,
    since_ms INTEGER,
    changes INTEGER NOT NULL DEFAULT 0,
    position_source TEXT,
    position_confidence TEXT,
    position_error_m REAL,
    imported_ms INTEGER,
    layout TEXT,
    layout_override TEXT,
    layout_override_c TEXT,
    -- 'inferred': an approximate milepost (~ in the import)
    milepost_c TEXT
);
-- Every change of a wayside's device status (the first state heard too).
CREATE TABLE IF NOT EXISTS itc_wayside_changes (
    id INTEGER PRIMARY KEY,
    wiu TEXT NOT NULL,
    ts_ms INTEGER NOT NULL,
    packet_id INTEGER,
    link_type INTEGER NOT NULL,
    status TEXT NOT NULL,
    devices TEXT NOT NULL,
    changed TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS itc_model (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
";

/// Created after the migrations (old tables have other columns).
pub const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS itc_locos_radio ON itc_locos(radio_id, last_ms);
CREATE INDEX IF NOT EXISTS itc_locos_number ON itc_locos(railroad, number);
CREATE INDEX IF NOT EXISTS itc_visits_radio ON itc_visits(radio_id, end_ms);
CREATE INDEX IF NOT EXISTS itc_visits_end ON itc_visits(end_ms);
CREATE INDEX IF NOT EXISTS itc_radio_visits_radio ON itc_radio_visits(radio_id, end_ms);
CREATE INDEX IF NOT EXISTS itc_radio_visits_end ON itc_radio_visits(end_ms);
CREATE INDEX IF NOT EXISTS itc_wayside_changes_wiu ON itc_wayside_changes(wiu, ts_ms);
CREATE INDEX IF NOT EXISTS itc_wayside_changes_ts ON itc_wayside_changes(ts_ms);
CREATE INDEX IF NOT EXISTS itc_sightings_radio ON itc_sightings(radio_id, last_ms);
";

/// Sightings of one radio by one base, link type and channel this close together are one row.
const SIGHTING_MERGE_MS: i64 = 300_000;

/// Weak sightings (CNTL, QSTAT) from another base in a row that move the serving base. ACQ,
/// ACK and unicast packets (registration traffic) move it at once.
const HANDOVER_WEAK: i64 = 3;

fn is_strong(link_type: i64) -> bool {
    matches!(link_type, 0x03 | 0x04 | 0x70)
}

/// Whether a radio is a base station: one heard twice in packets only a base sends, or one
/// with the known base prefix.
pub fn known_base(c: &Connection, id: &str) -> Result<bool> {
    if id.len() != 6 {
        return Ok(false);
    }
    Ok(id.starts_with("48")
        || c.prepare_cached("SELECT 1 FROM itc_known_bases WHERE radio_id = ?1 AND n >= 2")?
            .exists([id])?)
}

/// The base that sent this packet, if it is of a kind that only a base sends.
fn sending_base(f: &Value) -> Option<&str> {
    let id = match f["kind"].as_str()? {
        "beacon" | "base_timing" => &f["base_id"]["v"],
        // only with the slot fields: the whole packet agreed with the layout
        "cntl" if f["grants"].is_object() => &f["radios"]["v"][0]["id"],
        _ => return None,
    };
    id.as_str().filter(|id| id.len() == 6 && *id != "000000")
}

/// Radio prefixes of locomotives (49 UP, 83 Amtrak, see docs/technical/itc.md).
fn is_loco_prefix(id: &str) -> bool {
    id.len() == 6 && (id.starts_with("49") || id.starts_with("83"))
}

/// Whether a radio is a locomotive: by its prefix, by a road number, or by an address of its own
/// that starts with `l.`.
fn known_loco(c: &Connection, id: &str) -> Result<bool> {
    Ok(is_loco_prefix(id)
        || c.prepare_cached(
            "SELECT 1 FROM itc_locos WHERE radio_id = ?1
             UNION ALL SELECT 1 FROM itc_loco_radios WHERE radio_id = ?1",
        )?
        .exists([id])?)
}

/// The radio of the one end of a unicast whose own address is a locomotive's (`l.`), also when
/// the number is cut off or not readable. Only when the message is not relayed: the network
/// header names the same two radios as the packet.
fn loco_by_address(f: &Value) -> Option<&str> {
    let (src, dst) = (f["src"]["v"].as_str()?, f["dst"]["v"].as_str()?);
    let net = &f["network"];
    if net["src"]["v"] != src || net["dst"]["v"] != dst {
        return None;
    }
    let form = &net["form"];
    let is_loco = |k: &str| form[k]["v"].as_str().is_some_and(|a| a.starts_with("l."));
    let id = match form["form"].as_str()? {
        "handshake" if form["radio"]["v"] == src && is_loco("address") => src,
        "addressed" => match (is_loco("src"), is_loco("dst")) {
            (true, false) => src,
            (false, true) => dst,
            _ => return None,
        },
        _ => return None,
    };
    (id.len() == 6).then_some(id)
}

/// `radio` is a locomotive. When that was not known before, the visits it made until now move to the
/// locomotive visits. Returns the last of them: (id, end).
fn prove_loco(tx: &Connection, radio: &str) -> Result<Option<(i64, i64)>> {
    if known_loco(tx, radio)? {
        return Ok(None);
    }
    let old: Vec<(i64, i64, i64)> = tx
        .prepare_cached(
            "SELECT id, start_ms, end_ms FROM itc_radio_visits WHERE radio_id = ?1 ORDER BY start_ms, id",
        )?
        .query_map([radio], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut last = None;
    for (id, _, end) in &old {
        tx.prepare_cached(&format!(
            "INSERT INTO itc_visits (id, radio_id, start_ms, end_ms, sightings, base_id, cand_base, cand_n, cand_ms)
             SELECT {NEXT_VISIT_ID}, radio_id, start_ms, end_ms, sightings, base_id, cand_base, cand_n, cand_ms
             FROM itc_radio_visits WHERE id = ?1"
        ))?
        .execute([id])?;
        let new = tx.last_insert_rowid();
        tx.prepare_cached(
            "INSERT INTO itc_visit_bases (visit_id, seq, base_id, start_ms, end_ms, sightings, via)
             SELECT ?2, seq, base_id, start_ms, end_ms, sightings, via FROM itc_radio_visit_bases WHERE visit_id = ?1",
        )?
        .execute([*id, new])?;
        tx.prepare_cached("DELETE FROM itc_radio_visit_bases WHERE visit_id = ?1")?
            .execute([id])?;
        tx.prepare_cached("DELETE FROM itc_radio_visits WHERE id = ?1")?
            .execute([id])?;
        last = Some((new, *end));
    }
    // the train records of the last day are made again all the time, older ones at the next start
    let day_ago = chrono::Utc::now().timestamp_millis() - crate::train_model::FULL_WINDOW_MS;
    if let Some((_, start, _)) = old.first().filter(|v| v.1 < day_ago) {
        crate::train_model::rebuild_later(tx, *start)?;
    }
    Ok(last)
}

/// A locomotive binding.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LocoBinding {
    pub id: i64,
    pub radio_id: String,
    pub railroad: String,
    pub number: String,
    pub address: String,
    pub first_ms: i64,
    pub last_ms: i64,
    pub packets: i64,
    pub source: String,
}

fn binding_row(r: &rusqlite::Row) -> rusqlite::Result<LocoBinding> {
    Ok(LocoBinding {
        id: r.get(0)?,
        radio_id: r.get(1)?,
        railroad: r.get(2)?,
        number: r.get(3)?,
        address: r.get(4)?,
        first_ms: r.get(5)?,
        last_ms: r.get(6)?,
        packets: r.get(7)?,
        source: r.get(8)?,
    })
}
const BIND_COLS: &str =
    "id, radio_id, railroad, number, address, first_ms, last_ms, packets, source";

/// The bindings of a radio, oldest first. Rows with the same number and no more than `RETURN_MS`
/// between them are one binding.
fn bindings_of(c: &Connection, radio: &str) -> Result<Vec<LocoBinding>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {BIND_COLS} FROM itc_locos WHERE radio_id = ?1 ORDER BY first_ms, id"
    ))?;
    let mut out: Vec<LocoBinding> = Vec::new();
    for b in st.query_map([radio], binding_row)? {
        let b = b?;
        let before = out
            .iter_mut()
            .rev()
            .find(|x| x.railroad == b.railroad && x.number == b.number)
            .filter(|x| b.first_ms - x.last_ms <= RETURN_MS);
        let Some(x) = before else {
            out.push(b);
            continue;
        };
        x.last_ms = x.last_ms.max(b.last_ms);
        x.packets += b.packets;
        for s in b.source.split(',') {
            if !x.source.split(',').any(|y| y == s) {
                x.source = format!("{},{s}", x.source);
            }
        }
    }
    Ok(out)
}

/// The binding of `radio` from `start` to `end`: the latest that was heard in that time, else the
/// latest from before it, else the first. When the radio gave two numbers at the same time, it is
/// the one that started first, so that the name does not change with each message.
pub fn binding_in(
    c: &Connection,
    radio: &str,
    start: i64,
    end: i64,
) -> Result<Option<LocoBinding>> {
    let mut all = bindings_of(c, radio)?;
    let latest = all
        .iter()
        .rposition(|b| b.first_ms <= end && b.last_ms >= start)
        .or_else(|| all.iter().rposition(|b| b.first_ms <= start));
    let Some(mut at) = latest else {
        return Ok((!all.is_empty()).then(|| all.swap_remove(0)));
    };
    for i in (0..at).rev() {
        let (b, cur) = (&all[i], &all[at]);
        if b.last_ms > cur.first_ms && b.last_ms >= cur.last_ms.min(end) - RETURN_MS {
            at = i;
        }
    }
    Ok(Some(all.swap_remove(at)))
}

/// What a binding call did (for logs and tests).
#[derive(Debug, PartialEq, Eq)]
pub enum Bind {
    New,
    Extended,
    /// The radio had another number before: a new row, the old one is kept.
    Changed {
        was: String,
    },
}

#[allow(clippy::too_many_arguments)]
/// Record that `radio` is `railroad number` at `ts_ms` (or over `first..last` for an import).
pub fn bind_loco(
    tx: &Connection,
    radio: &str,
    railroad: &str,
    number: &str,
    first_ms: i64,
    last_ms: i64,
    packets: i64,
    source: &str,
) -> Result<Bind> {
    prove_loco(tx, radio)?;
    let address = format!("l.{railroad}.{railroad}+{number}");
    // the binding in force at that time: the latest that started before it, else the first
    let cur: Option<LocoBinding> = tx
        .query_row(
            &format!(
                "SELECT {BIND_COLS} FROM itc_locos WHERE radio_id = ?1 AND first_ms <= ?2
                 ORDER BY first_ms DESC LIMIT 1"
            ),
            params![radio, last_ms],
            binding_row,
        )
        .optional()?;
    // the same number: in force, or given again soon after another one
    let same: Option<LocoBinding> = match &cur {
        Some(b) if b.railroad == railroad && b.number == number => cur.clone(),
        Some(_) => tx
            .prepare_cached(&format!(
                "SELECT {BIND_COLS} FROM itc_locos WHERE radio_id = ?1 AND railroad = ?2 AND number = ?3
                 AND first_ms <= ?4 AND last_ms >= ?5 ORDER BY first_ms DESC LIMIT 1"
            ))?
            .query_row(
                params![radio, railroad, number, last_ms, first_ms - RETURN_MS],
                binding_row,
            )
            .optional()?,
        None => None,
    };
    if let Some(b) = same {
        let src = if b.source.split(',').any(|s| s == source) {
            b.source.clone()
        } else {
            format!("{},{source}", b.source)
        };
        tx.execute(
            "UPDATE itc_locos SET first_ms = MIN(first_ms, ?2), last_ms = MAX(last_ms, ?3),
                 packets = packets + ?4, source = ?5 WHERE id = ?1",
            params![b.id, first_ms, last_ms, packets, src],
        )?;
        return Ok(Bind::Extended);
    }
    tx.execute(
        "INSERT INTO itc_locos (radio_id, railroad, number, address, first_ms, last_ms, packets, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![radio, railroad, number, address, first_ms, last_ms, packets, source],
    )?;
    // numbers are reused over the years and radios move: say so, never overwrite
    let other: Option<String> = tx
        .query_row(
            "SELECT radio_id FROM itc_locos WHERE railroad = ?1 AND number = ?2 AND radio_id != ?3
             ORDER BY last_ms DESC LIMIT 1",
            params![railroad, number, radio],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(o) = other {
        eprintln!("fredhub: ITC {railroad} {number} now on radio {radio} (also seen on {o})");
    }
    Ok(match cur {
        Some(b) => {
            let was = format!("{} {}", b.railroad, b.number);
            eprintln!("fredhub: ITC radio {radio} now {railroad} {number} (was {was})");
            Bind::Changed { was }
        }
        None => Bind::New,
    })
}

/// A radio a packet names, and its base.
type Sighting = (String, Option<String>);

/// The radios a packet names as sightings.
fn packet_sightings(c: &Connection, f: &Value) -> Result<Vec<Sighting>> {
    let mut out: Vec<Sighting> = Vec::new();
    match f["kind"].as_str().unwrap_or("") {
        kind @ ("qstat" | "ack" | "acq" | "cntl") => {
            let ty = match kind {
                "cntl" => 0x05,
                "ack" => 0x03,
                _ => 0,
            };
            // fields from a fredd before 0.21.0 still hold the sender field: drop it here too
            let mut radios = f["radios"]["v"].as_array().cloned().unwrap_or_default();
            radios.retain(|r| {
                let off = r["offset"].as_u64().unwrap_or(u64::MAX) as usize;
                !fredhub_core::itc::link::is_sender_field(ty, off)
            });
            // the base named first (lowest offset) is the sender: packets name one base
            let mut base = None;
            let mut remotes = Vec::new();
            for r in &radios {
                let Some(id) = r["id"].as_str() else { continue };
                if known_base(c, id)? {
                    base.get_or_insert_with(|| id.to_owned());
                } else if r["kind"] != "base" {
                    remotes.push(id);
                }
                // else: in the base's position, but never heard as one (a misread packet)
            }
            for id in remotes {
                if !out.iter().any(|(x, _)| x == id) {
                    out.push((id.to_owned(), base.clone()));
                }
            }
        }
        "unicast" => {
            let (src, dst) = (f["src"]["v"].as_str(), f["dst"]["v"].as_str());
            let is_base = |id: Option<&str>| id.map_or(Ok(false), |id| known_base(c, id));
            let (src_base, dst_base) = (is_base(src)?, is_base(dst)?);
            // neither end known as a base: only a locomotive that names itself is sure not to be one
            let unclear = !src_base && !dst_base;
            for (me, my_base, other, other_base) in [
                (src, src_base, dst, dst_base),
                (dst, dst_base, src, src_base),
            ] {
                let Some(me) = me.filter(|id| id.len() == 6 && !my_base) else {
                    continue;
                };
                if unclear && f["loco"]["v"]["radio"] != me && loco_by_address(f) != Some(me) {
                    continue;
                }
                let base = other.filter(|_| other_base).map(str::to_owned);
                if !out.iter().any(|(x, _)| x == me) {
                    out.push((me.to_owned(), base));
                }
            }
        }
        _ => {}
    }
    Ok(out)
}

/// A wayside device as stored: the code (signals) or bits (switches) always, the name the parser
/// gives with its confidence, and no name at all for an unknown code.
fn stored_device(d: &Value) -> Value {
    match d["device"].as_str() {
        Some("signal") => {
            let mut v = json!({"device": "signal", "code": d["code"]});
            if let Some(a) = d["reading"]["v"].as_str().filter(|a| *a != "unknown") {
                v["aspect"] = json!(a);
                v["c"] = d["reading"]["c"].clone();
            }
            v
        }
        Some("switch") => json!({
            "device": "switch", "bits": d["bits"],
            "state": d["state"]["v"], "c": d["state"]["c"],
        }),
        _ => d.clone(),
    }
}

/// Device-by-device differences between two stored states.
fn device_changes(old: &[Value], new: &[Value]) -> Value {
    if old.len() != new.len() {
        return json!([{"layout": [old.len(), new.len()]}]);
    }
    let key = |d: &Value| {
        d.get("code")
            .or(d.get("bits"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let mut out = Vec::new();
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        if key(a) != key(b) || a["device"] != b["device"] {
            let mut c = json!({"i": i, "device": b["device"], "from": key(a), "to": key(b)});
            for (k, d) in [("from_name", a), ("to_name", b)] {
                if let Some(n) = d.get("aspect").or(d.get("state")) {
                    c[k] = n.clone();
                }
            }
            out.push(c);
        }
    }
    Value::Array(out)
}

/// Set a value of `itc_model`, never to a lower one.
pub(crate) fn raise(tx: &rusqlite::Connection, key: &str, value: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO itc_model (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = MAX(value, excluded.value)",
        params![key, value],
    )?;
    Ok(())
}

/// The stored packets are read again for a new model version. An earlier version applied those up
/// to the id `upto` already, and what it made from packets before the time `from` is kept.
#[derive(Debug, Clone, Copy)]
pub struct Again {
    from: i64,
    upto: i64,
}

impl Again {
    fn load(c: &Connection) -> Result<Option<Self>> {
        let get = |k: &str| {
            c.query_row("SELECT value FROM itc_model WHERE key = ?1", [k], |r| {
                r.get(0)
            })
            .optional()
        };
        Ok(match (get("again_from")?, get("again_upto")?) {
            (Some(from), Some(upto)) => Some(Self { from, upto }),
            _ => None,
        })
    }
}

/// The time from which every packet is still stored. Most kinds are kept for a shorter time than
/// the others: the first packet of those that is left, but not before the time up to which a delete
/// has started. It goes in steps, one kind after the other ([`Db::prune_itc_step`]), and the hub can
/// stop between them. i64::MAX: none is.
fn packets_from(tx: &Connection) -> Result<i64> {
    let deleted: Option<i64> = tx
        .query_row(
            "SELECT value FROM itc_model WHERE key = 'packets_from'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(first_packet(tx)?.max(deleted.unwrap_or(i64::MIN)))
}

fn first_packet(tx: &Connection) -> Result<i64> {
    let first = |which: &str| -> Result<Option<i64>> {
        Ok(tx
            .query_row(
                &format!("SELECT ts_ms FROM itc_packets WHERE {which} ORDER BY id LIMIT 1"),
                [],
                |r| r.get(0),
            )
            .optional()?)
    };
    if let Some(t) = first(&format!("link_type IN ({})", crate::itc_store::SHORT_TYPES))? {
        return Ok(t);
    }
    let unchanged = first(
        "link_type IN (51, 52)
         AND id NOT IN (SELECT packet_id FROM itc_wayside_changes WHERE packet_id IS NOT NULL)",
    )?;
    Ok(unchanged.unwrap_or(i64::MAX))
}

/// Take the wayside history from `from` on away, and set each wayside back to its state before it.
fn rewind_waysides(tx: &Connection, from: i64) -> Result<()> {
    let changed: Vec<String> = tx
        .prepare("SELECT DISTINCT wiu FROM itc_wayside_changes WHERE ts_ms >= ?1")?
        .query_map([from], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for wiu in &changed {
        // the last change that stays. When the retention took the older ones, the first one left
        // stays too: only it still tells what the signal showed before it
        let last: Option<i64> = tx
            .query_row(
                "SELECT id FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms < ?2 ORDER BY ts_ms DESC, id DESC LIMIT 1",
                params![wiu, from],
                |r| r.get(0),
            )
            .optional()?;
        let (first, before): (i64, Option<i64>) = tx.query_row(
            "SELECT id, prev_ms FROM itc_wayside_changes WHERE wiu = ?1 ORDER BY ts_ms, id LIMIT 1",
            [wiu],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let last = last.or(before.map(|_| first)).unwrap_or(-1);
        let away = "wiu = ?1 AND ts_ms >= ?2 AND id <> ?3";
        // last heard: as it was at the first change that goes away
        let heard: Option<Option<i64>> = tx
            .query_row(
                &format!("SELECT prev_ms FROM itc_wayside_changes WHERE {away} ORDER BY ts_ms, id LIMIT 1"),
                params![wiu, from, last],
                |r| r.get(0),
            )
            .optional()?;
        let Some(heard) = heard else { continue };
        let n = tx.execute(
            &format!("DELETE FROM itc_wayside_changes WHERE {away}"),
            params![wiu, from, last],
        )?;
        // (the first state ever heard did not count as a change)
        tx.execute(
            "UPDATE itc_waysides SET last_ms = ?3, changes = MAX(changes - ?4, 0),
               (status, devices, link_type, since_ms) =
               (SELECT status, devices, link_type, ts_ms FROM itc_wayside_changes WHERE id = ?2)
             WHERE wiu = ?1",
            params![wiu, last, heard, n as i64],
        )?;
    }
    Ok(())
}

/// Take away what the packets from `from` on made, for a new model version that reads them again.
/// A visit or a run of sightings that crosses that time is kept whole.
fn rewind(tx: &Connection, from: i64) -> Result<()> {
    // a new visit must not get the id that an older train record knows another one by
    let id: Option<i64> = tx.query_row("SELECT MAX(id) FROM itc_visits", [], |r| r.get(0))?;
    raise(tx, "visit_id", id.unwrap_or(0))?;
    tx.execute("DELETE FROM itc_sightings WHERE first_ms >= ?1", [from])?;
    for t in [LOCO_VISITS, RADIO_VISITS] {
        t.delete(tx, "start_ms >= ?1", from)?;
    }
    // a base heard once is counted again, one that is known stays
    tx.execute("DELETE FROM itc_known_bases WHERE n < 2", [])?;
    rewind_waysides(tx, from)
}

impl Db {
    /// The last packet id the model has applied. When the model's tables were made by another
    /// version, they are rebuilt from the stored packets, from the time on when all of them are still
    /// there. What is older stays as that version made it, with its ids.
    pub fn itc_model_prepare(&mut self) -> Result<i64> {
        let get = |c: &rusqlite::Connection, k: &str| -> Result<Option<i64>> {
            Ok(
                c.query_row("SELECT value FROM itc_model WHERE key = ?1", [k], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        };
        let ver = get(&self.conn, "version")?;
        if ver != Some(MODEL_VERSION) {
            let tx = self.conn.transaction()?;
            let from = packets_from(&tx)?;
            // (higher than the cursor when a rebuild for another version did not end)
            raise(&tx, "again_upto", get(&tx, "cursor")?.unwrap_or(0))?;
            tx.execute(
                "INSERT OR REPLACE INTO itc_model (key, value) VALUES ('again_from', ?1)",
                [from],
            )?;
            crate::train_model::rebuild_later(&tx, from)?;
            rewind(&tx, from)?;
            tx.execute(
                "INSERT OR REPLACE INTO itc_model (key, value) VALUES ('version', ?1), ('cursor', 0)",
                [MODEL_VERSION],
            )?;
            tx.commit()?;
        }
        // the code tables changed (a new release): read the wayside history again
        let codes = fredhub_core::itc::codes::fingerprint() as i64;
        if get(&self.conn, "codes")? != Some(codes) {
            let n = self.redecode_waysides()?;
            self.conn.execute(
                "INSERT OR REPLACE INTO itc_model (key, value) VALUES ('codes', ?1)",
                [codes],
            )?;
            if n > 0 {
                eprintln!("fredhub: ITC code tables changed: {n} waysides read again");
            }
        }
        Ok(get(&self.conn, "cursor")?.unwrap_or(0))
    }

    /// Apply stored packets after `cursor`, at most `limit`, in one transaction. Returns the new
    /// cursor and how many were applied (0: caught up).
    pub fn itc_model_catch_up(
        &mut self,
        cursor: i64,
        limit: i64,
        gap_ms: i64,
    ) -> Result<(i64, usize)> {
        let tx = self.conn.transaction()?;
        let rows: Vec<crate::itc_store::Raw> = {
            use crate::itc_store::{raw_row, RAW_COLS, RAW_FROM};
            let mut st = tx.prepare_cached(&format!(
                "SELECT {RAW_COLS} FROM {RAW_FROM} WHERE p.id > ?1 ORDER BY p.id LIMIT ?2"
            ))?;
            let r = st.query_map(params![cursor, limit], raw_row)?;
            r.collect::<rusqlite::Result<_>>()?
        };
        let again = Again::load(&tx)?;
        let mut cur = cursor;
        for raw in &rows {
            // the fields are parsed again from the payload, as fredd made them
            apply(
                &tx,
                raw.id,
                raw.ts_ms,
                &raw.message(),
                gap_ms,
                again.filter(|a| raw.id <= a.upto),
                &mut Vec::new(),
            )?;
            cur = raw.id;
        }
        if rows.is_empty() && again.is_some() {
            tx.execute(
                "DELETE FROM itc_model WHERE key IN ('again_from', 'again_upto')",
                [],
            )?;
        }
        tx.execute(
            "UPDATE itc_model SET value = ?1 WHERE key = 'cursor'",
            [cur],
        )?;
        tx.commit()?;
        Ok((cur, rows.len()))
    }

    /// Do `f` in one transaction: everything it stores is written to the disk together. An error
    /// takes all of it back.
    pub fn in_one_commit<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let r = f(self).and_then(|x| {
            self.conn.execute_batch("COMMIT")?;
            Ok(x)
        });
        // (an error such as a full disk can have ended the transaction already)
        if r.is_err() && !self.conn.is_autocommit() {
            self.conn.execute_batch("ROLLBACK")?;
        }
        r
    }

    /// Store one `itc_packet` and apply it to the model (when the model has caught up). A packet
    /// that the model cannot apply is stored all the same. Also inside [`Db::in_one_commit`].
    pub fn insert_itc_packet_model(
        &mut self,
        rx_ms: i64,
        ts_ms: i64,
        msg: &Value,
        apply_now: bool,
        gap_ms: i64,
        events: &mut Vec<Value>,
    ) -> Result<i64> {
        let mut stored = self.conn.savepoint()?;
        let id = crate::itc_store::insert(&stored, None, rx_ms, ts_ms, msg)?;
        crate::itc_stats::count_new(&stored, id, ts_ms, msg)?;
        let mut applied = Ok(());
        if apply_now {
            let sp = stored.savepoint()?;
            applied = apply(&sp, id, ts_ms, msg, gap_ms, None, events).and_then(|()| {
                sp.prepare_cached("UPDATE itc_model SET value = ?1 WHERE key = 'cursor'")?
                    .execute([id])?;
                Ok(sp.commit()?)
            });
        }
        stored.commit()?;
        applied.map(|()| id)
    }

    /// Read a TSV of radio ID -> locomotive address (columns `radio`, `address`, and optionally
    /// `packets`, `first_utc`, `last_utc`; `#` lines are skipped). Returns (new or changed
    /// bindings, rows that extended a binding, rows skipped).
    pub fn import_locos(&mut self, tsv: &str, now_ms: i64) -> Result<(usize, usize, usize)> {
        let mut lines = tsv
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let Some(head) = lines.next() else {
            return Ok((0, 0, 0));
        };
        let cols: Vec<&str> = head.split('\t').map(str::trim).collect();
        let col = |n: &str| cols.iter().position(|c| *c == n);
        let (Some(ci), Some(ca)) = (col("radio"), col("address")) else {
            anyhow::bail!("the TSV needs the columns radio and address");
        };
        let (cp, cf, cl) = (col("packets"), col("first_utc"), col("last_utc"));
        let time = |s: Option<&str>| {
            s.and_then(|s| chrono::DateTime::parse_from_rfc3339(s.trim()).ok())
                .map(|t| t.timestamp_millis())
        };
        let tx = self.conn.transaction()?;
        let (mut new, mut ext, mut skip) = (0, 0, 0);
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            let radio = f
                .get(ci)
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_default();
            let parsed = f
                .get(ca)
                .and_then(|a| fredhub_loco_address(a.trim()))
                .filter(|_| radio.len() == 6 && radio.bytes().all(|b| b.is_ascii_hexdigit()));
            let Some((rr, num)) = parsed else {
                skip += 1;
                continue;
            };
            let first = time(cf.and_then(|i| f.get(i).copied())).unwrap_or(now_ms);
            let last = time(cl.and_then(|i| f.get(i).copied()))
                .unwrap_or(first)
                .max(first);
            let n = cp
                .and_then(|i| f.get(i))
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            match bind_loco(&tx, &radio, &rr, &num, first, last, n, "import")? {
                Bind::Extended => ext += 1,
                _ => new += 1,
            }
        }
        tx.commit()?;
        Ok((new, ext, skip))
    }

    /// Delete sightings, visits and wayside history older than `cutoff_ms` (locomotives and the
    /// wayside list are kept).
    pub fn prune_itc_model(&mut self, cutoff_ms: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = tx.execute("DELETE FROM itc_sightings WHERE last_ms < ?1", [cutoff_ms])?;
        for t in [LOCO_VISITS, RADIO_VISITS] {
            n += t.delete(&tx, "end_ms < ?1", cutoff_ms)?;
        }
        n += tx.execute(
            "DELETE FROM itc_wayside_changes WHERE ts_ms < ?1",
            [cutoff_ms],
        )?;
        if n > 0 {
            raise(&tx, "history_from", cutoff_ms)?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// The visits and the wayside history from before this time were deleted, all or in part
    /// (i64::MIN: nothing was deleted). 0.31.0 noted `visits_from`: a new model version deleted the
    /// visits from before it.
    pub fn itc_history_from(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row(
                "SELECT MAX(value) FROM itc_model WHERE key IN ('history_from', 'visits_from')",
                [],
                |r| r.get::<_, Option<i64>>(0),
            )?
            .unwrap_or(i64::MIN))
    }

    // ---- reads for the API ----

    /// Every binding, newest first, with sighting counts over the retained data.
    pub fn itc_locos(&self) -> Result<Vec<Value>> {
        let mut st = self
            .conn
            .prepare("SELECT DISTINCT radio_id FROM itc_locos")?;
        let radios: Vec<String> = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut rows = Vec::new();
        for r in radios {
            rows.extend(bindings_of(&self.conn, &r)?);
        }
        rows.sort_by_key(|b| std::cmp::Reverse((b.last_ms, b.id)));
        let mut out = Vec::new();
        for b in rows {
            let (n, last): (i64, Option<i64>) = self.conn.query_row(
                "SELECT COALESCE(SUM(n), 0), MAX(last_ms) FROM itc_sightings WHERE radio_id = ?1",
                [&b.radio_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let visits: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM itc_visits WHERE radio_id = ?1",
                [&b.radio_id],
                |r| r.get(0),
            )?;
            let mut v = serde_json::to_value(&b)?;
            v["sightings"] = json!(n);
            v["last_sighting_ms"] = json!(last);
            v["visits"] = json!(visits);
            out.push(v);
        }
        Ok(out)
    }

    /// One radio: its bindings (oldest first), latest visits and latest sightings.
    pub fn itc_loco(&self, radio: &str, limit: i64) -> Result<Option<Value>> {
        let bindings = self.itc_bindings(radio)?;
        let visits = self.itc_visits(Some(radio), None, None, 1, limit)?;
        let mut st = self.conn.prepare(
            "SELECT first_ms, last_ms, n, base_id, channel_hz, link_type, packet_id FROM itc_sightings
             WHERE radio_id = ?1 ORDER BY last_ms DESC LIMIT ?2",
        )?;
        let sightings: Vec<Value> = st
            .query_map(params![radio, limit], |r| {
                Ok(
                    json!({"first_ms": r.get::<_, i64>(0)?, "last_ms": r.get::<_, i64>(1)?,
                    "n": r.get::<_, i64>(2)?, "base_id": r.get::<_, Option<String>>(3)?,
                    "channel_hz": r.get::<_, i64>(4)?, "link_type": r.get::<_, i64>(5)?,
                    "first_packet_id": r.get::<_, i64>(6)?}),
                )
            })?
            .collect::<rusqlite::Result<_>>()?;
        if bindings.is_empty() && sightings.is_empty() {
            return Ok(None);
        }
        let mut v = json!({
            "radio_id": radio, "bindings": bindings, "visits": visits, "sightings": sightings,
        });
        if bindings.is_empty() {
            if let Some(i) = inferred::of(radio) {
                v["inferred"] = i;
            }
        }
        Ok(Some(v))
    }

    /// The bindings of a radio, oldest first.
    pub fn itc_bindings(&self, radio: &str) -> Result<Vec<LocoBinding>> {
        bindings_of(&self.conn, radio)
    }

    /// The binding of `radio` from `start` to `end` ([`binding_in`]).
    pub fn itc_binding_in(&self, radio: &str, start: i64, end: i64) -> Result<Option<LocoBinding>> {
        binding_in(&self.conn, radio, start, end)
    }

    /// Visits, newest first: for one radio, or those that end after `since` (and start before
    /// `until`), with at least `min_sightings`, each with its loco and base handover.
    pub fn itc_visits(
        &self,
        radio: Option<&str>,
        since: Option<i64>,
        until: Option<i64>,
        min_sightings: i64,
        limit: i64,
    ) -> Result<Vec<Value>> {
        let t = match radio {
            Some(r) => self.visit_tables(r)?,
            None => LOCO_VISITS,
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT id, radio_id, start_ms, end_ms, sightings FROM {}
             WHERE (?1 IS NULL OR radio_id = ?1) AND end_ms >= ?2 AND start_ms <= ?3 AND sightings >= ?4
             ORDER BY end_ms DESC LIMIT ?5",
            t.visits
        ))?;
        let rows: Vec<(i64, String, i64, i64, i64)> = st
            .query_map(
                params![
                    radio,
                    since.unwrap_or(0),
                    until.unwrap_or(i64::MAX),
                    min_sightings,
                    limit
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?
            .collect::<rusqlite::Result<_>>()?;
        let mut bst = self.conn.prepare_cached(&format!(
            "SELECT base_id, start_ms, end_ms, sightings, via FROM {} WHERE visit_id = ?1 ORDER BY seq",
            t.bases
        ))?;
        let mut out = Vec::new();
        for (id, radio, start, end, n) in rows {
            let bases: Vec<Value> = bst
                .query_map([id], |r| {
                    Ok(
                        json!({"base_id": r.get::<_, String>(0)?, "start_ms": r.get::<_, i64>(1)?,
                        "end_ms": r.get::<_, i64>(2)?, "sightings": r.get::<_, i64>(3)?,
                        "via": crate::itc::type_name(r.get::<_, i64>(4)?)}),
                    )
                })?
                .collect::<rusqlite::Result<_>>()?;
            let loco = self
                .itc_binding_in(&radio, start, end)?
                .map(|b| json!({"railroad": b.railroad, "number": b.number, "address": b.address}));
            out.push(json!({
                "id": id, "radio_id": radio, "loco": loco, "start_ms": start, "end_ms": end,
                "sightings": n, "bases": bases,
            }));
        }
        Ok(out)
    }

    /// Every wayside with its latest state.
    pub fn itc_waysides(&self) -> Result<Vec<Value>> {
        let mut st = self
            .conn
            .prepare(&format!("SELECT {WS_COLS} FROM sites_used ORDER BY wiu"))?;
        let rows = st.query_map([], wayside_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One wayside, with its state changes (newest first) after `since`.
    pub fn itc_wayside(&self, wiu: &str, since: Option<i64>, limit: i64) -> Result<Option<Value>> {
        let Some(mut w) = self
            .conn
            .query_row(
                &format!("SELECT {WS_COLS} FROM sites_used WHERE wiu = ?1"),
                [wiu],
                wayside_row,
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut st = self.conn.prepare(&format!(
            "SELECT {CHANGE_COLS} FROM itc_wayside_changes
             WHERE wiu = ?1 AND ts_ms >= ?2 ORDER BY ts_ms DESC, id DESC LIMIT ?3"
        ))?;
        let changes: Vec<Value> = st
            .query_map(params![wiu, since.unwrap_or(0), limit], change_json)?
            .collect::<rusqlite::Result<_>>()?;
        w["history"] = Value::Array(changes);
        Ok(Some(w))
    }
}

/// The columns of a wayside change, as `/api/itc/waysides/{wiu}` and the history (A11) give them.
pub const CHANGE_COLS: &str = "ts_ms, link_type, status, devices, changed, packet_id";

/// One row of [`CHANGE_COLS`] as JSON.
pub fn change_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "ts_ms": r.get::<_, i64>(0)?, "link_type": r.get::<_, i64>(1)?,
        "status": r.get::<_, String>(2)?,
        "devices": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or_default(),
        "changed": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or_default(),
        "packet_id": r.get::<_, Option<i64>>(5)?,
    }))
}

const WS_COLS: &str =
    "wiu, railroad, line, grp, ss, subdivision, name, milepost, lat, lon, first_ms,
    last_ms, messages, link_type, status, devices, layout_c, since_ms, changes, position_source,
    position_confidence, position_error_m, imported_ms, layout, layout_override, layout_override_c,
    signal_directions, milepost_c, from_pack";

fn wayside_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let devices: Option<String> = r.get(15)?;
    Ok(json!({
        "wiu": r.get::<_, String>(0)?,
        "railroad": r.get::<_, Option<i64>>(1)?,
        "line": r.get::<_, Option<i64>>(2)?,
        "group": r.get::<_, Option<i64>>(3)?,
        "ss": r.get::<_, Option<i64>>(4)?,
        "subdivision": r.get::<_, Option<String>>(5)?,
        "name": r.get::<_, Option<String>>(6)?,
        "milepost": r.get::<_, Option<f64>>(7)?,
        "milepost_c": r.get::<_, Option<String>>(27)?,
        "lat": r.get::<_, Option<f64>>(8)?,
        "lon": r.get::<_, Option<f64>>(9)?,
        "first_ms": r.get::<_, Option<i64>>(10)?,
        "last_ms": r.get::<_, Option<i64>>(11)?,
        "messages": r.get::<_, i64>(12)?,
        "link_type": r.get::<_, Option<i64>>(13)?,
        "status": r.get::<_, Option<String>>(14)?,
        "devices": devices.and_then(|d| serde_json::from_str::<Value>(&d).ok()),
        "layout_c": r.get::<_, Option<String>>(16)?,
        "since_ms": r.get::<_, Option<i64>>(17)?,
        "changes": r.get::<_, i64>(18)?,
        "position_source": r.get::<_, Option<String>>(19)?,
        "position_confidence": r.get::<_, Option<String>>(20)?,
        "position_error_m": r.get::<_, Option<f64>>(21)?,
        "imported_ms": r.get::<_, Option<i64>>(22)?,
        "layout": r.get::<_, Option<String>>(23)?.as_deref().and_then(parse_layout),
        "layout_override": r.get::<_, Option<String>>(24)?.as_deref().and_then(parse_layout)
            .map(|l| json!({"switches": l.switches, "signals": l.signals, "c": r.get::<_, Option<String>>(25).ok().flatten()})),
        "signal_directions": r.get::<_, Option<String>>(26)?
            .and_then(|d| crate::train_model::parse_signal_directions(&d).ok())
            .map(|d| d.iter().map(|(i, up)| json!({"n": i + 1, "facing": crate::train_model::way(*up)})).collect::<Vec<_>>()),
        "from_pack": crate::pack::from_pack(r.get(28)?),
    }))
}

/// Link type names as in docs/technical/itc.md.
pub fn type_name(t: i64) -> &'static str {
    match t {
        0x01 => "qstat",
        0x02 => "beacon",
        0x03 => "ack",
        0x04 => "acq",
        0x05 => "cntl",
        0x06 => "time",
        0x07 => "base_timing",
        0x33 | 0x34 => "wayside",
        0x70 => "unicast",
        _ => "raw",
    }
}

/// `l.<rr>.<rr>+<number>[.<app>]` -> (railroad, number), as the decoder reads it.
pub fn fredhub_loco_address(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix("l.")?;
    let (rr, tail) = rest.split_once('.')?;
    let (rr2, num_app) = tail.split_once('+')?;
    let number: String = num_app.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!rr.is_empty() && rr == rr2 && !number.is_empty()).then(|| (rr.to_string(), number))
}

/// Apply one stored packet to the model. What changed for the Live page goes to `events`
/// (live socket messages): `wayside` on a state change, `loco` on a visit start, a base
/// handover or a radio's first number. `again`: an earlier model version applied this packet
/// already; what it added to is not counted twice.
pub fn apply(
    tx: &Connection,
    packet_id: i64,
    ts: i64,
    msg: &Value,
    gap_ms: i64,
    again: Option<Again>,
    events: &mut Vec<Value>,
) -> Result<()> {
    let f = &msg["fields"];
    let link_type = msg["link_type"].as_i64().unwrap_or(0);
    let hz = msg["channel_hz"].as_i64().unwrap_or(0);
    if let Some(b) = sending_base(f) {
        tx.prepare_cached(
            "INSERT INTO itc_known_bases (radio_id, n) VALUES (?1, 1)
             ON CONFLICT DO UPDATE SET n = 2 WHERE n < 2",
        )?
        .execute([b])?;
    }
    if f["kind"] == "unicast" {
        let mut proved = None;
        if let Some(l) = f["loco"]["v"].as_object() {
            let s = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("");
            if s("radio").len() == 6
                && !s("railroad").is_empty()
                && !s("number").is_empty()
                && !known_base(tx, s("radio"))?
            {
                let counted = again.is_some()
                    && tx
                        .prepare_cached(
                            "SELECT 1 FROM itc_locos WHERE radio_id = ?1 AND railroad = ?2 AND number = ?3
                             AND first_ms <= ?4 AND last_ms >= ?4",
                        )?
                        .exists(params![s("radio"), s("railroad"), s("number"), ts])?;
                proved = prove_loco(tx, s("radio"))?.map(|v| (s("radio"), v));
                let b = bind_loco(
                    tx,
                    s("radio"),
                    s("railroad"),
                    s("number"),
                    ts,
                    ts,
                    !counted as i64,
                    "live",
                )?;
                if !matches!(b, Bind::Extended) {
                    events.push(loco_event(tx, "binding", s("radio"), None, None, ts)?);
                }
            }
        }
        if let Some(radio) = loco_by_address(f) {
            if !known_loco(tx, radio)? && !known_base(tx, radio)? {
                proved = prove_loco(tx, radio)?.map(|v| (radio, v));
                tx.prepare_cached("INSERT INTO itc_loco_radios (radio_id) VALUES (?1)")?
                    .execute([radio])?;
            }
        }
        // a visit that goes on is new to the pages (else the sighting below starts one)
        if let Some((radio, (id, _))) = proved.filter(|(_, (_, end))| ts <= end + gap_ms) {
            let base: Option<String> = tx
                .prepare_cached("SELECT base_id FROM itc_visits WHERE id = ?1")?
                .query_row([id], |r| r.get(0))?;
            events.push(loco_event(
                tx,
                "visit",
                radio,
                base.as_deref(),
                Some(id),
                ts,
            )?);
        }
    }
    // what the sightings of before `from` made is still there, and so is a run or a visit that
    // started before it and goes on
    let kept = again.map(|a| a.from);
    let sightings = if kept.is_some_and(|from| ts < from) {
        Vec::new()
    } else {
        packet_sightings(tx, f)?
    };
    for (radio, base) in sightings {
        let in_kept_run = match kept {
            Some(from) => tx
                .prepare_cached(
                    "SELECT 1 FROM itc_sightings WHERE radio_id = ?1 AND last_ms >= ?2 AND first_ms < ?3
                     AND base_id IS ?4 AND link_type = ?5 AND channel_hz = ?6",
                )?
                .exists(params![radio, ts, from, base, link_type, hz])?,
            None => false,
        };
        // extend the run this sighting continues, else start one
        let run: Option<i64> = tx
            .prepare_cached(
                "SELECT rowid FROM itc_sightings WHERE radio_id = ?1 AND last_ms >= ?2 AND base_id IS ?3
                 AND link_type = ?4 AND channel_hz = ?5 ORDER BY last_ms DESC LIMIT 1",
            )?
            .query_row(
                params![radio, ts - SIGHTING_MERGE_MS, base, link_type, hz],
                |r| r.get(0),
            )
            .optional()?;
        match run {
            _ if in_kept_run => {}
            Some(rowid) => {
                tx.prepare_cached(
                    "UPDATE itc_sightings SET n = n + 1, first_ms = MIN(first_ms, ?2), last_ms = MAX(last_ms, ?2)
                     WHERE rowid = ?1",
                )?
                .execute(params![rowid, ts])?;
            }
            None => {
                tx.prepare_cached(
                    "INSERT INTO itc_sightings (radio_id, base_id, channel_hz, link_type, first_ms, last_ms, n, packet_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5, 1, ?6)",
                )?
                .execute(params![radio, base, hz, link_type, ts, packet_id])?;
            }
        }
        let is_loco = known_loco(tx, &radio)?;
        let table = if is_loco { LOCO_VISITS } else { RADIO_VISITS };
        let in_kept_visit = match kept {
            Some(from) => tx
                .prepare_cached(&format!(
                    "SELECT 1 FROM {} WHERE radio_id = ?1 AND end_ms >= ?2 AND start_ms < ?3",
                    table.visits
                ))?
                .exists(params![radio, ts, from])?,
            None => false,
        };
        if !in_kept_visit {
            let new = visit(tx, table, &radio, base.as_deref(), ts, link_type, gap_ms)?;
            if let Some((what, vid)) = new.filter(|_| is_loco) {
                events.push(loco_event(
                    tx,
                    what,
                    &radio,
                    base.as_deref(),
                    Some(vid),
                    ts,
                )?);
            }
        }
    }
    if f["kind"] == "wayside" {
        if let Some(e) = wayside(tx, packet_id, ts, link_type, again, f)? {
            events.push(e);
        }
    }
    Ok(())
}

/// A `loco` live message: what happened (`visit`, `handover`, `binding`), the radio, its
/// road number when bound, the serving base and the visit.
fn loco_event(
    tx: &Connection,
    what: &str,
    radio: &str,
    base: Option<&str>,
    visit_id: Option<i64>,
    ts: i64,
) -> Result<Value> {
    let start: Option<i64> = tx
        .prepare_cached(
            "SELECT start_ms FROM itc_visits WHERE radio_id = ?1 ORDER BY end_ms DESC LIMIT 1",
        )?
        .query_row([radio], |r| r.get(0))
        .optional()?;
    let num = binding_in(tx, radio, start.unwrap_or(ts).min(ts), ts)?;
    let (visit_id, base) = match visit_id {
        Some(v) => (Some(v), base.map(str::to_owned)),
        None => tx
            .prepare_cached(
                "SELECT id, base_id FROM itc_visits WHERE radio_id = ?1 ORDER BY end_ms DESC LIMIT 1",
            )?
            .query_row([radio], |r| Ok((Some(r.get(0)?), r.get(1)?)))
            .optional()?
            .unwrap_or((None, None)),
    };
    Ok(
        json!({"kind": "loco", "event": what, "ms": ts, "radio_id": radio,
        "railroad": num.as_ref().map(|n| n.railroad.clone()), "number": num.map(|n| n.number),
        "base": base, "visit_id": visit_id}),
    )
}

/// Where the visits of a radio and their base handovers are.
#[derive(Clone, Copy)]
struct VisitTables {
    visits: &'static str,
    bases: &'static str,
}

const LOCO_VISITS: VisitTables = VisitTables {
    visits: "itc_visits",
    bases: "itc_visit_bases",
};
/// Of the radios that are not known to be locomotives.
const RADIO_VISITS: VisitTables = VisitTables {
    visits: "itc_radio_visits",
    bases: "itc_radio_visit_bases",
};

/// A locomotive visit gets an id that no visit had (also none that a new model version took away).
const NEXT_VISIT_ID: &str = "1 + MAX(COALESCE((SELECT MAX(id) FROM itc_visits), 0),
    COALESCE((SELECT value FROM itc_model WHERE key = 'visit_id'), 0))";

impl VisitTables {
    /// Delete the visits `which` (with the time as ?1) and their handovers. Returns the rows deleted.
    fn delete(self, tx: &Connection, which: &str, ms: i64) -> Result<usize> {
        let Self { visits, bases } = self;
        let n = tx.execute(
            &format!(
                "DELETE FROM {bases} WHERE visit_id IN (SELECT id FROM {visits} WHERE {which})"
            ),
            [ms],
        )?;
        Ok(n + tx.execute(&format!("DELETE FROM {visits} WHERE {which}"), [ms])?)
    }
}

/// Add one sighting of a radio to its visit and base handover.
fn visit(
    tx: &Connection,
    t: VisitTables,
    radio: &str,
    base: Option<&str>,
    ts: i64,
    link_type: i64,
    gap_ms: i64,
) -> Result<Option<(&'static str, i64)>> {
    type V = (
        i64,
        i64,
        i64,
        Option<String>,
        Option<String>,
        i64,
        Option<i64>,
    );
    let VisitTables { visits, bases } = t;
    let v: Option<V> = tx
        .prepare_cached(&format!(
            "SELECT id, start_ms, end_ms, base_id, cand_base, cand_n, cand_ms FROM {visits}
             WHERE radio_id = ?1 ORDER BY end_ms DESC LIMIT 1"
        ))?
        .query_row([radio], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .optional()?;
    let open = v.filter(|v| ts <= v.2 + gap_ms && ts >= v.1 - gap_ms);
    let Some((id, _, _, serving, cand, cand_n, cand_ms)) = open else {
        let id = if visits == LOCO_VISITS.visits {
            NEXT_VISIT_ID
        } else {
            "NULL"
        };
        tx.prepare_cached(&format!(
            "INSERT INTO {visits} (id, radio_id, start_ms, end_ms, sightings, base_id)
             VALUES ({id}, ?1, ?2, ?2, 1, ?3)"
        ))?
        .execute(params![radio, ts, base])?;
        let id = tx.last_insert_rowid();
        if let Some(b) = base {
            new_segment(tx, t, id, b, ts, link_type)?;
        }
        return Ok(Some(("visit", id)));
    };
    tx.prepare_cached(&format!(
        "UPDATE {visits} SET start_ms = MIN(start_ms, ?2), end_ms = MAX(end_ms, ?2), sightings = sightings + 1
         WHERE id = ?1"
    ))?
    .execute(params![id, ts])?;
    let Some(b) = base else { return Ok(None) };
    let set = |serving: Option<&str>, cand: Option<&str>, n: i64, at: Option<i64>| -> Result<()> {
        tx.prepare_cached(&format!(
            "UPDATE {visits} SET base_id = ?2, cand_base = ?3, cand_n = ?4, cand_ms = ?5 WHERE id = ?1"
        ))?
        .execute(params![id, serving, cand, n, at])?;
        Ok(())
    };
    match serving.as_deref() {
        Some(s) if s == b => {
            tx.prepare_cached(&format!(
                "UPDATE {bases} SET end_ms = MAX(end_ms, ?2), sightings = sightings + 1
                 WHERE visit_id = ?1 AND seq = (SELECT MAX(seq) FROM {bases} WHERE visit_id = ?1)"
            ))?
            .execute(params![id, ts])?;
            if cand.is_some() {
                set(Some(b), None, 0, None)?;
            }
        }
        None => {
            new_segment(tx, t, id, b, ts, link_type)?;
            set(Some(b), None, 0, None)?;
            return Ok(Some(("handover", id)));
        }
        Some(_) if is_strong(link_type) => {
            new_segment(tx, t, id, b, ts, link_type)?;
            set(Some(b), None, 0, None)?;
            return Ok(Some(("handover", id)));
        }
        Some(s) => {
            let (n, at) = if cand.as_deref() == Some(b) {
                (cand_n + 1, cand_ms.unwrap_or(ts))
            } else {
                (1, ts)
            };
            if n >= HANDOVER_WEAK {
                new_segment(tx, t, id, b, at, link_type)?;
                tx.prepare_cached(&format!(
                    "UPDATE {bases} SET end_ms = MAX(end_ms, ?2), sightings = ?3
                     WHERE visit_id = ?1 AND seq = (SELECT MAX(seq) FROM {bases} WHERE visit_id = ?1)"
                ))?
                .execute(params![id, ts, n])?;
                set(Some(b), None, 0, None)?;
                return Ok(Some(("handover", id)));
            } else {
                set(Some(s), Some(b), n, Some(at))?;
            }
        }
    }
    Ok(None)
}

fn new_segment(
    tx: &Connection,
    t: VisitTables,
    visit: i64,
    base: &str,
    ts: i64,
    via: i64,
) -> Result<()> {
    let bases = t.bases;
    tx.prepare_cached(&format!(
        "INSERT INTO {bases} (visit_id, seq, base_id, start_ms, end_ms, sightings, via)
         VALUES (?1, (SELECT COALESCE(MAX(seq), -1) + 1 FROM {bases} WHERE visit_id = ?1), ?2, ?3, ?3, 1, ?4)"
    ))?
    .execute(params![visit, base, ts, via])?;
    Ok(())
}

/// Parse `"<switches>,<signals>"` as stored in `layout` / `layout_override`.
fn parse_layout(s: &str) -> Option<Layout> {
    let (a, b) = s.split_once(',')?;
    Some(Layout::new(a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn layout_text(l: Layout) -> String {
    format!("{},{}", l.switches, l.signals)
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .filter_map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

/// The layout to read a wayside with, and its confidence: the one from an import or a pack (`confirmed`
/// or `inferred` as the file says, `mismatch` when a status does not fit it), else one detected
/// from every status of the wayside still stored plus `extra` (`inferred`), else none
/// (`unknown`).
fn choose_layout(
    tx: &Connection,
    wiu: &str,
    railroad: u16,
    extra: Option<&str>,
) -> Result<(Option<Layout>, &'static str)> {
    let (ovr, ovr_c): (Option<String>, Option<String>) = tx
        .prepare_cached("SELECT layout_override, layout_override_c FROM sites_used WHERE wiu = ?1")?
        .query_row([wiu], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .unwrap_or((None, None));
    let mut statuses: Vec<String> = tx
        .prepare_cached("SELECT DISTINCT status FROM itc_wayside_changes WHERE wiu = ?1")?
        .query_map([wiu], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some(e) = extra {
        if !statuses.iter().any(|s| s == e) {
            statuses.push(e.to_owned());
        }
    }
    let bytes: Vec<Vec<u8>> = statuses.iter().map(|s| unhex(s)).collect();
    let refs: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
    if let Some(l) = ovr.as_deref().and_then(parse_layout) {
        let c = if refs.iter().all(|s| l.fits(s)) {
            if ovr_c.as_deref() == Some("confirmed") {
                "confirmed"
            } else {
                "inferred"
            }
        } else {
            "mismatch"
        };
        return Ok((Some(l), c));
    }
    Ok(match detect_layout(railroad, &refs) {
        Some(l) => (Some(l), "inferred"),
        None => (None, "unknown"),
    })
}

/// Devices of one status as stored (see [`stored_device`]), read with `layout`.
fn devices_of(status: &str, layout: Option<Layout>, railroad: u16) -> Vec<Value> {
    let b = unhex(status);
    layout
        .and_then(|l| link::decode_status(&b, l, railroad))
        .map(|d| {
            d.iter()
                .map(|x| stored_device(&serde_json::to_value(x).unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default()
}

fn wiu_railroad(wiu: &str) -> u16 {
    wiu.get(1..4).and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// Read a wayside's stored history again with its current layout and the code tables: every
/// change row's devices and differences, and the current state. Used when an import changes
/// the layout, when the detected layout changes, and when the code tables change.
pub fn redecode_wayside(tx: &Connection, wiu: &str) -> Result<()> {
    let rr = wiu_railroad(wiu);
    let (layout, layout_c) = choose_layout(tx, wiu, rr, None)?;
    let rows: Vec<(i64, String)> = tx
        .prepare_cached(
            "SELECT id, status FROM itc_wayside_changes WHERE wiu = ?1 ORDER BY ts_ms, id",
        )?
        .query_map([wiu], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut prev: Option<Vec<Value>> = None;
    for (id, status) in &rows {
        let dev = devices_of(status, layout, rr);
        let changed = prev.as_ref().map_or(json!([]), |p| device_changes(p, &dev));
        tx.prepare_cached(
            "UPDATE itc_wayside_changes SET devices = ?2, changed = ?3 WHERE id = ?1",
        )?
        .execute(params![
            id,
            Value::Array(dev.clone()).to_string(),
            changed.to_string()
        ])?;
        prev = Some(dev);
    }
    let status: Option<String> = tx
        .prepare_cached("SELECT status FROM itc_waysides WHERE wiu = ?1")?
        .query_row([wiu], |r| r.get(0))
        .optional()?
        .flatten();
    let devices = status
        .as_deref()
        .map(|s| Value::Array(devices_of(s, layout, rr)).to_string());
    tx.prepare_cached(
        "UPDATE itc_waysides SET devices = ?2, layout = ?3, layout_c = CASE WHEN status IS NULL THEN NULL ELSE ?4 END
         WHERE wiu = ?1",
    )?
    .execute(params![wiu, devices, layout.map(layout_text), layout_c])?;
    Ok(())
}

/// A wayside's stored state: status, devices, since, layout, last heard.
type WaysideState = (
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

/// Update a wayside's latest state; record a change when its device status differs. The hub
/// reads the devices itself, with the wayside's own layout (see [`choose_layout`]).
/// Apply a wayside status; a change returns the `wayside` live message.
fn wayside(
    tx: &Connection,
    packet_id: i64,
    ts: i64,
    link_type: i64,
    again: Option<Again>,
    f: &Value,
) -> Result<Option<Value>> {
    let Some(wiu) = f["address"]["v"].as_str() else {
        return Ok(None);
    };
    let status = f["status"]["v"].as_str().unwrap_or("").to_owned();
    let n = |k: &str| f[k]["v"].as_i64();
    let rr = n("railroad").unwrap_or(0) as u16;
    tx.prepare_cached(
        "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(wiu) DO UPDATE SET railroad = COALESCE(railroad, ?2), line = COALESCE(line, ?3),
           grp = COALESCE(grp, ?4), ss = COALESCE(ss, ?5)",
    )?
    .execute(params![wiu, n("railroad"), n("line"), n("group"), n("ss")])?;
    if again.is_some_and(|a| ts < a.from) {
        return Ok(None);
    }
    let (old_status, old_devices, since, old_layout, last): WaysideState = tx
        .prepare_cached(
            "SELECT status, devices, since_ms, layout, last_ms FROM itc_waysides WHERE wiu = ?1",
        )?
        .query_row([wiu], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
    tx.prepare_cached(
        "UPDATE itc_waysides SET first_ms = MIN(COALESCE(first_ms, ?2), ?2),
         last_ms = MAX(COALESCE(last_ms, ?2), ?2), messages = messages + ?3 WHERE wiu = ?1",
    )?
    .execute(params![wiu, ts, again.is_none() as i64])?;
    // an older message than the state we hold (a late relay) does not change it
    if since.is_some_and(|s| ts < s) {
        return Ok(None);
    }
    if old_status.as_deref() == Some(status.as_str()) {
        // the burst after a change: count its transmissions (0x33 and 0x34 of one count once)
        if let Some(s) = since.filter(|s| ts - s <= BURST_MS) {
            tx.prepare_cached(
                "UPDATE itc_wayside_changes SET burst_n = burst_n + 1, burst_ms = ?3
                 WHERE wiu = ?1 AND ts_ms = ?2 AND burst_ms IS NOT NULL AND ?3 - burst_ms > 1500",
            )?
            .execute(params![wiu, s, ts])?;
        }
        return Ok(None);
    }
    let (layout, layout_c) = choose_layout(tx, wiu, rr, Some(&status))?;
    let devices = devices_of(&status, layout, rr);
    let dev_json = Value::Array(devices.clone()).to_string();
    let changed = match &old_devices {
        Some(d) => {
            let old: Vec<Value> = serde_json::from_str(d).unwrap_or_default();
            device_changes(&old, &devices)
        }
        None => json!([]),
    };
    tx.prepare_cached(
        "INSERT INTO itc_wayside_changes (wiu, ts_ms, packet_id, link_type, status, devices, changed,
           prev_ms, burst_n, burst_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?2)",
    )?
    .execute(params![
        wiu,
        ts,
        packet_id,
        link_type,
        status,
        dev_json,
        changed.to_string(),
        last.filter(|l| *l < ts)
    ])?;
    tx.prepare_cached(
        "UPDATE itc_waysides SET link_type = ?2, status = ?3, devices = ?4, layout_c = ?5, since_ms = ?6,
         changes = changes + ?7, layout = ?8 WHERE wiu = ?1",
    )?
    .execute(params![
        wiu,
        link_type,
        status,
        dev_json,
        layout_c,
        ts,
        old_status.is_some() as i64,
        layout.map(layout_text)
    ])?;
    // a new status ruled out the layout the history was read with: read it again
    if old_layout.is_some() && old_layout != layout.map(layout_text) {
        redecode_wayside(tx, wiu)?;
    }
    Ok(Some(
        json!({"kind": "wayside", "wiu": wiu, "ms": ts, "status": status,
        "devices": devices, "changed": changed, "layout_confidence": layout_c}),
    ))
}

/// The most signals that an import can give one wayside.
pub const MAX_SIGNALS: usize = 12;

/// One row of a wayside import: `None` = column absent (leave as is), `Some(None)` = empty
/// cell (clear).
fn cell<'a>(f: &[&'a str], col: Option<usize>) -> Option<Option<&'a str>> {
    col.map(|i| f.get(i).map(|s| s.trim()).filter(|s| !s.is_empty()))
}

impl Db {
    /// Read a wayside TSV (see docs/technical/itc.md): `wiu` (or `wiu_address`), and any of `name`,
    /// `subdivision`, `milepost`, `lat`, `lon`, `position_source`, `position_confidence`,
    /// `position_error_m`, `switches`, `signals`, `layout_status`, `signal_directions`. An empty
    /// cell clears the field, an absent column leaves it. A wayside not heard yet gets a row. A
    /// changed layout re-reads that wayside's history, changed signal directions build all train
    /// records again. A bad `signal_directions` cell refuses the whole file. Returns (rows
    /// applied, waysides new to the hub, rows skipped).
    pub fn import_waysides(&mut self, tsv: &str, now_ms: i64) -> Result<(usize, usize, usize)> {
        let mut lines = tsv
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'));
        let Some(head) = lines.next() else {
            return Ok((0, 0, 0));
        };
        let cols: Vec<&str> = head.split('\t').map(str::trim).collect();
        let col = |n: &str| cols.iter().position(|c| *c == n);
        let Some(cw) = col("wiu").or(col("wiu_address")) else {
            anyhow::bail!("the TSV needs the column wiu");
        };
        let text = [
            "name",
            "subdivision",
            "position_source",
            "position_confidence",
        ];
        let real = ["milepost", "lat", "lon", "position_error_m"];
        let (csw, csig, cls) = (col("switches"), col("signals"), col("layout_status"));
        let tx = self.conn.transaction()?;
        let cdir = col("signal_directions");
        let mut turned = false;
        let (mut ok, mut new, mut skip) = (0, 0, 0);
        'rows: for (n, l) in lines.enumerate() {
            let f: Vec<&str> = l.split('\t').collect();
            let wiu = f.get(cw).map(|s| s.trim()).unwrap_or("");
            if wiu.len() != 12 || !wiu.starts_with('7') || !wiu.bytes().all(|b| b.is_ascii_digit())
            {
                skip += 1;
                continue;
            }
            let directions = match cell(&f, cdir) {
                Some(Some(s)) => {
                    let d = crate::train_model::parse_signal_directions(s)
                        .map_err(|e| anyhow::anyhow!("row {}: signal_directions {e}", n + 1))?;
                    let text = crate::train_model::signal_directions_text(&d);
                    Some(Some(text).filter(|t| !t.is_empty()))
                }
                Some(None) => Some(None),
                None => None,
            };
            let mut reals = Vec::new();
            for k in real {
                let v = cell(&f, col(k));
                let parsed = match v {
                    Some(Some(s)) => match s.trim_start_matches('~').parse::<f64>() {
                        Ok(x) if x.is_finite() => Some(Some(x)),
                        _ => {
                            skip += 1;
                            continue 'rows;
                        }
                    },
                    Some(None) => Some(None),
                    None => None,
                };
                reals.push((k, parsed));
            }
            let lat_ok = reals.iter().all(|(k, v)| match (k, v) {
                (&"lat", Some(Some(x))) => x.abs() <= 90.0,
                (&"lon", Some(Some(x))) => x.abs() <= 180.0,
                _ => true,
            });
            // layout: both counts, or both empty (clears the override), or both columns absent
            let layout: Option<Option<Layout>> =
                match (cell(&f, csw).flatten(), cell(&f, csig).flatten()) {
                    (Some(a), Some(b)) => match (a.parse::<usize>(), b.parse::<usize>()) {
                        (Ok(a), Ok(b)) if a <= 8 && (1..=MAX_SIGNALS).contains(&b) => {
                            Some(Some(Layout::new(a, b)))
                        }
                        _ => {
                            skip += 1;
                            continue;
                        }
                    },
                    (None, None) => (csw.is_some() || csig.is_some()).then_some(None),
                    _ => {
                        skip += 1;
                        continue;
                    }
                };
            let status = match cell(&f, cls).flatten() {
                None | Some("confirmed") | Some("inferred") => {
                    cell(&f, cls).flatten().unwrap_or("inferred")
                }
                Some(_) => {
                    skip += 1;
                    continue;
                }
            };
            if !lat_ok {
                skip += 1;
                continue;
            }
            let num = |r: std::ops::Range<usize>| wiu[r].parse::<i64>().unwrap_or(0);
            let inserted = tx
                .prepare_cached(
                    "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(wiu) DO NOTHING",
                )?
                .execute(params![wiu, num(1..4), num(4..7), num(7..10), num(10..12)])?;
            new += inserted;
            for k in text {
                if let Some(v) = cell(&f, col(k)) {
                    tx.execute(
                        &format!("UPDATE itc_waysides SET {k} = ?2 WHERE wiu = ?1"),
                        params![wiu, v],
                    )?;
                }
            }
            for (k, v) in reals {
                if let Some(v) = v {
                    tx.execute(
                        &format!("UPDATE itc_waysides SET {k} = ?2 WHERE wiu = ?1"),
                        params![wiu, v],
                    )?;
                }
            }
            if let Some(mp) = cell(&f, col("milepost")) {
                let c = mp.filter(|m| m.starts_with('~')).map(|_| "inferred");
                tx.execute(
                    "UPDATE itc_waysides SET milepost_c = ?2 WHERE wiu = ?1",
                    params![wiu, c],
                )?;
            }
            if let Some(l) = layout {
                let old: (Option<String>, Option<String>) = tx.query_row(
                    "SELECT layout_override, layout_override_c FROM itc_waysides WHERE wiu = ?1",
                    [wiu],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let new_v = (l.map(layout_text), l.map(|_| status.to_owned()));
                if old != new_v {
                    tx.execute(
                        "UPDATE itc_waysides SET layout_override = ?2, layout_override_c = ?3 WHERE wiu = ?1",
                        params![wiu, new_v.0, new_v.1],
                    )?;
                    redecode_wayside(&tx, wiu)?;
                }
            }
            if let Some(d) = directions {
                turned |= tx.execute(
                    "UPDATE itc_waysides SET signal_directions = ?2 WHERE wiu = ?1 AND signal_directions IS NOT ?2",
                    params![wiu, d],
                )? > 0;
            }
            tx.execute(
                "UPDATE itc_waysides SET imported_ms = ?2 WHERE wiu = ?1",
                params![wiu, now_ms],
            )?;
            ok += 1;
        }
        if turned {
            crate::train_model::line_data_changed(&tx)?;
        }
        tx.commit()?;
        Ok((ok, new, skip))
    }

    /// Read every wayside's history again (the code tables changed).
    pub fn redecode_waysides(&mut self) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let wius: Vec<String> = tx
            .prepare("SELECT wiu FROM itc_waysides")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for w in &wius {
            redecode_wayside(&tx, w)?;
        }
        tx.commit()?;
        Ok(wius.len())
    }
}

#[cfg(test)]
mod rebuild_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const GAP: i64 = 600_000;

    pub(crate) fn db() -> Db {
        let mut d = Db::open(":memory:", 120_000).unwrap();
        d.itc_model_prepare().unwrap();
        d
    }

    fn radios(kind: &str, base: &str, loco: &str) -> Value {
        json!({"kind": kind, "radios": {"v": [
            {"id": base, "kind": "base", "offset": 0},
            {"id": loco, "kind": "locomotive", "railroad": "up", "offset": 12}], "c": "confirmed"}})
    }

    fn pkt(ts: i64, link_type: i64, fields: Value) -> Value {
        let t = chrono::DateTime::from_timestamp_millis(ts)
            .unwrap()
            .to_rfc3339();
        json!({"schema": 1, "type": "itc_packet", "time": t, "channel_hz": 220712500, "mode": "FR",
               "link_type": link_type, "len": 20, "payload": "00", "fields": fields})
    }

    fn unicast(src: &str, dst: &str, loco: Option<(&str, &str)>) -> Value {
        let mut f = json!({"kind": "unicast", "src": {"v": src, "c": "probable"},
                           "dst": {"v": dst, "c": "probable"}});
        if let Some((radio, num)) = loco {
            f["loco"] = json!({"v": {"radio": radio, "railroad": "xx", "number": num,
                                     "address": format!("l.xx.xx+{num}")}, "c": "probable"});
        }
        f
    }

    pub(crate) fn feed(d: &mut Db, ts: i64, ty: i64, f: Value) {
        d.insert_itc_packet_model(ts, ts, &pkt(ts, ty, f), true, GAP, &mut Vec::new())
            .unwrap();
    }

    #[test]
    fn bindings_keep_their_time_ranges() {
        let mut d = db();
        feed(
            &mut d,
            1_000,
            0x70,
            unicast("48aa01", "49aaaa", Some(("49aaaa", "100"))),
        );
        feed(
            &mut d,
            5_000,
            0x70,
            unicast("49aaaa", "48aa01", Some(("49aaaa", "100"))),
        );
        // the radio later carries another number: a new row, the old one is kept
        feed(
            &mut d,
            9_000,
            0x70,
            unicast("48aa01", "49aaaa", Some(("49aaaa", "200"))),
        );
        // and the old number turns up on another radio
        feed(
            &mut d,
            9_500,
            0x70,
            unicast("48aa01", "49bbbb", Some(("49bbbb", "100"))),
        );
        let locos = d.itc_locos().unwrap();
        let rows: Vec<(String, String, i64, i64)> = locos
            .iter()
            .map(|l| {
                (
                    l["radio_id"].as_str().unwrap().into(),
                    l["number"].as_str().unwrap().into(),
                    l["first_ms"].as_i64().unwrap(),
                    l["last_ms"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("49bbbb".into(), "100".into(), 9_500, 9_500),
                ("49aaaa".into(), "200".into(), 9_000, 9_000),
                ("49aaaa".into(), "100".into(), 1_000, 5_000)
            ]
        );
        assert_eq!(
            d.itc_binding_in("49aaaa", 3_000, 3_000)
                .unwrap()
                .unwrap()
                .number,
            "100"
        );
        assert_eq!(
            d.itc_binding_in("49aaaa", 9_200, 9_200)
                .unwrap()
                .unwrap()
                .number,
            "200"
        );
        // a sighting before the first binding gets the first one
        assert_eq!(
            d.itc_binding_in("49aaaa", 10, 10).unwrap().unwrap().number,
            "100"
        );
        // an import that agrees extends the range and adds its source; one that disagrees is a new row
        let tsv = "radio\taddress\tpackets\tfirst_utc\tlast_utc\n\
                   49aaaa\tl.xx.xx+200\t3\t1970-01-01T00:00:08Z\t1970-01-01T00:00:12Z\n\
                   49cccc\tl.xx.xx+300.mdm\t1\t1970-01-01T00:00:01Z\t1970-01-01T00:00:01Z\n\
                   zzzz\tl.xx.xx+1\t1\t\t\n# a comment\n";
        assert_eq!(d.import_locos(tsv, 0).unwrap(), (1, 1, 1));
        let b = d.itc_binding_in("49aaaa", 9_200, 9_200).unwrap().unwrap();
        assert_eq!(
            (b.first_ms, b.last_ms, b.source.as_str()),
            (8_000, 12_000, "live,import")
        );
        assert_eq!(
            d.itc_binding_in("49cccc", 0, 0).unwrap().unwrap().number,
            "300"
        );
    }

    /// Two locomotives with one radio ID: their messages alternate for as long as both are near.
    #[test]
    fn two_numbers_on_one_radio_make_two_rows() {
        const MIN: i64 = 60_000;
        let mut d = db();
        let say = |d: &mut Db, ts: i64, n: &str| {
            feed(
                d,
                ts,
                0x70,
                unicast("49aaaa", "48aa01", Some(("49aaaa", n))),
            )
        };
        let rows = |d: &Db| -> Vec<(String, i64, i64, i64)> {
            let mut v: Vec<_> = d
                .itc_locos()
                .unwrap()
                .iter()
                .map(|l| {
                    let i = |k: &str| l[k].as_i64().unwrap();
                    (
                        l["number"].as_str().unwrap().to_owned(),
                        i("first_ms") / MIN,
                        i("last_ms") / MIN,
                        i("packets"),
                    )
                })
                .collect();
            v.sort_by_key(|r| r.1);
            v
        };
        // an earlier number, then a trip with two numbers
        say(&mut d, 0, "300");
        let day = 1_440;
        for i in 0..20 {
            say(&mut d, (day + 2 * i) * MIN, "100");
            say(&mut d, (day + 2 * i + 1) * MIN, "200");
            // the number that Live and the visits show does not change with each message
            if i > 0 {
                let v = d.open_visits(0).unwrap();
                assert_eq!(v[0].number.as_deref(), Some("100"), "message {i}");
                let v = d.itc_visits(None, None, None, 1, 1).unwrap();
                assert_eq!(v[0]["loco"]["number"], "100");
            }
        }
        assert_eq!(
            rows(&d),
            [
                ("300".into(), 0, 0, 1),
                ("100".into(), day, day + 38, 20),
                ("200".into(), day + 1, day + 39, 20)
            ]
        );
        // two days later one of them comes back alone: it is the number at that time
        say(&mut d, 3 * day * MIN, "200");
        assert_eq!(rows(&d).len(), 3);
        let v = d.open_visits(0).unwrap();
        assert_eq!(v[0].number.as_deref(), Some("200"));
        let at = |ts: i64| d.itc_binding_in("49aaaa", ts, ts).unwrap().unwrap().number;
        assert_eq!(at(5 * MIN), "300");
        assert_eq!(at((day + 20) * MIN), "100");
        assert_eq!(at(3 * day * MIN), "200");
    }

    /// Rows that an older version stored, one for each change, are read as one row for each number.
    #[test]
    fn stored_changes_are_read_together() {
        let mut d = db();
        for i in 0..30 {
            d.conn
                .execute(
                    "INSERT INTO itc_locos (radio_id, railroad, number, address, first_ms, last_ms, packets, source)
                     VALUES ('49aaaa', 'xx', ?1, 'l.xx.xx+' || ?1, ?2, ?2, 2, 'live')",
                    params![["100", "200"][i % 2], 1_000 * i as i64],
                )
                .unwrap();
        }
        let read = |d: &Db| -> Vec<(String, i64, i64, i64)> {
            d.itc_loco("49aaaa", 10).unwrap().unwrap()["bindings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| {
                    let i = |k: &str| b[k].as_i64().unwrap();
                    let n = b["number"].as_str().unwrap().to_owned();
                    (n, i("first_ms"), i("last_ms"), i("packets"))
                })
                .collect()
        };
        feed(
            &mut d,
            30_000,
            0x70,
            unicast("49aaaa", "48aa01", Some(("49aaaa", "100"))),
        );
        assert_eq!(
            read(&d),
            [
                ("100".into(), 0, 30_000, 31),
                ("200".into(), 1_000, 29_000, 30)
            ]
        );
        assert_eq!(d.itc_locos().unwrap().len(), 2);
        // the stored rows stay
        let n: i64 = d
            .conn
            .query_row("SELECT COUNT(*) FROM itc_locos", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 30);
    }

    /// The radio is heard before it gives its number: the visit gets the number that it gave in the
    /// visit, not the one of the trip before.
    #[test]
    fn a_visit_has_the_number_that_was_heard_in_it() {
        const H: i64 = 3_600_000;
        let mut d = db();
        let say = |d: &mut Db, ts: i64, n: Option<&str>| {
            feed(
                d,
                ts,
                0x70,
                unicast("48aa01", "49aaaa", n.map(|n| ("49aaaa", n))),
            )
        };
        say(&mut d, 0, Some("100"));
        say(&mut d, 48 * H, None);
        let now = |d: &Db| {
            let v = d.itc_visits(None, None, None, 1, 1).unwrap();
            let o = d.open_visits(0).unwrap();
            assert_eq!(v[0]["loco"]["number"].as_str(), o[0].number.as_deref());
            o[0].number.clone().unwrap()
        };
        assert_eq!(now(&d), "100");
        say(&mut d, 48 * H + 60_000, Some("200"));
        assert_eq!(now(&d), "200");
    }

    /// Radio IDs outside the known prefixes: bases are learned from what only a base sends.
    #[test]
    fn unknown_prefixes_are_learned() {
        let parsed = |ty: i64, h: &str| crate::itc_store::parse_fields(ty, &unhex(h));
        let sightings = |d: &Db| -> Vec<(String, Option<String>)> {
            d.conn
                .prepare("SELECT radio_id, base_id FROM itc_sightings ORDER BY rowid")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let qstat = "21bb0238aa01000000";
        let mut d = db();
        // the base is not known yet: the remote counts, with no base
        feed(&mut d, 0, 1, parsed(1, qstat));
        // neither end known: nothing
        feed(&mut d, 1, 0x70, unicast("21bb02", "38aa01", None));
        assert_eq!(sightings(&d), [("21bb02".into(), None)]);
        // two CNTL teach it (one could be a damaged packet)
        let cntl = "38aa0107000400 00c1000000 21bb0204".replace(' ', "");
        let empty = "38aa0106000000 00c0000000".replace(' ', "");
        feed(&mut d, 2, 5, parsed(5, &empty));
        assert!(!known_base(&d.conn, "38aa01").unwrap());
        feed(&mut d, 2, 5, parsed(5, &cntl));
        feed(&mut d, 3, 1, parsed(1, qstat));
        for (i, (s, t)) in [("38aa01", "21bb03"), ("21bb03", "38aa01")]
            .into_iter()
            .enumerate()
        {
            feed(
                &mut d,
                4 + i as i64,
                0x70,
                unicast(s, t, Some(("21bb03", "7"))),
            );
        }
        let b = || Some("38aa01".to_string());
        assert_eq!(
            sightings(&d)[1..],
            [
                ("21bb02".into(), b()),
                ("21bb02".into(), b()),
                ("21bb03".into(), b())
            ]
        );
        assert_eq!(d.itc_visits(None, None, None, 1, 10).unwrap().len(), 1);
        // a number is never bound to a base
        feed(
            &mut d,
            9,
            0x70,
            unicast("38aa01", "21bb04", Some(("38aa01", "8"))),
        );
        assert_eq!(d.itc_locos().unwrap().len(), 1);
        // a CNTL that does not agree with the layout teaches nothing
        feed(
            &mut d,
            10,
            5,
            parsed(5, &cntl.replace("38aa01", "39aa01")[..30]),
        );
        assert!(!known_base(&d.conn, "39aa01").unwrap());
        assert!(known_base(&d.conn, "38aa01").unwrap());
    }

    /// A radio ID that suggests a road number: shown as inferred, stored nowhere, gone with the address.
    #[test]
    fn inferred_numbers_are_shown_but_not_stored() {
        let m = 60_000;
        let (base, me, other) = ("48aa01", "2932ea", "21bb01"); // 2932ea = 2700010
        let mut d = db();
        for i in 0..2 {
            feed(&mut d, i * m, 5, radios("cntl", base, me));
            feed(&mut d, i * m, 5, radios("cntl", base, other));
        }
        let live = |d: &Db| {
            d.live_now(4 * m, None, None, crate::active::APPROACH_MAX_MI)
                .unwrap()
                .1
        };
        assert!(live(&d).is_empty(), "two sightings are too few");
        feed(&mut d, 2 * m, 5, radios("cntl", base, me));
        feed(&mut d, 2 * m, 5, radios("cntl", base, other));

        let l = live(&d);
        assert_eq!(l.len(), 1, "{l:#?}");
        assert_eq!(l[0]["radio_id"], me);
        assert_eq!(
            l[0]["inferred"],
            json!({"railroad": "csxt", "number": "10"})
        );
        assert!(l[0]["number"].is_null() && l[0]["visit_id"].is_null());
        let e = d.equipment_locos(4 * m, GAP).unwrap();
        assert_eq!(e["locos"], json!([]));
        assert_eq!(e["without_number"].as_array().unwrap().len(), 1);
        assert_eq!(e["without_number"][0]["inferred"]["number"], "10");
        assert_eq!(e["without_number"][0]["now"]["base_id"], base);
        let one = d.equipment_loco(me, 10, 4 * m, GAP).unwrap().unwrap();
        assert_eq!(one["inferred"]["railroad"], "csxt");
        assert_eq!(one["visits"][0]["sightings"], 3);
        // nothing stored: no binding, no locomotive visit
        assert!(d.itc_locos().unwrap().is_empty());
        assert!(d.itc_visits(None, None, None, 1, 10).unwrap().is_empty());

        // the decoded number wins, also when it is another one
        feed(&mut d, 3 * m, 0x70, unicast(me, base, Some((me, "77"))));
        let l = live(&d);
        assert_eq!(l.len(), 1, "{l:#?}");
        assert_eq!(l[0]["number"], "77");
        assert!(l[0].get("inferred").is_none());
        let e = d.equipment_locos(4 * m, GAP).unwrap();
        assert_eq!(e["without_number"], json!([]));
        assert_eq!(e["locos"][0]["number"], "77");
        let one = d.equipment_loco(me, 10, 4 * m, GAP).unwrap().unwrap();
        assert!(one.get("inferred").is_none());
        assert_eq!(one["visits"][0]["start_ms"], 0);
    }

    /// Radios with an unknown prefix: a visit only for one whose own address is a locomotive's.
    #[test]
    fn unknown_prefix_visits_need_a_locomotive_address() {
        let m = 60_000;
        let form = |src: &str, dst: &str, form: Value| {
            let mut f = unicast(src, dst, None);
            f["network"] = json!({"src": {"v": src}, "dst": {"v": dst}, "form": form});
            f
        };
        let hs = |radio: &str, a: &str| {
            json!({"form": "handshake", "radio": {"v": radio},
            "address": {"v": a}, "truncated": true})
        };
        let ad = |from: &str, to: &str| {
            json!({"form": "addressed", "src": {"v": from},
            "dst": {"v": to}, "truncated": true})
        };
        let (base, me) = ("48aa01", "21bb01");
        // (the message, whether it shows that `me` is a locomotive)
        let cases = [
            (form(me, base, hs(me, "l.xx.xx+1")), true),
            (form(me, base, ad("l.xx", "b.xx")), true),
            (form(base, me, ad("b.xx", "l.xx.xx+17")), true),
            // the base gives its own address, or an empty one
            (form(base, me, hs(base, "b.xx")), false),
            (form(base, me, hs(base, "")), false),
            // a wayside, a cut that leaves nothing sure, a file name
            (form(me, base, hs(me, "w.xx.999100")), false),
            (form(me, base, ad("l", "b.xx")), false),
            (form(me, base, ad("c.l.xx", "b.xx")), false),
            // a message to a locomotive says nothing about the radio that sends it
            (form(me, base, ad("w.xx.999100", "l.xx.xx+17")), false),
            (form(me, base, ad("l.xx.xx+18", "l.xx.xx+17")), false),
            // another radio's handshake
            (form(me, base, hs("21bb09", "l.xx.xx+1")), false),
            (unicast(me, base, None), false),
        ];
        for (f, loco) in cases {
            let mut d = db();
            for i in 0..3 {
                feed(&mut d, i * m, 5, radios("cntl", base, me));
            }
            assert!(d.itc_visits(None, None, None, 1, 10).unwrap().is_empty());
            let mut events = Vec::new();
            d.insert_itc_packet_model(
                3 * m,
                3 * m,
                &pkt(3 * m, 0x70, f.clone()),
                true,
                GAP,
                &mut events,
            )
            .unwrap();
            let v = d.itc_visits(None, None, None, 1, 10).unwrap();
            assert_eq!(v.len(), loco as usize, "{f}");
            assert_eq!(events.len(), loco as usize, "{f}");
            if !loco {
                continue;
            }
            // from its first packet on, and nothing is made up for the number
            assert_eq!(
                (&v[0]["radio_id"], &v[0]["start_ms"], &v[0]["sightings"]),
                (&json!(me), &json!(0), &json!(4))
            );
            assert!(v[0]["loco"].is_null(), "{v:?}");
            assert_eq!(events[0]["event"], "visit");
            assert_eq!(events[0]["visit_id"], v[0]["id"]);
            assert!(events[0]["number"].is_null());
            // the same visit takes the number later
            feed(&mut d, 4 * m, 0x70, unicast(me, base, Some((me, "17"))));
            let w = d.itc_visits(None, None, None, 1, 10).unwrap();
            assert_eq!(w.len(), 1);
            assert_eq!(w[0]["id"], v[0]["id"]);
            assert_eq!(w[0]["loco"]["number"], "17");
            assert_eq!(w[0]["sightings"], 5);
        }
        // a base with an unknown prefix never becomes a locomotive
        let mut d = db();
        let cntl0 = json!({"kind": "cntl", "grants": {"v": []}, "radios": {"v": [
            {"id": "38aa01", "kind": "base", "offset": 0}]}});
        feed(&mut d, 0, 5, cntl0.clone());
        feed(&mut d, 1, 5, cntl0);
        feed(&mut d, 2, 0x70, form("38aa01", me, ad("l.xx.xx+1", "b.xx")));
        assert!(d.itc_visits(None, None, None, 1, 10).unwrap().is_empty());
        // an import names a radio that is here now
        let mut d = db();
        feed(&mut d, 0, 5, radios("cntl", base, me));
        d.import_locos("radio\taddress\n21bb01\tl.xx.xx+5\n", 0)
            .unwrap();
        feed(&mut d, m, 5, radios("cntl", base, me));
        let v = d.itc_visits(None, None, None, 1, 10).unwrap();
        assert_eq!((v.len(), &v[0]["sightings"]), (1, &json!(2)));
        // retention
        assert!(d.prune_itc_model(m + 1).unwrap() > 0);
        assert!(d.itc_visits(None, None, None, 1, 10).unwrap().is_empty());
    }

    /// The hub reads the radios of a fredd before and after the change of the names of the kinds.
    #[test]
    fn radio_kinds_of_an_older_fredd() {
        let model = |loco: Value, wayside: Value, other: Value| {
            let mut d = db();
            for (i, base) in ["48aa01", "38aa01"].iter().enumerate() {
                let mut v = vec![json!({"id": base, "kind": "base", "offset": 0})];
                for (k, (id, more)) in [("49aaaa", &loco), ("4c21aa", &wayside), ("21bb02", &other)]
                    .into_iter()
                    .enumerate()
                {
                    let mut r = more.clone();
                    r["id"] = json!(id);
                    r["offset"] = json!(12 + 4 * k);
                    v.push(r);
                }
                let f = json!({"kind": "cntl", "radios": {"v": v, "c": "confirmed"}});
                feed(&mut d, i as i64, 5, f);
            }
            let sightings: Vec<(String, Option<String>, i64)> = d
                .conn
                .prepare("SELECT radio_id, base_id, n FROM itc_sightings ORDER BY 1, 2")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            (sightings, d.itc_visits(None, None, None, 1, 10).unwrap())
        };
        let old = model(
            json!({"kind": "up_loco"}),
            json!({"kind": "up_wayside"}),
            json!({"kind": "other"}),
        );
        let new = model(
            json!({"kind": "locomotive", "railroad": "up"}),
            json!({"kind": "wayside", "railroad": "up"}),
            json!({"kind": "unknown"}),
        );
        assert_eq!((old.0.len(), old.1.len()), (6, 1));
        assert_eq!(old, new);
    }

    #[test]
    fn visits_split_on_the_gap_and_follow_the_handover() {
        let mut d = db();
        let (a, b) = ("48aa01", "48aa02");
        let m = 60_000;
        feed(&mut d, 0, 5, radios("cntl", a, "49aaaa"));
        feed(&mut d, m, 5, radios("cntl", a, "49aaaa"));
        // one CNTL from the other base does not move it ...
        feed(&mut d, 2 * m, 5, radios("cntl", b, "49aaaa"));
        feed(&mut d, 3 * m, 5, radios("cntl", a, "49aaaa"));
        // ... an ACQ does at once
        feed(&mut d, 4 * m, 4, radios("acq", b, "49aaaa"));
        feed(&mut d, 5 * m, 5, radios("cntl", b, "49aaaa"));
        // three CNTL in a row from the first base move it back, from the first of them
        for i in 6..9 {
            feed(&mut d, i * m, 5, radios("cntl", a, "49aaaa"));
        }
        // wayside radios get sightings but no visits
        feed(
            &mut d,
            9 * m,
            1,
            json!({"kind": "qstat", "radios": {"v": [
            {"id": a, "offset": 0}, {"id": "4c2101", "offset": 3}], "c": "confirmed"}}),
        );
        // after a gap longer than the setting: a new visit
        feed(&mut d, 30 * m, 5, radios("cntl", b, "49aaaa"));
        let v = d.itc_visits(None, None, None, 1, 10).unwrap();
        assert_eq!(v.len(), 2, "{v:#?}");
        assert_eq!(
            (v[1]["start_ms"].as_i64(), v[1]["end_ms"].as_i64()),
            (Some(0), Some(8 * m))
        );
        assert_eq!(v[1]["sightings"], 9);
        let hand: Vec<(&str, i64, &str)> = v[1]["bases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["base_id"].as_str().unwrap(),
                    s["start_ms"].as_i64().unwrap(),
                    s["via"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            hand,
            [(a, 0, "cntl"), (b, 4 * m, "acq"), (a, 6 * m, "cntl")]
        );
        assert_eq!(v[0]["bases"][0]["base_id"], b);
        let n: i64 = d
            .conn
            .query_row(
                "SELECT SUM(n) FROM itc_sightings WHERE radio_id = '4c2101'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
        // min_sightings filters one-off radios (IDs found by prefix can be false)
        assert_eq!(d.itc_visits(None, None, None, 3, 10).unwrap().len(), 1);
        // retention drops old visits and sightings, keeps locomotives
        d.prune_itc_model(20 * m).unwrap();
        assert_eq!(d.itc_visits(None, None, None, 1, 10).unwrap().len(), 1);
    }

    pub(crate) fn wsm_at(wiu: &str, status: &str) -> Value {
        let n = |r: std::ops::Range<usize>| wiu[r].parse::<i64>().unwrap();
        json!({"kind": "wayside", "address": {"v": wiu, "c": "confirmed"},
               "railroad": {"v": n(1..4), "c": "confirmed"}, "line": {"v": n(4..7), "c": "confirmed"},
               "group": {"v": n(7..10), "c": "confirmed"}, "ss": {"v": n(10..12), "c": "confirmed"},
               "status": {"v": status, "c": "confirmed"}, "devices": {"v": [], "c": "unknown"}})
    }
    fn wsm(status: &str) -> Value {
        wsm_at("780299901203", status)
    }
    /// Status bytes as sent: switch pairs (received order, 0b01 = normal), then 5-bit codes
    /// lowest bit first, MSB-first stream, zero padded.
    pub(crate) fn status(switches: &[u8], codes: &[u8]) -> String {
        let mut bits = Vec::new();
        for s in switches {
            bits.extend([s >> 1 & 1, s & 1]);
        }
        for c in codes {
            bits.extend((0..5).map(|j| c >> j & 1));
        }
        while bits.len() % 8 != 0 {
            bits.push(0);
        }
        bits.chunks(8)
            .map(|b| format!("{:02x}", b.iter().fold(0u8, |v, x| v << 1 | x)))
            .collect()
    }

    #[test]
    fn status_helper_matches_real_bytes() {
        assert_eq!(status(&[1], &[15, 15, 15]), "7def00");
        assert_eq!(status(&[1], &[30, 30, 30]), "5ef780");
        assert_eq!(status(&[], &[14, 14]), "7380");
    }

    #[test]
    fn wayside_bursts_are_counted() {
        let mut d = db();
        let a = status(&[], &[3, 3]);
        let b = status(&[], &[3, 15]);
        let c = status(&[], &[3, 8]);
        feed(&mut d, 0, 0x33, wsm(&a)); // a keepalive
                                        // a change heard as it happened: every 4 s for 120 s, each also as 0x34 0.2 s later
                                        // (one transmission), then a keepalive 15 min on (outside the burst)
        let t = 600_000;
        for k in 0..31 {
            feed(&mut d, t + k * 4_000, 0x33, wsm(&b));
            feed(&mut d, t + k * 4_000 + 200, 0x34, wsm(&b));
        }
        feed(&mut d, t + 1_020_000, 0x33, wsm(&b));
        // a change first heard in a single packet (its burst missed)
        feed(&mut d, t + 1_500_000, 0x33, wsm(&c));
        type Row = (i64, Option<i64>, Option<i64>, Option<i64>);
        let rows: Vec<Row> = d
            .conn
            .prepare(
                "SELECT ts_ms, prev_ms, burst_n, burst_ms FROM itc_wayside_changes ORDER BY ts_ms",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (0, None, Some(1), Some(0)),
                (t, Some(0), Some(31), Some(t + 120_000)),
                (
                    t + 1_500_000,
                    Some(t + 1_020_000),
                    Some(1),
                    Some(t + 1_500_000)
                ),
            ]
        );
    }

    #[test]
    fn wayside_state_changes_are_recorded() {
        let mut d = db();
        let a = status(&[1], &[15, 3, 15]);
        let b = status(&[2], &[15, 21, 15]);
        feed(&mut d, 1_000, 0x34, wsm(&a));
        feed(&mut d, 2_000, 0x34, wsm(&a));
        feed(&mut d, 3_000, 0x33, wsm(&b));
        // an older message (a late relay) does not change the state
        feed(&mut d, 2_500, 0x34, wsm(&a));
        let w = d.itc_wayside("780299901203", None, 10).unwrap().unwrap();
        assert_eq!(
            (w["messages"].as_i64(), w["changes"].as_i64()),
            (Some(4), Some(1))
        );
        assert_eq!(
            (
                w["group"].as_i64(),
                w["since_ms"].as_i64(),
                w["status"].as_str()
            ),
            (Some(12), Some(3_000), Some(b.as_str()))
        );
        assert!(w["milepost"].is_null() && w["lat"].is_null());
        assert_eq!(w["layout"], json!({"switches": 1, "signals": 3}));
        assert_eq!(w["layout_c"], "inferred");
        // the unknown code stays a number with no aspect
        assert_eq!(w["devices"][2], json!({"device": "signal", "code": 21}));
        assert_eq!(
            w["devices"][1],
            json!({"device": "signal", "code": 15, "aspect": "stop", "c": "inferred"})
        );
        let h = w["history"].as_array().unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[1]["changed"], json!([]));
        assert_eq!(
            h[0]["changed"],
            json!([{"i": 0, "device": "switch", "from": 1, "to": 2, "from_name": "normal", "to_name": "reverse"},
                   {"i": 2, "device": "signal", "from": 3, "to": 21, "from_name": "clear"}])
        );
        assert_eq!(d.itc_waysides().unwrap().len(), 1);
        d.prune_itc_model(10_000).unwrap();
        let w = d.itc_wayside("780299901203", None, 10).unwrap().unwrap();
        assert!(w["history"].as_array().unwrap().is_empty() && w["status"] == b.as_str());
    }

    #[test]
    fn model_changes_make_live_events() {
        let mut d = db();
        let mut ev = Vec::new();
        let mut put = |d: &mut Db, ts: i64, ty: i64, f: Value| -> Vec<Value> {
            ev.clear();
            d.insert_itc_packet_model(ts, ts, &pkt(ts, ty, f), true, GAP, &mut ev)
                .unwrap();
            ev.clone()
        };
        let a = status(&[1], &[15, 3, 15]);
        let b = status(&[2], &[15, 21, 15]);
        // the first status and each change: a wayside event; a repeat: none
        let e = put(&mut d, 1_000, 0x34, wsm(&a));
        assert_eq!(e.len(), 1, "{e:?}");
        assert_eq!(
            (
                e[0]["kind"].as_str(),
                e[0]["wiu"].as_str(),
                e[0]["ms"].as_i64()
            ),
            (Some("wayside"), Some("780299901203"), Some(1_000))
        );
        assert!(put(&mut d, 2_000, 0x34, wsm(&a)).is_empty());
        let e = put(&mut d, 3_000, 0x33, wsm(&b));
        assert_eq!(e[0]["changed"][0]["to_name"], "reverse");
        assert_eq!(e[0]["devices"].as_array().unwrap().len(), 4);
        // a locomotive: visit start, its first number, a handover; plain sightings say nothing
        let m = 60_000;
        let e = put(&mut d, m, 5, radios("cntl", "48aa01", "49aaaa"));
        assert_eq!(
            (
                e[0]["kind"].as_str(),
                e[0]["event"].as_str(),
                e[0]["base"].as_str()
            ),
            (Some("loco"), Some("visit"), Some("48aa01"))
        );
        assert!(e[0]["number"].is_null());
        assert!(put(&mut d, 2 * m, 5, radios("cntl", "48aa01", "49aaaa")).is_empty());
        let e = put(
            &mut d,
            3 * m,
            0x0e,
            unicast("48aa01", "49aaaa", Some(("49aaaa", "4417"))),
        );
        let bind = e
            .iter()
            .find(|x| x["event"] == "binding")
            .expect("binding event");
        assert_eq!(
            (bind["number"].as_str(), bind["railroad"].as_str()),
            (Some("4417"), Some("xx"))
        );
        assert!(bind["visit_id"].is_i64(), "{bind}");
        let e = put(&mut d, 4 * m, 4, radios("acq", "48aa02", "49aaaa"));
        assert_eq!(
            (
                e[0]["event"].as_str(),
                e[0]["base"].as_str(),
                e[0]["number"].as_str()
            ),
            (Some("handover"), Some("48aa02"), Some("4417"))
        );
    }

    #[test]
    fn wayside_import_round_trip() {
        let mut d = db();
        feed(&mut d, 1_000, 0x34, wsm(&status(&[], &[14, 3])));
        let tsv = "# made-up waysides\n\
            wiu\tname\tsubdivision\tmilepost\tlat\tlon\tposition_source\tposition_confidence\tposition_error_m\tnotes\n\
            780299901203\tCP 12\tTest Sub\t~101.5\t45.5\t-120.25\tfra-crossings+osm\tmatched\t40\tx\n\
            780299901303\tCP 13\tTest Sub\t102.75\t45.51\t-120.26\t\t\t\t\n\
            123\tbad\t\t\t\t\t\t\t\t\n\
            780299901403\tbad lat\t\t1\t95\t0\t\t\t\t\n";
        assert_eq!(d.import_waysides(tsv, 5_000).unwrap(), (2, 1, 2));
        let w = d.itc_wayside("780299901203", None, 10).unwrap().unwrap();
        assert_eq!(
            (
                w["name"].as_str(),
                w["subdivision"].as_str(),
                w["milepost"].as_f64()
            ),
            (Some("CP 12"), Some("Test Sub"), Some(101.5))
        );
        assert_eq!(
            (w["lat"].as_f64(), w["lon"].as_f64()),
            (Some(45.5), Some(-120.25))
        );
        assert_eq!(w["position_source"], "fra-crossings+osm");
        assert_eq!(w["position_confidence"], "matched");
        assert_eq!(w["position_error_m"].as_f64(), Some(40.0));
        assert_eq!(w["imported_ms"].as_i64(), Some(5_000));
        // the live state is kept
        assert_eq!(w["messages"].as_i64(), Some(1));
        // a wayside not heard yet gets a row, with its address parts
        let n = d.itc_wayside("780299901303", None, 10).unwrap().unwrap();
        assert_eq!(
            (n["group"].as_i64(), n["messages"].as_i64()),
            (Some(13), Some(0))
        );
        assert!(n["position_source"].is_null() && n["status"].is_null());
        // empty cells clear, absent columns keep
        d.import_waysides("wiu\tname\tlat\n780299901203\t\t\n", 6_000)
            .unwrap();
        let w = d.itc_wayside("780299901203", None, 10).unwrap().unwrap();
        assert!(w["name"].is_null() && w["lat"].is_null());
        assert_eq!(w["milepost"].as_f64(), Some(101.5));
        // a wayside heard live but not in a file keeps empty fields
        feed(
            &mut d,
            2_000,
            0x34,
            wsm_at("780299909903", &status(&[], &[14, 3])),
        );
        let x = d.itc_wayside("780299909903", None, 10).unwrap().unwrap();
        assert!(x["name"].is_null() && x["lat"].is_null() && x["milepost"].is_null());
        assert!(d.import_waysides("name\nx\n", 0).is_err());
    }

    #[test]
    fn wayside_layout_override_rereads_history() {
        let mut d = db();
        let wiu = "780299905503";
        // 2 switches + 4 signals in 3 bytes: the 1+3 default does not fit, detection finds 2+4
        let a = status(&[1, 1], &[15, 15, 15, 15]);
        let b = status(&[1, 2], &[15, 15, 9, 15]);
        assert_eq!(a, "5f7bde");
        feed(&mut d, 1_000, 0x34, wsm_at(wiu, &a));
        feed(&mut d, 2_000, 0x34, wsm_at(wiu, &b));
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert_eq!(w["layout"], json!({"switches": 2, "signals": 4}));
        assert_eq!(w["layout_c"], "inferred");
        assert_eq!(w["devices"].as_array().unwrap().len(), 6);
        assert_eq!(w["devices"][4]["aspect"], "diverging");
        // an override (here a wrong one on purpose) re-reads current state and history
        let tsv = format!("wiu\tswitches\tsignals\tlayout_status\n{wiu}\t0\t4\tconfirmed\n");
        assert_eq!(d.import_waysides(&tsv, 3_000).unwrap(), (1, 0, 0));
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert_eq!(w["layout"], json!({"switches": 0, "signals": 4}));
        assert_eq!(w["layout_override"]["c"], "confirmed");
        // the statuses do not fit 0+4 (unused bits set): flagged
        assert_eq!(w["layout_c"], "mismatch");
        let h = w["history"].as_array().unwrap();
        assert!(h
            .iter()
            .all(|c| c["devices"].as_array().unwrap().len() == 4));
        // the right override: confirmed
        let tsv = format!("wiu\tswitches\tsignals\tlayout_status\n{wiu}\t2\t4\tconfirmed\n");
        d.import_waysides(&tsv, 4_000).unwrap();
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert_eq!(
            (
                w["layout_c"].as_str(),
                w["devices"].as_array().unwrap().len()
            ),
            (Some("confirmed"), 6)
        );
        let h = w["history"].as_array().unwrap();
        assert_eq!(
            h[0]["changed"],
            json!([{"i": 1, "device": "switch", "from": 1, "to": 2, "from_name": "normal", "to_name": "reverse"},
                   {"i": 4, "device": "signal", "from": 15, "to": 9, "from_name": "stop", "to_name": "diverging"}])
        );
        // both counts empty: the override is gone, detection again
        d.import_waysides(&format!("wiu\tswitches\tsignals\n{wiu}\t\t\n"), 5_000)
            .unwrap();
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert!(w["layout_override"].is_null());
        assert_eq!(w["layout_c"], "inferred");
        // one count without the other is skipped
        assert_eq!(
            d.import_waysides(&format!("wiu\tswitches\tsignals\n{wiu}\t1\t\n"), 0)
                .unwrap(),
            (0, 0, 1)
        );
    }

    #[test]
    fn a_new_status_that_rules_out_the_layout_rereads_history() {
        let mut d = db();
        let wiu = "780299906003";
        // 1+3 fits this status (and wins as the default for 3 bytes) ...
        feed(
            &mut d,
            1_000,
            0x34,
            wsm_at(wiu, &status(&[1], &[15, 15, 15])),
        );
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert_eq!(w["layout"], json!({"switches": 1, "signals": 3}));
        // ... until a status sets bits past the third signal; no layout fits both (2+4 would
        // read the first status's second switch as 11): unknown, the history read again
        feed(
            &mut d,
            2_000,
            0x34,
            wsm_at(wiu, &status(&[1, 1], &[15, 15, 15, 15])),
        );
        let w = d.itc_wayside(wiu, None, 10).unwrap().unwrap();
        assert!(w["layout"].is_null());
        assert_eq!(w["layout_c"], "unknown");
        let h = w["history"].as_array().unwrap();
        assert!(h
            .iter()
            .all(|c| c["devices"].as_array().unwrap().is_empty()));
    }

    #[test]
    fn code_table_change_rereads_history() {
        let mut d = db();
        d.itc_model_prepare().unwrap();
        feed(&mut d, 1_000, 0x34, wsm(&status(&[], &[14, 3])));
        feed(&mut d, 2_000, 0x34, wsm(&status(&[], &[1, 8])));
        // pretend the history was read with an older table that had other names
        d.conn
            .execute_batch(
                r#"UPDATE itc_wayside_changes SET devices = '[{"device":"signal","code":14,"aspect":"old"}]';
                   UPDATE itc_waysides SET devices = '[]';
                   UPDATE itc_model SET value = 0 WHERE key = 'codes';"#,
            )
            .unwrap();
        d.itc_model_prepare().unwrap();
        let w = d.itc_wayside("780299901203", None, 10).unwrap().unwrap();
        // code 1 is listed as unknown in the UP table: a number, no aspect
        assert_eq!(
            w["devices"],
            json!([{"device": "signal", "code": 1},
                   {"device": "signal", "code": 8, "aspect": "approach", "c": "inferred"}])
        );
        let h = w["history"].as_array().unwrap();
        assert_eq!(h[1]["devices"][0]["aspect"], "restricting");
        assert_eq!(
            h[0]["changed"][0],
            json!({"i": 0, "device": "signal", "from": 14, "to": 1, "from_name": "restricting"})
        );
    }

    #[test]
    fn catch_up_applies_stored_packets_once() {
        let mut d = db();
        for i in 0..5 {
            // catch-up parses the payload again: a real CNTL layout (base at 0, loco at 12)
            let mut m = pkt(i * 1000, 5, radios("cntl", "48aa01", "49aaaa"));
            m["payload"] = json!("48aa01fd00040000c100000049aaaa04");
            d.insert_itc_packet(i, i * 1000, &m).unwrap();
        }
        let (c, n) = d.itc_model_catch_up(0, 3, GAP).unwrap();
        assert_eq!((c, n), (3, 3));
        let (c, n) = d.itc_model_catch_up(c, 3, GAP).unwrap();
        assert_eq!((c, n), (5, 2));
        assert_eq!(d.itc_model_catch_up(c, 3, GAP).unwrap().1, 0);
        // the cursor survives a restart
        assert_eq!(d.itc_model_prepare().unwrap(), 5);
        let v = d.itc_visits(None, None, None, 1, 10).unwrap();
        assert_eq!(v[0]["sightings"], 5);
        let p = d
            .itc_packets(&crate::itc_store::PacketQuery {
                link_type: Some(5),
                id: Some("49aaaa"),
                before: Some(5),
                limit: 2,
                ..Default::default()
            })
            .unwrap()
            .items;
        assert_eq!(
            p.iter()
                .map(|p| p["id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [4, 3]
        );
    }

    /// FREDHUB_ITC_REPLAY = decoded rows (JSON lines: channel_hz, t, mode, type, len, ok,
    /// payload). Expectations come from `<file>.expect.json` beside it (private: real IDs):
    /// `{"radio", "loco": "<rr> <number>", "start", "handover": [{"from", "to", "at"}]}`.
    #[test]
    fn replay_decoded_rows() {
        let Ok(path) = std::env::var("FREDHUB_ITC_REPLAY") else {
            eprintln!("SKIP: FREDHUB_ITC_REPLAY not set");
            return;
        };
        let exp_path = std::env::var("FREDHUB_ITC_REPLAY_EXPECT")
            .unwrap_or_else(|_| path.trim_end_matches(".jsonl").to_owned() + ".expect.json");
        let exp: Value =
            serde_json::from_str(&std::fs::read_to_string(&exp_path).unwrap()).unwrap();
        let ms = |s: &Value| {
            chrono::DateTime::parse_from_rfc3339(s.as_str().unwrap())
                .unwrap()
                .timestamp_millis()
        };
        // FREDHUB_ITC_REPLAY_DB: keep the database in this (new) file, to try the API on it
        let mut d = match std::env::var("FREDHUB_ITC_REPLAY_DB") {
            Ok(f) => {
                let mut d = Db::open(&f, 120_000).unwrap();
                d.itc_model_prepare().unwrap();
                d
            }
            Err(_) => db(),
        };
        let t0 = std::time::Instant::now();
        let mut n = 0;
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let r: Value = serde_json::from_str(line).unwrap();
            let (Some(ty), Some(hex)) = (r["type"].as_u64(), r["payload"].as_str()) else {
                continue;
            };
            if r["ok"] != true || ty > 255 {
                continue;
            }
            let bytes: Vec<u8> = (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
                .collect();
            let fields =
                serde_json::to_value(fredhub_core::itc::link::parse(ty as u8, &bytes)).unwrap();
            // everything fredd sends, so stored sizes are realistic (tail and levels made up)
            let tail = if (1..=5).contains(&ty) || ty == 0x70 {
                ""
            } else {
                "a1b2c3d4"
            };
            let blocks = fredhub_core::itc::frame::blocks(r["len"].as_u64().unwrap_or(0) as usize);
            let msg = json!({"schema": 1, "type": "itc_packet", "time": r["t"], "stream_offset_s": 1234.5678,
                             "station": "my-station", "name": "itc", "channel_hz": r["channel_hz"],
                             "mode": r["mode"], "link_type": ty, "link_type_name": crate::itc::type_name(ty as i64),
                             "len": r["len"], "payload": hex, "tail": tail, "rs": vec![0; blocks],
                             "rs_corrected": 0, "sync_errors": r["sync_err"], "header_errors": 0,
                             "level_dbfs": -42.3, "freq_offset_hz": -54.1, "fields": fields});
            let ts = ms(&r["t"]);
            d.insert_itc_packet(ts, ts, &msg).unwrap();
            n += 1;
        }
        // as at start-up: the stored packets are applied by the catch-up job
        let mut cur = 0;
        loop {
            let (c, k) = d.itc_model_catch_up(cur, 5000, GAP).unwrap();
            cur = c;
            if k == 0 {
                break;
            }
        }
        eprintln!(
            "replay: {n} packets stored and applied in {:.1} s",
            t0.elapsed().as_secs_f64()
        );
        let locos = d.itc_locos().unwrap();
        let ws = d.itc_waysides().unwrap();
        let changes: i64 = ws.iter().map(|w| w["changes"].as_i64().unwrap()).sum();
        let all = d.itc_visits(None, None, None, 3, 1000).unwrap();
        eprintln!("replay: {} loco bindings, {} visits (3+ sightings), {} waysides, {changes} state changes",
                  locos.len(), all.len(), ws.len());
        let radio = exp["radio"].as_str().unwrap();
        let v = d.itc_visits(Some(radio), None, None, 1, 100).unwrap();
        for x in &v {
            let hand: Vec<String> = x["bases"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    let t =
                        chrono::DateTime::from_timestamp_millis(s["start_ms"].as_i64().unwrap())
                            .unwrap();
                    format!(
                        "{} {} ({}, {})",
                        t.format("%H:%M:%S"),
                        s["base_id"].as_str().unwrap(),
                        s["via"].as_str().unwrap(),
                        s["sightings"]
                    )
                })
                .collect();
            eprintln!(
                "replay: visit {} {} .. {}, {} sightings, handover: {}",
                x["loco"]["address"],
                x["start_ms"],
                x["end_ms"],
                x["sightings"],
                hand.join(" -> ")
            );
        }
        assert_eq!(v.len(), 1, "one visit for {radio}");
        let v = &v[0];
        let loco = format!(
            "{} {}",
            v["loco"]["railroad"].as_str().unwrap(),
            v["loco"]["number"].as_str().unwrap()
        );
        assert_eq!(loco, exp["loco"].as_str().unwrap());
        assert!((v["start_ms"].as_i64().unwrap() - ms(&exp["start"])).abs() <= 60_000);
        let bases = v["bases"].as_array().unwrap();
        for h in exp["handover"].as_array().unwrap() {
            let at = ms(&h["at"]);
            let i = bases
                .iter()
                .position(|s| {
                    s["base_id"] == h["to"] && (s["start_ms"].as_i64().unwrap() - at).abs() <= 5_000
                })
                .unwrap_or_else(|| panic!("no handover to {} at {}", h["to"], h["at"]));
            assert!(
                i > 0 && bases[i - 1]["base_id"] == h["from"],
                "handover from {}",
                h["from"]
            );
        }
    }
}
