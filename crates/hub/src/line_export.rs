//! Export of one line as the two files of the import (docs/line-data.md): the signal sites and
//! the line itself. Only what was imported goes in: nothing about the receiver, nothing that was
//! heard (a site without imported values is left out) and no times.

use crate::db::Db;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};

/// The columns of a signal site after `wiu`, as `import_waysides` reads them.
const SITE_COLS: [&str; 12] = [
    "name",
    "subdivision",
    "milepost",
    "lat",
    "lon",
    "position_source",
    "position_confidence",
    "position_error_m",
    "switches",
    "signals",
    "layout_status",
    "signal_directions",
];

/// A cell of the file: no tab or line end can be inside it.
fn cell(s: &str) -> String {
    s.replace(|c: char| c.is_control(), " ").trim().to_owned()
}

impl Db {
    /// The signal sites of a line with an imported value, as `import_waysides` reads them. A
    /// column that is empty for every site is left out: an empty cell deletes a value of the hub
    /// that imports the file, an absent column does not. None: nothing to export.
    pub fn export_waysides(&self, railroad: i64, line: i64) -> Result<Option<String>> {
        let mut st = self.conn.prepare(
            "SELECT wiu, name, subdivision, milepost, lat, lon, position_source, position_confidence,
                position_error_m, layout_override, layout_override_c, signal_directions, milepost_c
             FROM itc_waysides WHERE railroad = ?1 AND line = ?2 ORDER BY grp, wiu",
        )?;
        let rows: Vec<(String, Vec<String>)> = st
            .query_map(params![railroad, line], |r| {
                let text = |i| -> rusqlite::Result<String> {
                    let v: Option<String> = r.get(i)?;
                    Ok(cell(&v.unwrap_or_default()))
                };
                let num = |i| -> rusqlite::Result<String> {
                    let v: Option<f64> = r.get(i)?;
                    Ok(v.map(|x| x.to_string()).unwrap_or_default())
                };
                let layout = text(9)?;
                let (switches, signals) = layout.split_once(',').unwrap_or_default();
                let cells = vec![
                    text(1)?,
                    text(2)?,
                    // approximate
                    match r.get::<_, Option<String>>(12)? {
                        Some(_) => format!("~{}", num(3)?),
                        None => num(3)?,
                    },
                    num(4)?,
                    num(5)?,
                    text(6)?,
                    text(7)?,
                    num(8)?,
                    switches.to_owned(),
                    signals.to_owned(),
                    text(10)?,
                    text(11)?,
                ];
                Ok((r.get(0)?, cells))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|(_, c)| c.iter().any(|x| !x.is_empty()))
            .collect();
        if rows.is_empty() {
            return Ok(None);
        }
        let used: Vec<usize> = (0..SITE_COLS.len())
            .filter(|&i| rows.iter().any(|(_, c)| !c[i].is_empty()))
            .collect();
        let mut out = format!(
            "# fredhub: signal sites of railroad {railroad}, line {line}. Import with --import-waysides.\n"
        );
        // the scripts name their sources in this column, for example "fra-crossings+osm"
        let osm = rows.iter().any(|(_, c)| {
            let s = c[5].to_lowercase();
            s.contains("osm") || s.contains("openstreetmap")
        });
        if osm {
            out += "# Positions calculated with data from OpenStreetMap, © OpenStreetMap contributors, ODbL 1.0: \
                    https://opendatacommons.org/licenses/odbl/1-0/\n";
        }
        out += "wiu";
        for &i in &used {
            out += "\t";
            out += SITE_COLS[i];
        }
        out += "\n";
        for (wiu, c) in &rows {
            out += wiu;
            for &i in &used {
                out += "\t";
                out += &c[i];
            }
            out += "\n";
        }
        Ok(Some(out))
    }

    /// The directions of a line, as `import_lines` reads them. The `evidence` note is free text
    /// that can name a place or a time, so it goes in only with `notes`. None: not imported.
    pub fn export_line(&self, railroad: i64, line: i64, notes: bool) -> Result<Option<String>> {
        let row: Option<[Option<String>; 6]> = self
            .conn
            .query_row(
                "SELECT rising, falling, first_signal, equations, status, evidence FROM itc_lines
                 WHERE railroad = ?1 AND line = ?2",
                params![railroad, line],
                |r| {
                    Ok([
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ])
                },
            )
            .optional()?;
        Ok(row.map(|row| {
            let mut c = row.map(|v| cell(&v.unwrap_or_default())).to_vec();
            let mut head = "railroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus".to_owned();
            if notes {
                head += "\tevidence";
            } else {
                c.pop();
            }
            format!(
                "# fredhub: railroad {railroad}, line {line}. Import with --import-lines.\n{head}\n{railroad}\t{line}\t{}\n",
                c.join("\t")
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::db::Db;
    use crate::itc::tests::db;
    use serde_json::Value;

    // made-up line
    const SITES: &str = "wiu\tname\tsubdivision\tmilepost\tlat\tlon\tposition_source\tposition_confidence\tposition_error_m\tswitches\tsignals\tlayout_status\n\
        780299901203\tCP 12\tTest Sub\t~101.5\t45.5\t-120.25\tfra-crossings+osm\tmatched\t40.25\t2\t4\tconfirmed\n\
        780299901303\t\tTest Sub\t102.123456\t\t\t\t\t\t\t\t\n\
        780299801303\tOther line\t\t7\t\t\t\t\t\t\t\t\n";
    const LINE: &str =
        "railroad\tline\trising\tfalling\tfirst_signal\tequations\tstatus\tevidence\n\
        802\t999\tnorth\tsouth\tfalling\t120.5=118.25;130=131.75\tconfirmed\tseen from Hilltop\n\
        802\t998\teast\twest\trising\t\t\t\n";

    /// The imported values of a hub (not the time of the import).
    fn sites(d: &Db) -> Vec<Value> {
        let mut v = d.itc_waysides().unwrap();
        for w in &mut v {
            w.as_object_mut().unwrap().remove("imported_ms");
        }
        v
    }

    fn line(d: &Db) -> String {
        format!("{:?}", d.itc_lines().unwrap())
    }

    #[test]
    fn export_then_import_gives_the_same_line() {
        let mut a = db();
        a.import_waysides(SITES, 5_000).unwrap();
        a.import_lines(LINE, 5_000).unwrap();
        let mut b = db();
        for l in [999, 998] {
            let w = a.export_waysides(802, l).unwrap().unwrap();
            let n = w.lines().filter(|l| l.starts_with('7')).count();
            assert_eq!(b.import_waysides(&w, 9_000).unwrap(), (n, n, 0));
            let t = a.export_line(802, l, true).unwrap().unwrap();
            assert_eq!(b.import_lines(&t, 9_000).unwrap(), 1);
            // and the export of the copy is the same file
            assert_eq!(b.export_waysides(802, l).unwrap().unwrap(), w);
            assert_eq!(b.export_line(802, l, true).unwrap().unwrap(), t);
        }
        assert_eq!(sites(&a), sites(&b));
        assert_eq!(line(&a), line(&b));
    }

    #[test]
    fn signal_directions_survive_export_and_import() {
        let mut a = db();
        a.import_waysides(SITES, 1).unwrap();
        a.import_lines(LINE, 1).unwrap();
        // a file from before the column: no value, and no such column in the export
        assert!(sites(&a).iter().all(|w| w["signal_directions"].is_null()));
        let old = a.export_waysides(802, 999).unwrap().unwrap();
        assert!(!old.contains("signal_directions"), "{old}");
        a.import_waysides(
            "wiu\tsignal_directions\n780299901203\t 4 = rising ; 2=falling;\n",
            2,
        )
        .unwrap();
        let w = a.export_waysides(802, 999).unwrap().unwrap();
        assert!(w.contains("\tlayout_status\tsignal_directions\n"), "{w}");
        assert!(w.contains("\tconfirmed\t2=falling;4=rising\n"), "{w}");
        let mut b = db();
        b.import_waysides(&w, 3).unwrap();
        b.import_lines(&a.export_line(802, 999, true).unwrap().unwrap(), 3)
            .unwrap();
        assert_eq!(b.export_waysides(802, 999).unwrap().unwrap(), w);
        let of = |d: &Db| d.itc_lines().unwrap().remove(0);
        let l999 = a.itc_lines().unwrap().into_iter().find(|l| l.line == 999);
        assert_eq!(l999.unwrap().exceptions, of(&b).exceptions);
        assert_eq!(
            of(&b).exceptions["780299901203"],
            [(1, false), (3, true)].into()
        );
        // the old file again changes nothing here; an empty cell deletes
        b.import_waysides(&old, 4).unwrap();
        assert_eq!(b.export_waysides(802, 999).unwrap().unwrap(), w);
        b.import_waysides("wiu\tsignal_directions\n780299901203\t\n", 5)
            .unwrap();
        assert_eq!(b.export_waysides(802, 999).unwrap().unwrap(), old);
    }

    #[test]
    fn only_imported_values_of_that_line_are_exported() {
        let mut d = db();
        assert_eq!(d.export_waysides(802, 999).unwrap(), None);
        assert_eq!(d.export_line(802, 999, true).unwrap(), None);
        d.import_waysides(SITES, 1_700_000_000_000).unwrap();
        d.import_lines(LINE, 1_700_000_000_000).unwrap();
        // a site that was heard, with a detected layout, and nothing imported
        d.conn
            .execute(
                "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss, first_ms, last_ms, messages, status, layout)
                 VALUES ('780299905003', 802, 999, 50, 3, 1700000000000, 1700000000000, 9, '7380', '0,2')",
                [],
            )
            .unwrap();
        d.conn
            .execute(
                "UPDATE itc_waysides SET last_ms = 1700000000000, messages = 77, status = '7380' WHERE grp = 12",
                [],
            )
            .unwrap();
        let w = d.export_waysides(802, 999).unwrap().unwrap();
        for no in ["780299905003", "Other line", "17000000", "7380", "77"] {
            assert!(!w.contains(no), "{no} in {w}");
        }
        assert!(w.contains("© OpenStreetMap contributors"), "{w}");
        assert!(!d
            .export_waysides(802, 998)
            .unwrap()
            .unwrap()
            .contains("OpenStreetMap"));
        // the note only when asked for
        assert!(!d
            .export_line(802, 999, false)
            .unwrap()
            .unwrap()
            .contains("Hilltop"));
        assert!(d
            .export_line(802, 999, true)
            .unwrap()
            .unwrap()
            .contains("Hilltop"));
    }

    #[test]
    fn an_approximate_milepost_keeps_its_mark() {
        let mut d = db();
        d.import_waysides(SITES, 1).unwrap();
        assert!(d
            .export_waysides(802, 999)
            .unwrap()
            .unwrap()
            .contains("\t~101.5\t"));
        // a new import without it is exact
        d.import_waysides("wiu\tmilepost\n780299901203\t101.5\n", 2)
            .unwrap();
        let w = d.itc_waysides().unwrap();
        let w = w.iter().find(|w| w["wiu"] == "780299901203").unwrap();
        assert_eq!(w["milepost_c"], Value::Null);
        // a file without the column changes nothing
        d.import_waysides("wiu\tmilepost\n780299901203\t~102\n", 3)
            .unwrap();
        d.import_waysides("wiu\tname\n780299901203\tCP 12\n", 4)
            .unwrap();
        assert!(d
            .export_waysides(802, 999)
            .unwrap()
            .unwrap()
            .contains("\t~102"));
    }

    #[test]
    fn a_column_with_no_value_is_left_out() {
        let mut d = db();
        d.import_waysides("wiu\tmilepost\n780299901203\t100\n", 1)
            .unwrap();
        let w = d.export_waysides(802, 999).unwrap().unwrap();
        assert!(w.ends_with("\nwiu\tmilepost\n780299901203\t100\n"), "{w}");
        // so the name that another hub has stays
        let mut b = db();
        b.import_waysides("wiu\tname\n780299901203\tCP 12\n", 1)
            .unwrap();
        b.import_waysides(&w, 2).unwrap();
        assert_eq!(sites(&b)[0]["name"], "CP 12");
    }
}
