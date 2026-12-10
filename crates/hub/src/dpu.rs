//! Distributed power (DPU) trains, built at query time from stored messages: messages on one
//! channel with one train key, with gaps shorter than the train gap.

use crate::db::DpuRow;
use serde::Serialize;
use serde_json::Value;

/// One radio address of a train.
#[derive(Debug, Clone, Serialize)]
pub struct Unit {
    pub addr: String,
    /// "lead", "remote" or "other".
    pub role: String,
    pub messages: usize,
    pub last_ms: i64,
    /// Latest command (lead) or status (remote) fields, as sent by fredd.
    pub state: Option<Value>,
    pub state_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Train {
    /// Id of the train's first message.
    pub id: i64,
    pub station: Option<String>,
    pub freq_hz: i64,
    pub train_key: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub messages: usize,
    pub units: Vec<Unit>,
}

impl Train {
    fn add(&mut self, r: &DpuRow) {
        self.end_ms = self.end_ms.max(r.ts_ms);
        self.messages += 1;
        let at = self
            .units
            .iter()
            .position(|u| u.addr == r.addr && u.role == r.role)
            .unwrap_or_else(|| {
                self.units.push(Unit {
                    addr: r.addr.clone(),
                    role: r.role.clone(),
                    messages: 0,
                    last_ms: r.ts_ms,
                    state: None,
                    state_ms: None,
                });
                self.units.len() - 1
            });
        let u = &mut self.units[at];
        u.messages += 1;
        u.last_ms = r.ts_ms;
        let state = match r.kind.as_str() {
            "command" => &r.msg["dpu"]["command"],
            "status" => &r.msg["dpu"]["status"],
            _ => return,
        };
        if state.is_object() {
            u.state = Some(state.clone());
            u.state_ms = Some(r.ts_ms);
        }
    }
}

/// Group messages (oldest first) into trains, in order of their first message.
pub fn group(rows: &[DpuRow], gap_ms: i64) -> Vec<Train> {
    let mut open: std::collections::HashMap<(Option<&str>, i64, &str), usize> = Default::default();
    let mut out: Vec<Train> = Vec::new();
    for r in rows {
        let key = (r.station.as_deref(), r.freq_hz, r.train_key.as_str());
        let at = match open.get(&key) {
            Some(&i) if r.ts_ms - out[i].end_ms <= gap_ms => i,
            _ => {
                out.push(Train {
                    id: r.id,
                    station: r.station.clone(),
                    freq_hz: r.freq_hz,
                    train_key: r.train_key.clone(),
                    start_ms: r.ts_ms,
                    end_ms: r.ts_ms,
                    messages: 0,
                    units: Vec::new(),
                });
                open.insert(key, out.len() - 1);
                out.len() - 1
            }
        };
        out[at].add(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: i64, ts_ms: i64, freq: i64, key: &str, role: &str, addr: &str, psi: f64) -> DpuRow {
        let kind = if role == "lead" { "poll" } else { "status" };
        DpuRow {
            id,
            ts_ms,
            station: Some("test".into()),
            freq_hz: freq,
            train_key: key.into(),
            addr: addr.into(),
            role: role.into(),
            kind: kind.into(),
            msg: json!({"dpu": {"status": {"brake_pipe_psi": psi}}}),
        }
    }

    #[test]
    fn groups_by_channel_key_and_gap() {
        let (a, b) = (452_925_000, 457_950_000);
        let rows = [
            row(1, 0, a, "55", "lead", "0102", 0.0),
            row(2, 10, a, "55", "remote", "0304", 90.0),
            row(3, 20, b, "55", "remote", "0a0b", 80.0),
            row(4, 30, a, "66", "lead", "0c0d", 0.0),
            row(5, 900, a, "55", "remote", "0506", 70.0),
            row(6, 950, a, "55", "remote", "0304", 88.0),
            row(7, 2000, a, "55", "lead", "0102", 0.0),
        ];
        let t = group(&rows, 1000);
        let ids: Vec<_> = t.iter().map(|t| (t.id, t.messages)).collect();
        assert_eq!(ids, [(1, 4), (3, 1), (4, 1), (7, 1)]);
        assert_eq!((t[0].start_ms, t[0].end_ms), (0, 950));
        // lead and two remotes, each with its latest state
        let u: Vec<_> = t[0]
            .units
            .iter()
            .map(|u| (u.addr.as_str(), u.messages, u.state.is_some()))
            .collect();
        assert_eq!(
            u,
            [("0102", 1, false), ("0304", 2, true), ("0506", 1, true)]
        );
        assert_eq!(
            t[0].units[1].state.as_ref().unwrap()["brake_pipe_psi"],
            88.0
        );
    }
}
