//! Which HOT status requests are probably a second copy, sent again by a radio repeater.
//!
//! Inferred, not confirmed, and measured at one site only (32,358 HOT messages in 17 days). A status
//! request to the same unit often comes a second time 1.02 to 1.16 s later. The second copy nearly
//! always has the carrier offset of other second copies, while the first copies have many different
//! offsets. So one radio probably sends most second copies. The message has no bit that tells.
//!
//! The offset is not part of the rule: it drifts and jumps, and the time alone is enough.
//! Emergency commands are never marked: only a few pairs were heard, and they do not show the same.
//! The mark is worked out when a message is read, so nothing is stored and nothing is left out.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

/// Time from the message before to a probable repeat, ms (the end is not included).
const GAP_MS: std::ops::Range<i64> = 1_000..1_180;

/// `command_code` of a status request.
const STATUS_REQUEST: i64 = 0x55;

/// The id of the message that the stored HOT message `id` probably repeats: the last status request
/// before it to the same unit, from the same receiver, if the time between them fits.
pub fn probable_repeat_of(
    conn: &Connection,
    id: i64,
    ts_ms: i64,
    unit: i64,
    msg: &Value,
) -> rusqlite::Result<Option<i64>> {
    if msg["type"] != "hot" || msg["hot"]["command_code"].as_i64() != Some(STATUS_REQUEST) {
        return Ok(None);
    }
    let before: Option<(i64, i64)> = conn
        .prepare_cached(
            "SELECT id, ts_ms FROM frames
             WHERE unit_addr = ?1 AND ts_ms > ?2 AND ts_ms <= ?3 AND id < ?4 AND kind = 'hot'
               AND station IS ?5 AND json_extract(msg, '$.hot.command_code') = ?6
             ORDER BY ts_ms DESC, id DESC LIMIT 1",
        )?
        .query_row(
            params![
                unit,
                ts_ms - GAP_MS.end,
                ts_ms,
                id,
                msg["station"].as_str(),
                STATUS_REQUEST
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(before
        .filter(|(_, t)| GAP_MS.contains(&(ts_ms - t)))
        .map(|(id, _)| id))
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::raw::{query, RawQuery};
    use serde_json::{json, Value};

    fn hot(unit: i64, code: i64, station: &str) -> Value {
        json!({"schema":1,"type":"hot","station":station,"hot":{"unit_addr":unit,"command_code":code}})
    }

    /// Stores the messages; which one each probably repeats (its place in the list), live and as
    /// read again from `/api/raw/hot` and from the pass.
    fn marks(msgs: &[(i64, Value)]) -> Vec<Option<i64>> {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let live: Vec<_> = msgs
            .iter()
            .map(|(t, m)| db.insert(1_000_000 + t, m.clone()).unwrap())
            .collect();
        let page = query(&db, "hot", &RawQuery::default(), 5_000)
            .unwrap()
            .unwrap();
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), msgs.len(), "no message is left out");
        for (f, item) in live.iter().zip(items.iter().rev()) {
            assert_eq!(item["probable_repeat_of"].as_i64(), f.probable_repeat_of);
            // absent, not null, when it is not marked
            assert_eq!(
                item.get("probable_repeat_of").is_some(),
                f.probable_repeat_of.is_some()
            );
            let pass = db.pass_frames(f.pass_id).unwrap();
            let stored = pass.iter().find(|p| p.id == f.id).unwrap();
            assert_eq!(stored.probable_repeat_of, f.probable_repeat_of);
        }
        let pass = db.pass(live[0].pass_id).unwrap().unwrap();
        let same = live.iter().filter(|f| f.pass_id == pass.id).count();
        assert_eq!(pass.hot_frames, same as i64, "a repeat still counts");
        live.iter()
            .map(|f| f.probable_repeat_of.map(|id| id - live[0].id))
            .collect()
    }

    #[test]
    fn marks_the_second_status_request_in_the_time_window() {
        let m = || hot(11111, 0x55, "a");
        assert_eq!(marks(&[(0, m()), (1_100, m())]), [None, Some(0)]);
        // the edges
        assert_eq!(marks(&[(0, m()), (1_000, m())]), [None, Some(0)]);
        assert_eq!(marks(&[(0, m()), (1_179, m())]), [None, Some(0)]);
        // near misses
        assert_eq!(marks(&[(0, m()), (999, m())]), [None, None]);
        assert_eq!(marks(&[(0, m()), (1_180, m())]), [None, None]);
        // a repeat of a repeat: each follows the one just before
        assert_eq!(
            marks(&[(0, m()), (1_100, m()), (2_150, m())]),
            [None, Some(0), Some(1)]
        );
        // only the message just before counts, not an older one
        assert_eq!(
            marks(&[(0, m()), (600, m()), (1_100, m())]),
            [None, None, None]
        );
    }

    #[test]
    fn another_unit_command_or_receiver_is_no_repeat() {
        let first = (0, hot(11111, 0x55, "a"));
        for second in [
            hot(22222, 0x55, "a"),
            hot(11111, 0xAA, "a"),
            hot(11111, 0x55, "b"),
        ] {
            assert_eq!(marks(&[first.clone(), (1_100, second)]), [None, None]);
        }
        // two emergency commands, and two of an unknown code
        for code in [0xAA, 0x12] {
            let m = || hot(11111, code, "a");
            assert_eq!(marks(&[(0, m()), (1_100, m())]), [None, None]);
        }
    }

    #[test]
    fn a_page_that_starts_at_the_repeat_still_marks_it() {
        let mut db = Db::open(":memory:", 120_000).unwrap();
        let a = db.insert(1_000_000, hot(11111, 0x55, "a")).unwrap();
        db.insert(1_001_100, hot(11111, 0x55, "a")).unwrap();
        let q = RawQuery {
            limit: Some(1),
            ..Default::default()
        };
        let page = query(&db, "hot", &q, 5_000).unwrap().unwrap();
        assert_eq!(page["items"][0]["probable_repeat_of"], a.id);
    }
}
