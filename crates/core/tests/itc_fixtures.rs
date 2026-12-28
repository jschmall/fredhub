//! ITC decoding of real recordings, which are not in the repository. Set FREDHUB_ITC_FIXTURES to
//! a directory with `iq/<channel_hz>/<file>.sigmf-{data,meta}` (ci16_le, 48 kS/s), `index.tsv`
//! (channel, file, tags) and `expected.jsonl` (reference decodes: file, t, mode, type, ok,
//! payload). Optional FREDHUB_ITC_ADDRESSES: a TSV of radio ID -> locomotive address to check
//! the addresses taken from type 0x70 packets.

use fredhub_core::iq::C32;
use fredhub_core::itc::conv::encode_tailbiting;
use fredhub_core::itc::frame::{header_word, Header, MODE};
use fredhub_core::itc::{link::hex, ItcPacket, ItcReceiver, Message, Mode};

/// Coded-bit distance between a header and the received header bits.
fn header_distance(p: &ItcPacket, ty: u8) -> u32 {
    let w = header_word(Header {
        len: p.len,
        mode: MODE,
        ty,
    });
    let enc = encode_tailbiting(w, 24)
        .iter()
        .fold(0u64, |a, &b| a << 1 | b as u64);
    (enc ^ p.header_coded).count_ones()
}
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Milliseconds since 1970 for `YYYY-MM-DDTHH:MM:SS.mmmZ`.
fn parse_ms(t: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| t[r].parse::<i64>().unwrap();
    let (y, m, d) = (n(0..4), n(5..7), n(8..10));
    let (hh, mm, ss) = (n(11..13), n(14..16), n(17..19));
    let ms = if t.len() > 20 && &t[19..20] == "." {
        n(20..23)
    } else {
        0
    };
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 24 + hh) * 60 + mm) * 60_000 + ss * 1000 + ms
}

fn decode(data: &Path) -> Vec<ItcPacket> {
    let raw = std::fs::read(data).unwrap();
    let s = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 16384.0;
    let iq: Vec<C32> = raw
        .chunks_exact(4)
        .map(|b| C32 {
            re: s(&b[..2]),
            im: s(&b[2..]),
        })
        .collect();
    let mut rx = ItcReceiver::new(48_000.0);
    let mut out = Vec::new();
    for c in iq.chunks(4800) {
        rx.process(c, &mut out);
    }
    rx.finish(&mut out);
    out
}

struct Row {
    t: i64,
    mode: String,
    ty: u8,
    ok: bool,
    payload: String,
}

struct FileResult {
    file: String,
    tags: String,
    start_ms: i64,
    packets: Vec<ItcPacket>,
}

const MATCH_MS: i64 = 50;

