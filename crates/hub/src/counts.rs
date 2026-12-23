//! How many messages are stored, for `/api/stats` and `/metrics`.
//!
//! To count all of them reads a whole index, which takes a second with some million ITC packets. So
//! the numbers are kept: the next question counts only the messages stored since the last one. After a
//! delete of old data they are counted again. Nothing of this is in the database.

use crate::db::{Db, Totals, CORROBORATED};
use anyhow::Result;
use rusqlite::params;
use std::collections::BTreeMap;

/// The messages counted up to the id `last` of their table, by kind or type.
#[derive(Debug, Clone)]
struct Counted<K> {
    last: i64,
    by: BTreeMap<K, i64>,
}

impl<K> Default for Counted<K> {
    fn default() -> Self {
        Counted {
            last: i64::MIN,
            by: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Counts {
    /// The number of deletes when they were counted.
    deletes: u64,
    frames: Counted<String>,
    probes: Counted<i64>,
    dpu: Counted<i64>,
    itc: Counted<i64>,
}

impl Counts {
    /// Stored ITC packets per link type, ascending type.
    pub fn itc_types(&self) -> Vec<(i64, i64)> {
        self.itc.by.iter().map(|(k, n)| (*k, *n)).collect()
    }
}

impl Db {
    /// Bring `c` up to date with this state of the database. `deletes`: how often old data was
    /// deleted; another number than before counts everything again.
    pub fn count(&self, c: &mut Counts, deletes: u64) -> Result<()> {
        if c.deletes != deletes {
            *c = Counts {
                deletes,
                ..Default::default()
            };
        }
        self.count_table(&mut c.frames, "frames", "kind")?;
        self.count_table(&mut c.probes, "probe_frames", "0")?;
        self.count_table(&mut c.dpu, "dpu_messages", "0")?;
        self.count_table(&mut c.itc, "itc_packets", "link_type")
    }

    fn count_table<K: Ord + rusqlite::types::FromSql>(
        &self,
        c: &mut Counted<K>,
        table: &str,
        key: &str,
    ) -> Result<()> {
        let last: Option<i64> =
            self.conn
                .query_row(&format!("SELECT MAX(id) FROM {table}"), [], |r| r.get(0))?;
        let Some(last) = last.filter(|l| *l > c.last) else {
            return Ok(());
        };
        // all of them: from the index with the key; only the new ones: from their ids
        let new = if c.last == i64::MIN {
            format!("SELECT {key}, COUNT(*) FROM {table} WHERE ?1 < ?2 GROUP BY 1")
        } else {
            format!(
                "SELECT {key} AS k, COUNT(*) FROM {table} WHERE id > ?1 AND id <= ?2 GROUP BY +k"
            )
        };
        let mut st = self.conn.prepare(&new)?;
        let mut rows = st.query(params![c.last, last])?;
        while let Some(r) = rows.next()? {
            *c.by.entry(r.get(0)?).or_default() += r.get::<_, i64>(1)?;
        }
        c.last = last;
        Ok(())
    }

    /// The totals of `/api/stats`, with the messages from `c`. The passes change after they are
    /// stored, so they are counted each time; there are few of them.
    pub fn totals_with(&self, c: &Counts) -> Result<Totals> {
        let n = |x: &Counted<i64>| x.by.values().sum();
        let kind = |k: &str| c.frames.by.get(k).copied().unwrap_or(0);
        Ok(self.conn.query_row(
            &format!(
                "SELECT COUNT(*), COUNT(DISTINCT unit_addr), (SELECT MAX(ts_ms) FROM frames)
                 FROM passes WHERE {CORROBORATED}"
            ),
            [],
            |r| {
                Ok(Totals {
                    frames: kind("eot"),
                    hot_frames: kind("hot"),
                    passes: r.get(0)?,
                    units: r.get(1)?,
                    last_frame_ms: r.get(2)?,
                    probe_frames: n(&c.probes),
                    dpu_messages: n(&c.dpu),
                })
            },
        )?)
    }

    /// Everything counted now (tests).
    #[cfg(test)]
    pub fn totals(&self) -> Result<Totals> {
        let mut c = Counts::default();
        self.count(&mut c, 0)?;
        self.totals_with(&c)
    }

    #[cfg(test)]
    pub fn itc_type_counts(&self) -> Result<Vec<(i64, i64)>> {
        let mut c = Counts::default();
        self.count(&mut c, 0)?;
        Ok(c.itc_types())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_kept_numbers_follow_the_database() {
        let mut db = Db::open(":memory:", 1_000).unwrap();
        let mut c = Counts::default();
        let mut x = 7u64;
        let mut deletes = 0;
        for step in 0..60i64 {
            for i in 0..20 {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(11);
                let (r, t) = ((x >> 40) as i64, step * 10_000 + i);
                match r % 5 {
                    0 => drop(
                        db.insert(t, json!({"type": "eot", "eot": {"unit_addr": r % 7}}))
                            .unwrap(),
                    ),
                    1 => drop(
                        db.insert(t, json!({"type": "hot", "hot": {"unit_addr": r % 7}}))
                            .unwrap(),
                    ),
                    2 => drop(
                        db.insert_probe(t, &json!({"freq_hz": 1, "probe_as": "eot"}))
                            .unwrap(),
                    ),
                    3 => {
                        let d =
                            json!({"role": "lead", "kind": "poll", "addr": "01", "train_key": "5"});
                        db.insert_dpu(t, &json!({"freq_hz": 1, "dpu": d})).unwrap();
                    }
                    _ => {
                        let m = json!({"channel_hz": 220_137_500, "mode": "HR", "link_type": r % 9, "len": 3, "payload": "00"});
                        db.insert_itc_packet(t, t, &m).unwrap();
                    }
                }
            }
            if step % 13 == 12 {
                // (the last one deletes everything: the ids start again)
                let to = if step > 50 {
                    i64::MAX
                } else {
                    (step - 5) * 10_000
                };
                db.prune(to).unwrap();
                db.prune_itc(to, to).unwrap();
                deletes += 1;
            }
            if step % 3 > 0 {
                continue;
            }
            db.count(&mut c, deletes).unwrap();
            let all = db.totals().unwrap();
            assert_eq!(
                json!(db.totals_with(&c).unwrap()),
                json!(all),
                "step {step}"
            );
            assert_eq!(c.itc_types(), db.itc_type_counts().unwrap());
        }
        assert!(deletes == 4 && !c.itc_types().is_empty());
    }
}
