//! Wayside signal code tables, one per railroad (`data/itc-codes/<number>-<name>.tsv`).
//!
//! The meaning of a 5-bit signal code is set by each railroad and no public document names the
//! codes, so every entry carries a status (confirmed, inferred, unknown). A code that is not in
//! the table, or a railroad without a table, has no name: show the number, never a guess.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The tables built into the binary: (file name, text).
pub const BUILTIN: &[(&str, &str)] = &[(
    "802-up.tsv",
    include_str!("../../data/itc-codes/802-up.tsv"),
)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Unknown,
    Inferred,
    Confirmed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Confirmed => "confirmed",
            Status::Inferred => "inferred",
            Status::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// `None` for a code whose meaning is unknown.
    pub aspect: Option<String>,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub railroad: u16,
    pub name: String,
    pub codes: BTreeMap<u8, Entry>,
}

impl Table {
    /// Parse a table: `#` lines and blank lines skipped; `railroad <n>`, `name <s>`, a header
    /// starting with `code`, then rows `code aspect status [evidence]` (tab-separated). An
    /// aspect of `-` or empty, or the status `unknown`, means no name.
    pub fn parse(text: &str) -> Result<Table, String> {
        let mut railroad = None;
        let mut name = String::new();
        let mut codes = BTreeMap::new();
        let mut in_rows = false;
        for (n, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').map(str::trim).collect();
            let err = |m: &str| format!("line {}: {m}", n + 1);
            if !in_rows {
                match f[0] {
                    "railroad" => {
                        railroad = Some(
                            f.get(1)
                                .and_then(|s| s.parse::<u16>().ok())
                                .ok_or_else(|| err("railroad number"))?,
                        )
                    }
                    "name" => name = f.get(1).unwrap_or(&"").to_string(),
                    "code" => in_rows = true,
                    _ => return Err(err("expected railroad, name or the code header")),
                }
                continue;
            }
            let code: u8 = f[0]
                .parse()
                .ok()
                .filter(|c| *c < 32)
                .ok_or_else(|| err("code 0-31"))?;
            let status = match f.get(2).copied().unwrap_or("") {
                "confirmed" => Status::Confirmed,
                "inferred" => Status::Inferred,
                "unknown" => Status::Unknown,
                s => {
                    return Err(err(&format!(
                        "status {s:?}: confirmed, inferred or unknown"
                    )))
                }
            };
            let aspect = f
                .get(1)
                .filter(|a| !a.is_empty() && **a != "-" && status != Status::Unknown)
                .map(|a| a.to_string());
            let status = if aspect.is_none() {
                Status::Unknown
            } else {
                status
            };
            if codes.insert(code, Entry { aspect, status }).is_some() {
                return Err(err("code listed twice"));
            }
        }
        Ok(Table {
            railroad: railroad.ok_or("no railroad line")?,
            name,
            codes,
        })
    }

    /// The name of a code and its status; `None` when the code has no name.
    pub fn aspect(&self, code: u8) -> Option<(&str, Status)> {
        let e = self.codes.get(&code)?;
        Some((e.aspect.as_deref()?, e.status))
    }
}

fn builtin() -> &'static Vec<Table> {
    static T: OnceLock<Vec<Table>> = OnceLock::new();
    T.get_or_init(|| {
        BUILTIN
            .iter()
            .map(|(f, t)| Table::parse(t).unwrap_or_else(|e| panic!("{f}: {e}")))
            .collect()
    })
}

/// The built-in table of a railroad (by its number in the WIU address, e.g. 802 = UP).
pub fn table(railroad: u16) -> Option<&'static Table> {
    builtin().iter().find(|t| t.railroad == railroad)
}

/// A fingerprint of the built-in tables (FNV-1a over their text), so a store can tell that
/// the tables changed and read its history again.
pub fn fingerprint() -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (f, t) in BUILTIN {
        for b in f.bytes().chain(t.bytes()) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tables_parse() {
        let up = table(802).expect("UP table");
        assert_eq!(up.name, "UP");
        assert_eq!(up.aspect(15), Some(("stop", Status::Inferred)));
        // listed as unknown: no name
        assert_eq!(up.aspect(1), None);
        // not listed at all: no name
        assert_eq!(up.aspect(0), None);
        assert!(table(777).is_none());
        assert_ne!(fingerprint(), 0);
    }

    #[test]
    fn parse_rules() {
        let t = Table::parse(
            "# x\nrailroad\t999\nname\tTEST\ncode\taspect\tstatus\n3\tclear\tconfirmed\n4\t-\tinferred\n5\tstop\tunknown\n",
        )
        .unwrap();
        assert_eq!(t.aspect(3), Some(("clear", Status::Confirmed)));
        assert_eq!(t.aspect(4), None);
        assert_eq!(t.aspect(5), None);
        assert!(Table::parse("railroad\t1\ncode\n40\tx\tinferred\n").is_err());
        assert!(Table::parse("railroad\t1\ncode\n4\tx\tguessed\n").is_err());
        assert!(Table::parse("code\n4\tx\tinferred\n").is_err());
    }
}