#[test]
fn decodes_the_fixtures() {
    let Ok(dir) = std::env::var("FREDHUB_ITC_FIXTURES") else {
        eprintln!("SKIP: FREDHUB_ITC_FIXTURES not set");
        return;
    };
    let dir = Path::new(&dir);
    let mut expected: HashMap<String, Vec<Row>> = HashMap::new();
    for l in std::fs::read_to_string(dir.join("expected.jsonl"))
        .unwrap()
        .lines()
    {
        let v: serde_json::Value = serde_json::from_str(l).unwrap();
        expected
            .entry(v["file"].as_str().unwrap().to_string())
            .or_default()
            .push(Row {
                t: parse_ms(v["t"].as_str().unwrap()),
                mode: v["mode"].as_str().unwrap().to_string(),
                ty: v["type"].as_u64().unwrap_or(0) as u8,
                ok: v["ok"].as_bool().unwrap_or(false),
                payload: v["payload"].as_str().unwrap_or("").to_string(),
            });
    }
    let jobs: Vec<(String, String, String)> = std::fs::read_to_string(dir.join("index.tsv"))
        .unwrap()
        .lines()
        .skip(1)
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f[0].to_string(), f[1].to_string(), f[2].to_string())
        })
        .collect();

    // decode in parallel
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((ch, file, tags)) = jobs.get(i) else {
                    break;
                };
                let base = dir.join("iq").join(ch);
                let meta: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(base.join(format!("{file}.sigmf-meta"))).unwrap(),
                )
                .unwrap();
                let start_ms = parse_ms(meta["captures"][0]["core:datetime"].as_str().unwrap());
                let packets = decode(&base.join(format!("{file}.sigmf-data")));
                results.lock().unwrap().push(FileResult {
                    file: file.clone(),
                    tags: tags.clone(),
                    start_ms,
                    packets,
                });
            });
        }
    });
    let results = results.into_inner().unwrap();

    // per (mode, type): [expected ok, matched, extra beyond reference, extra other]
    let mut table: BTreeMap<(String, u8), [usize; 4]> = BTreeMap::new();
    let (mut false_packets, mut dts) = (0usize, Vec::new());
    let mut misses: Vec<String> = Vec::new();
    let mut locos: Vec<(String, String)> = Vec::new();
    let mut type_diff: Vec<String> = Vec::new();
    // files tagged loco_up / loco_amtk: [files, files with a locomotive address decoded]
    let mut loco_files = [0usize; 2];
    let (mut crc_fail, mut nothing) = (0usize, 0usize);
    // header distance, ours vs reference type: [ours closer, equal, reference closer]
    let mut hdr_votes = [0usize; 3];
    let mut beyond_nodecode: Vec<String> = Vec::new();
    let empty = Vec::new();
    for r in &results {
        let rows = expected.get(&r.file).unwrap_or(&empty);
        let t_of = |p: &ItcPacket| r.start_ms + (p.sample as f64 / 48.0).round() as i64;
        let mode_s = |p: &ItcPacket| match p.mode {
            Mode::HR => "HR",
            Mode::FR => "FR",
        };
        let mut used = vec![false; r.packets.len()];
        if r.tags.contains("loco_up") || r.tags.contains("loco_amtk") {
            loco_files[0] += 1;
            let has = r
                .packets
                .iter()
                .any(|p| matches!(p.message(), Some(Message::Unicast(u)) if u.loco.is_some()));
            loco_files[1] += has as usize;
        }
        for row in rows.iter().filter(|x| x.ok) {
            table.entry((row.mode.clone(), row.ty)).or_default()[0] += 1;
            let found = r
                .packets
                .iter()
                .enumerate()
                .filter(|(i, p)| {
                    !used[*i]
                        && p.ok
                        && p.ty == row.ty
                        && hex(p.payload()) == row.payload
                        && (t_of(p) - row.t).abs() <= MATCH_MS
                })
                .min_by_key(|(_, p)| (t_of(p) - row.t).abs());
            match found {
                Some((i, p)) => {
                    used[i] = true;
                    dts.push(t_of(p) - row.t);
                    table.get_mut(&(row.mode.clone(), row.ty)).unwrap()[1] += 1;
                    if mode_s(p) != row.mode {
                        misses.push(format!("{} mode differs at {}", r.file, row.t));
                    }
                }
                None => {
                    // same body under another type: a header the two decoders read differently
                    let same_body = r.packets.iter().enumerate().find(|(i, p)| {
                        !used[*i]
                            && p.ok
                            && p.ty != row.ty
                            && (t_of(p) - row.t).abs() <= MATCH_MS
                            && {
                                let h = hex(&p.body);
                                h.starts_with(&row.payload)
                            }
                    });
                    if let Some((i, p)) = same_body {
                        used[i] = true;
                        let (d_ours, d_ref) =
                            (header_distance(p, p.ty), header_distance(p, row.ty));
                        hdr_votes[(d_ours.cmp(&d_ref) as i8 + 1) as usize] += 1;
                        type_diff.push(format!(
                            "{} {} ref {:#04x} -> ours {:#04x} t+{}ms",
                            r.file,
                            row.mode,
                            row.ty,
                            p.ty,
                            row.t - r.start_ms
                        ));
                        continue;
                    }
                    if r.packets
                        .iter()
                        .any(|p| (t_of(p) - row.t).abs() <= MATCH_MS && !p.ok)
                    {
                        crc_fail += 1;
                    } else {
                        nothing += 1;
                    }
                    let near: Vec<String> = r
                        .packets
                        .iter()
                        .filter(|p| (t_of(p) - row.t).abs() <= MATCH_MS)
                        .map(|p| {
                            format!(
                                "{}/{:#x}/len{}/ok={}/rs{:?}/sync{}/hdr{}",
                                mode_s(p),
                                p.ty,
                                p.len,
                                p.ok,
                                p.rs,
                                p.sync_errors,
                                p.header_errors
                            )
                        })
                        .collect();
                    misses.push(format!(
                        "{} {} {:#x} t+{}ms: decoded nearby {:?}",
                        r.file,
                        row.mode,
                        row.ty,
                        row.t - r.start_ms,
                        near
                    ));
                }
            }
        }
        for (i, p) in r.packets.iter().enumerate() {
            if !p.ok {
                continue;
            }
            if let Some(Message::Unicast(u)) = p.message() {
                if let Some(l) = u.loco {
                    locos.push((l.v.radio, l.v.address));
                }
            }
            if used[i] {
                continue;
            }
            if r.tags.contains("no_decode") {
                // the reference found nothing here: a good packet must at least parse in the
                // documented form of its type to count as real
                let typed = !matches!(p.message(), Some(Message::Raw) | None);
                if typed {
                    beyond_nodecode.push(format!("{} {:#04x} {}", r.file, p.ty, hex(p.payload())));
                } else {
                    false_packets += 1;
                    misses.push(format!(
                        "{} FALSE? {:#x} {}",
                        r.file,
                        p.ty,
                        hex(p.payload())
                    ));
                }
                continue;
            }
            let beyond = rows
                .iter()
                .any(|x| !x.ok && (x.t - t_of(p)).abs() <= MATCH_MS);
            let e = table.entry((mode_s(p).to_string(), p.ty)).or_default();
            if beyond {
                e[2] += 1;
            } else {
                e[3] += 1;
                misses.push(format!(
                    "{} extra {} {:#x} t+{}ms {}",
                    r.file,
                    mode_s(p),
                    p.ty,
                    t_of(p) - r.start_ms,
                    hex(p.payload())
                ));
            }
        }
    }

    // type 0x70 packets of more than 6 codewords (L of 72 or more): [headers found, good]
    let mut long = [0usize; 2];
    for p in results.iter().flat_map(|r| &r.packets) {
        if p.ty == 0x70 && p.len >= 72 {
            long[0] += 1;
            long[1] += p.ok as usize;
        }
    }

    eprintln!("mode type   expected  matched  beyond_ref  other_extra");
    let mut tot = [0usize; 4];
    for ((m, t), v) in &table {
        eprintln!(
            "{m}   {t:#04x}  {:8} {:8} {:11} {:12}",
            v[0], v[1], v[2], v[3]
        );
        for i in 0..4 {
            tot[i] += v[i];
        }
    }
    eprintln!(
        "all         {:8} {:8} {:11} {:12}",
        tot[0], tot[1], tot[2], tot[3]
    );
    dts.sort();
    if !dts.is_empty() {
        eprintln!(
            "time offset ms (decoded - reference): min {} median {} max {}",
            dts[0],
            dts[dts.len() / 2],
            dts[dts.len() - 1]
        );
    }
    eprintln!(
        "good packets on no_decode files: {} (all parse as their type), false packets: {false_packets}",
        beyond_nodecode.len()
    );
    for b in &beyond_nodecode {
        eprintln!("  beyond reference: {b}");
    }
    eprintln!(
        "unmatched reference rows: {} same body under another type, {crc_fail} with only a failed packet nearby, {nothing} with nothing nearby",
        type_diff.len()
    );
    eprintln!(
        "  header distance for those: ours closer {}, equal {}, reference closer {}",
        hdr_votes[0], hdr_votes[1], hdr_votes[2]
    );
    let mut td: BTreeMap<String, usize> = BTreeMap::new();
    for t in &type_diff {
        let k = t
            .split(" t+")
            .next()
            .unwrap()
            .split_once(' ')
            .unwrap()
            .1
            .to_string();
        *td.entry(k).or_default() += 1;
    }
    for (k, n) in &td {
        eprintln!("  type differs: {k} x{n}");
    }
    for m in misses.iter().take(60) {
        eprintln!("  {m}");
    }
    if misses.len() > 60 {
        eprintln!("  ... {} more", misses.len() - 60);
    }

    if let Ok(path) = std::env::var("FREDHUB_ITC_ADDRESSES") {
        let table: HashMap<String, String> = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("radio"))
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() >= 2).then(|| (f[0].to_string(), f[1].to_string()))
            })
            .collect();
        let (mut same, mut differ, mut absent) = (0, 0, 0);
        for (radio, addr) in &locos {
            match table.get(radio) {
                Some(a) if a == addr => same += 1,
                Some(a) => {
                    differ += 1;
                    eprintln!("  address differs: {radio} decoded {addr}, table {a}");
                }
                None => {
                    absent += 1;
                    eprintln!("  not in table: {radio} {addr}");
                }
            }
        }
        eprintln!("loco addresses: {same} match the table, {differ} differ, {absent} not in it");
        eprintln!(
            "loco_up/loco_amtk files with a locomotive address decoded: {} of {}",
            loco_files[1], loco_files[0]
        );
        assert_eq!(differ, 0);
    }

    eprintln!(
        "unicast packets longer than 71 bytes: {} good of {} headers",
        long[1], long[0]
    );
    // the others are mostly weak: many of them have errors in the header too
    assert!(
        long[1] > 0 && long[1] * 100 >= long[0] * 75,
        "long unicast packets: {} good of {}",
        long[1],
        long[0]
    );
    assert_eq!(false_packets, 0, "packets decoded on no_decode files");
    let explained = tot[1] + type_diff.len();
    assert!(
        explained * 100 >= tot[0] * 99,
        "matched {} of {} reference packets",
        tot[1],
        tot[0]
    );
}
