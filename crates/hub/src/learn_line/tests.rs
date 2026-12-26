use super::*;

const HOUR: i64 = 60 * MIN;

fn class(c: u8) -> Class {
    match c {
        3 => Class::Proceed,
        15 => Class::Occupied,
        _ => Class::Other,
    }
}

/// Repeatable "random" numbers from 0 to 1.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }
}

/// A train: the waysides it passes in order, with the time of each.
type Run = Vec<(usize, i64)>;

/// A run over `path`, one wayside each 2.5 to 5 minutes (the speed is the train's own).
fn run(path: impl IntoIterator<Item = usize>, start: i64, r: &mut Rng) -> Run {
    let pace = 2.5 + 2.5 * r.next();
    let mut t = start as f64;
    path.into_iter()
        .map(|w| {
            let at = (w, t as i64);
            t += pace * (0.9 + 0.2 * r.next()) * MIN as f64;
            at
        })
        .collect()
}

/// A line of block signals. Signal 1 of each wayside faces trains to lower places, signal 2
/// trains to higher ones; each is at stop while a train is in the block behind it. So both drop
/// for every train, the one that does not face it first. `groups`: the group number per place.
fn signals(groups: &[i64], runs: &[Run]) -> Vec<Site> {
    // per wayside and signal: the times it is at stop
    let mut stop: BTreeMap<Node, Vec<(i64, i64)>> = BTreeMap::new();
    for run in runs {
        for (k, &(w, t)) in run.iter().enumerate() {
            let next = run.get(k + 1);
            let up = next.map_or_else(|| k > 0 && run[k - 1].0 < w, |n| n.0 > w);
            let out = next.map_or(t + 4 * MIN, |n| n.1) + 90_000;
            stop.entry((w, usize::from(up))).or_default().push((t, out));
            if let Some(n) = next {
                stop.entry((n.0, usize::from(!up)))
                    .or_default()
                    .push((t, out));
            }
        }
    }
    groups
        .iter()
        .enumerate()
        .map(|(w, g)| {
            let none = Vec::new();
            let at = |t: i64| -> Vec<u8> {
                (0..2)
                    .map(|i| {
                        let v = stop.get(&(w, i)).unwrap_or(&none);
                        if v.iter().any(|(a, b)| (*a..*b).contains(&t)) {
                            15
                        } else {
                            3
                        }
                    })
                    .collect()
            };
            let mut times: Vec<i64> = (0..2)
                .flat_map(|i| {
                    stop.get(&(w, i))
                        .unwrap_or(&none)
                        .iter()
                        .flat_map(|x| [x.0, x.1])
                })
                .collect();
            times.push(0);
            times.sort_unstable();
            let mut changes: Vec<(i64, Vec<u8>)> = Vec::new();
            for t in times {
                let s = at(t);
                if changes.last().map_or(true, |c| c.1 != s) {
                    changes.push((t, s));
                }
            }
            Site {
                wiu: format!("7802999{g:03}03"),
                name: None,
                group: *g,
                changes,
            }
        })
        .collect()
}

/// `n` trains over `len` waysides, up and down in turn, about one an hour.
fn traffic(len: usize, n: usize, r: &mut Rng) -> Vec<Run> {
    let mut t = HOUR;
    (0..n)
        .map(|k| {
            t += ((0.6 + 0.9 * r.next()) * HOUR as f64) as i64;
            if k % 2 == 0 {
                run(0..len, t, r)
            } else {
                run((0..len).rev(), t, r)
            }
        })
        .collect()
}

fn order(l: &Learned, part: usize) -> Vec<usize> {
    l.parts[part].order.iter().map(|o| o.0).collect()
}

/// The order of the first part up or down (an order has no compass), and that every facing fits it.
fn assert_line(l: &Learned, want: &[usize]) {
    assert_eq!(l.parts.len(), 1, "{l:?}");
    let got = order(l, 0);
    let back: Vec<usize> = want.iter().rev().copied().collect();
    assert!(got == want || got == back, "{got:?}");
    let up = got == want;
    for (n, f) in &l.parts[0].facing {
        assert_eq!(f.0, (n.1 == 1) == up, "signal {n:?}");
    }
}

#[test]
fn order_facing_and_directions_from_the_trains() {
    let mut r = Rng(1);
    let runs = traffic(8, 24, &mut r);
    // the group numbers do not follow the track: they are not used
    let sites = signals(&[140, 20, 77, 5, 133, 64, 90, 31], &runs);
    let l = learn(&sites, &class);
    assert_line(&l, &[0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(l.unplaced, vec![]);
    let p = &l.parts[0];
    assert!(p.facing.len() >= 14, "{:?}", p.facing);
    assert!(p.facing.values().all(|f| f.1 >= MIN_TRAINS));
    assert!(!in_group_order(&sites, p));
    assert_eq!(first_signal(&sites, p), None);
    // each train once, with its direction along the learned order
    let up = order(&l, 0)[0] == 0;
    let trk = Route::new(&sites, p, 802, 999).tracks(&changes_of(&sites));
    assert_eq!(trk.len(), runs.len());
    for (t, run) in trk.iter().zip(&runs) {
        assert_eq!(t.rising, (run[0].0 == 0) == up);
    }
}

#[test]
fn the_end_with_the_higher_groups_is_last() {
    let mut r = Rng(2);
    let runs = traffic(6, 24, &mut r);
    let sites = signals(&[60, 50, 40, 30, 20, 10], &runs);
    let l = learn(&sites, &class);
    assert_eq!(order(&l, 0), vec![5, 4, 3, 2, 1, 0]);
    let p = &l.parts[0];
    assert!(in_group_order(&sites, p));
    // signal 1 is for trains to lower places = higher groups here
    assert_eq!(first_signal(&sites, p), Some(("rising", 0)));
    let mut line = Line {
        railroad: 802,
        line: 999,
        rising: "north".into(),
        falling: "south".into(),
        first_signal_rising: true,
        equations: vec![],
        status: "inferred".into(),
        ..Default::default()
    };
    assert_eq!(against(&sites, p, &line), vec![]);
    line.first_signal_rising = false;
    assert_eq!(against(&sites, p, &line).len(), p.facing.len());
    // a signal with its own direction is compared with that one
    let (&(w, i), &(up, _)) = p.facing.iter().next().unwrap();
    line.exceptions
        .insert(sites[w].wiu.clone(), [(i, up)].into());
    let left = against(&sites, p, &line);
    assert_eq!(left.len(), p.facing.len() - 1);
    assert!(left.iter().all(|x| (x.0, x.1) != (w, i)));
}

#[test]
fn too_few_trains_teach_nothing() {
    let mut r = Rng(3);
    let runs = traffic(8, 6, &mut r); // 3 each way: fewer than MIN_TRAINS
    let l = learn(&signals(&[1, 2, 3, 4, 5, 6, 7, 8], &runs), &class);
    assert!(l.parts.is_empty(), "{l:?}");
    assert_eq!(l.unplaced.len(), 8);
}

#[test]
fn one_wayside_has_no_order() {
    let mut r = Rng(4);
    let runs = traffic(1, 40, &mut r);
    let l = learn(&signals(&[7], &runs), &class);
    assert!(l.parts.is_empty());
    assert_eq!(l.unplaced, vec![(0, "not_linked")]);
    assert!(learn(&[], &class).parts.is_empty());
}

#[test]
fn trains_without_a_pattern_teach_nothing() {
    // every wayside has trains, but at times that do not belong together
    for seed in 0..8 {
        let mut r = Rng(50 + seed);
        let sites: Vec<Site> = (0..8)
            .map(|g| {
                let runs = traffic(1, 40, &mut r);
                let mut s = signals(&[g], &runs).remove(0);
                s.wiu = format!("7802999{g:03}03");
                s
            })
            .collect();
        let l = learn(&sites, &class);
        assert!(l.parts.is_empty(), "seed {seed}: {l:?}");
    }
}

#[test]
fn a_train_that_reverses_does_not_change_the_line() {
    let mut r = Rng(5);
    let mut runs = traffic(8, 24, &mut r);
    let t = runs.last().unwrap()[0].1 + 3 * HOUR;
    // up to the fifth wayside, a stop, and back again: two times
    for k in 0..2 {
        let up = run(0..5, t + k * 5 * HOUR, &mut r);
        let back = run((0..5).rev(), up[4].1 + 40 * MIN, &mut r);
        runs.extend([up, back]);
    }
    let sites = signals(&[1, 2, 3, 4, 5, 6, 7, 8], &runs);
    let l = learn(&sites, &class);
    assert_line(&l, &[0, 1, 2, 3, 4, 5, 6, 7]);
    // the reversing train is one each way
    let trk = Route::new(&sites, &l.parts[0], 802, 999).tracks(&changes_of(&sites));
    let last: Vec<bool> = trk[trk.len() - 4..].iter().map(|t| t.rising).collect();
    assert_eq!(last, vec![true, false, true, false]);
}

#[test]
fn a_signal_that_contradicts_itself_has_no_facing() {
    let mut r = Rng(6);
    let runs = traffic(8, 40, &mut r);
    let mut sites = signals(&[1, 2, 3, 4, 5, 6, 7, 8], &runs);
    // wayside 4: the two signals change places for every second pair of trains
    let half = |t: i64| (t / (4 * HOUR)) % 2 == 0;
    for c in &mut sites[4].changes {
        if half(c.0) {
            c.1.reverse();
        }
    }
    let l = learn(&sites, &class);
    let p = &l.parts[0];
    assert!(
        !p.facing.contains_key(&(4, 0)) || !p.facing.contains_key(&(4, 1)),
        "{p:?}"
    );
    // the others are as before
    let rest: Vec<usize> = order(&l, 0).into_iter().filter(|w| *w != 4).collect();
    assert_eq!(rest, vec![0, 1, 2, 3, 5, 6, 7]);
    assert!(p.facing.iter().all(|(n, f)| n.0 == 4 || f.0 == (n.1 == 1)));
}

#[test]
fn a_branch_is_not_put_into_the_order() {
    // 0 1 2 3 then 4 5 6 7, or the branch 8 9 with fewer trains
    let mut r = Rng(7);
    let mut t = HOUR;
    let mut runs = Vec::new();
    for k in 0..60 {
        t += ((0.8 + 0.8 * r.next()) * HOUR as f64) as i64;
        let mut path: Vec<usize> = if k % 6 >= 4 {
            vec![0, 1, 2, 3, 8, 9]
        } else {
            (0..8).collect()
        };
        if k % 2 == 1 {
            path.reverse();
        }
        // on the branch the wayside numbers do not run with the places: signals by position
        runs.push(run(path, t, &mut r));
    }
    let sites = signals(&[1, 2, 3, 4, 5, 6, 7, 8, 21, 22], &runs);
    let l = learn(&sites, &class);
    assert_line(&l, &[0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(l.unplaced, vec![(8, "other_track"), (9, "other_track")]);
}

#[test]
fn two_lines_without_common_trains_are_two_parts() {
    let mut r = Rng(8);
    let a = traffic(6, 24, &mut r);
    let b: Vec<Run> = traffic(5, 24, &mut r)
        .into_iter()
        .map(|run| {
            run.into_iter()
                .map(|(w, t)| (w + 6, t + 17 * MIN))
                .collect()
        })
        .collect();
    let runs: Vec<Run> = a.into_iter().chain(b).collect();
    let sites = signals(&[1, 2, 3, 4, 5, 6, 11, 12, 13, 14, 15], &runs);
    let l = learn(&sites, &class);
    assert_eq!(l.parts.len(), 2, "{l:?}");
    assert_eq!(order(&l, 0), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(order(&l, 1), vec![6, 7, 8, 9, 10]);
}

#[test]
fn repeated_messages_do_not_count_two_times() {
    let mut r = Rng(9);
    // 3 trains each way; each change stored three times, and a drop with a flicker
    let runs = traffic(8, 6, &mut r);
    let mut sites = signals(&[1, 2, 3, 4, 5, 6, 7, 8], &runs);
    for s in &mut sites {
        let mut before = vec![3, 3];
        let mut out = Vec::new();
        for (t, c) in &s.changes {
            out.push((*t, c.clone()));
            if (0..2).any(|i| before[i] == 3 && c[i] == 15) {
                out.push((t + 4_000, before.clone()));
            }
            out.extend([(t + 8_000, c.clone()), (t + 12_000, c.clone())]);
            before.clone_from(c);
        }
        s.changes = out;
    }
    let ev = drops(&sites, &class);
    assert!(ev.values().all(|v| v.len() <= 6), "{ev:?}");
    assert!(learn(&sites, &class).parts.is_empty());
}

#[test]
fn signals_set_to_stop_together_are_not_a_train() {
    let s = Site {
        wiu: "780299900103".into(),
        name: None,
        group: 1,
        changes: vec![
            (0, vec![3, 3]),
            (HOUR, vec![15, 15]),
            (2 * HOUR, vec![3, 15]),
        ],
    };
    assert!(drops(&[s], &class).is_empty());
}

#[test]
fn unlikely_is_the_binomial_tail() {
    // 3 or more of 4 with p = 0.5: 5/16
    assert!((unlikely(4, 3, 0.5) + (5.0f64 / 16.0).log10()).abs() < 1e-9);
    // all 10 with p = 0.1: 1e-10
    assert!((unlikely(10, 10, 0.1) - 10.0).abs() < 1e-9);
    assert_eq!(unlikely(10, 1, 0.5), 0.0);
}

fn db_with(railroad: i64, sites: &[Site]) -> Db {
    let mut d = Db::open(":memory:", 900_000).unwrap();
    let tx = d.conn.transaction().unwrap();
    for s in sites {
        let wiu = s.wiu.replacen("802", &railroad.to_string(), 1);
        tx.execute(
            "INSERT INTO itc_waysides (wiu, railroad, line, grp, ss, messages, changes) VALUES (?1, ?2, 999, ?3, 3, 0, 0)",
            params![wiu, railroad, s.group],
        )
        .unwrap();
        for (t, c) in &s.changes {
            let dev: Vec<Value> = c
                .iter()
                .map(|c| json!({"device": "signal", "code": c}))
                .collect();
            tx.execute(
                "INSERT INTO itc_wayside_changes (wiu, ts_ms, link_type, status, devices, changed) VALUES (?1, ?2, 51, '', ?3, '[]')",
                params![wiu, t, Value::Array(dev).to_string()],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    d
}

#[test]
fn the_api_answer() {
    let mut r = Rng(10);
    let runs = traffic(6, 24, &mut r);
    let sites = signals(&[10, 20, 30, 40, 50, 60], &runs);
    let now = 5 * 24 * HOUR;
    let mut d = db_with(802, &sites);
    let v = d.learned_lines(now).unwrap();
    let l = &v["lines"][0];
    assert_eq!(v["status"], "inferred");
    assert_eq!(
        (&l["railroad"], &l["line"], &l["state"]),
        (&json!(802), &json!(999), &json!("learned"))
    );
    assert_eq!(l["line_data"], false);
    let p = &l["parts"][0];
    assert_eq!(p["waysides"].as_array().unwrap().len(), 6);
    assert_eq!(p["waysides"][0]["minutes"], 0.0);
    assert_eq!(p["group_order"], true);
    assert_eq!(p["first_signal"], "falling");
    assert_eq!(
        p["trains_rising"].as_i64().unwrap() + p["trains_falling"].as_i64().unwrap(),
        24
    );
    assert_eq!(p["trains"].as_array().unwrap().len(), MAX_TRAINS);
    assert_eq!(p["differs"], json!([]));
    // an import that says the opposite: it is not changed, the answer names the signals
    d.import_lines(
        "railroad\tline\trising\tfalling\tfirst_signal\n802\t999\tnorth\tsouth\trising\n",
        1,
    )
    .unwrap();
    let l = &d.learned_lines(now).unwrap()["lines"][0];
    assert_eq!(l["line_data"], true);
    let x = &l["parts"][0]["differs"][0];
    assert_eq!(
        (&x["n"], &x["learned"], &x["imported"]),
        (&json!(1), &json!("falling"), &json!("rising"))
    );
    assert!(d.itc_lines().unwrap()[0].first_signal_rising);
    // changes older than DAYS are not read
    let v = d.learned_lines(now + (DAYS + 5) * 24 * HOUR).unwrap();
    assert_eq!(v["lines"], json!([]));
    // a railroad without a code table: nothing is guessed
    let v = db_with(899, &sites).learned_lines(now).unwrap();
    assert_eq!(v["lines"][0]["state"], "no_codes");
    assert_eq!(v["lines"][0]["parts"], json!([]));
}

/// The learner against imported line data, on a copy of a hub's stored changes (private; the
/// file of `prod_waysides`). The learner sees only times and codes; the import is the truth to
/// compare with: mileposts for the order, `first_signal` for the facing, the train model's
/// tracks for the directions. Prints counts only.
#[test]
#[ignore]
fn prod_learn() {
    let (Ok(path), Ok(wf), Ok(lf)) = (
        std::env::var("FREDHUB_PROD_WAYSIDES"),
        std::env::var("FREDHUB_WAYSIDES"),
        std::env::var("FREDHUB_LINES"),
    ) else {
        eprintln!("SKIP: FREDHUB_PROD_WAYSIDES, FREDHUB_WAYSIDES or FREDHUB_LINES not set");
        return;
    };
    let p: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut d = Db::open(":memory:", 900_000).unwrap();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    let line = d.itc_lines().unwrap().remove(0);
    let hand = d.model_waysides().unwrap();
    let mut sites = Vec::new();
    for w in p["waysides"].as_array().unwrap() {
        if w["railroad"] != line.railroad || w["line"] != line.line {
            continue;
        }
        let wiu = w["wiu"].as_str().unwrap();
        let mut changes: Vec<(i64, Vec<u8>)> = p["history"][wiu]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let s = c["devices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|d| d["device"] == "signal");
                (
                    c["ts_ms"].as_i64().unwrap(),
                    s.map(|d| d["code"].as_u64().unwrap() as u8).collect(),
                )
            })
            .collect();
        changes.sort();
        sites.push(Site {
            wiu: wiu.into(),
            name: None,
            group: w["group"].as_i64().unwrap(),
            changes,
        });
    }
    let table = codes::table(line.railroad as u16).unwrap();
    let class = |c: u8| table.class(c).0;
    // the import's view: mileposts (else the group number between them), tracks
    let mp = |s: &Site| {
        hand.iter()
            .find(|w| w.wiu == s.wiu)
            .and_then(|w| w.milepost)
            .map(|m| line.cont(m))
    };
    let truth = |sites: &[Site]| {
        train_model::tracks(&Inputs {
            lines: vec![line.clone()],
            waysides: hand.clone(),
            changes: sites
                .iter()
                .flat_map(|s| {
                    s.changes.iter().map(|(t, c)| Change {
                        wiu: s.wiu.clone(),
                        ts_ms: *t,
                        signals: c.clone(),
                        ..Default::default()
                    })
                })
                .collect(),
            ..Default::default()
        })
    };
    let all = truth(&sites);
    let mut starts: Vec<i64> = all.iter().map(|t| t.passages[0].drop_ms).collect();
    starts.sort_unstable();
    eprintln!(
        "{} waysides heard, {} trains by the import",
        sites.len(),
        all.len()
    );
    eprintln!("trains | from | placed | order wrong | facing ok wrong unknown | trains ok wrong not found extra | parts");
    let mut wrong_facing: BTreeMap<(i64, usize), usize> = BTreeMap::new();
    for n in [5, 10, 20, 50, all.len()] {
        for from in [0, all.len() / 4, all.len() / 2, all.len() * 3 / 4] {
            if from + n > all.len() {
                continue;
            }
            let (a, b) = (
                starts[from] - MIN,
                starts.get(from + n).map_or(i64::MAX, |t| t - MIN),
            );
            let cut: Vec<Site> = sites
                .iter()
                .map(|s| Site {
                    changes: s
                        .changes
                        .iter()
                        .filter(|c| (a..b).contains(&c.0))
                        .cloned()
                        .collect(),
                    ..s.clone()
                })
                .collect();
            let l = learn(&cut, &class);
            let want = truth(&cut);
            let (mut placed, mut bad, mut ok, mut wrong, mut unknown) = (0, 0, 0, 0, 0);
            let (mut t_ok, mut t_wrong, mut extra) = (0, 0, 0);
            let mut found = BTreeSet::new();
            for part in &l.parts {
                placed += part.order.len();
                // order: neighbours that the mileposts put the other way
                let m: Vec<f64> = part.order.iter().filter_map(|o| mp(&cut[o.0])).collect();
                bad += m.windows(2).filter(|w| w[1] < w[0]).count();
                for (node, f) in &part.facing {
                    if f.0 == line.signal_rising(&sites[node.0].wiu, node.1) {
                        ok += 1;
                    } else {
                        wrong += 1;
                        *wrong_facing
                            .entry((cut[node.0].group, node.1 + 1))
                            .or_default() += 1;
                    }
                }
                for t in Route::new(&cut, part, 802, line.line).tracks(&changes_of(&cut)) {
                    // the same train: most of its passages are in one of the import's tracks
                    let same = |u: &train_model::Track| {
                        t.passages
                            .iter()
                            .filter(|x| {
                                u.passages.iter().any(|y| {
                                    x.wiu == y.wiu && (x.drop_ms - y.drop_ms).abs() < SAME_MS
                                })
                            })
                            .count()
                    };
                    match want.iter().enumerate().max_by_key(|(_, u)| same(u)) {
                        Some((k, u)) if 2 * same(u) >= t.passages.len() => {
                            found.insert(k);
                            if u.rising == t.rising {
                                t_ok += 1
                            } else {
                                t_wrong += 1
                            }
                        }
                        _ => {
                            extra += 1;
                            if n == all.len() {
                                let g = |x: &train_model::Passage| {
                                    cut.iter().find(|s| s.wiu == x.wiu).unwrap().group
                                };
                                eprintln!(
                                    "  extra: {} {:?}",
                                    t.rising,
                                    t.passages
                                        .iter()
                                        .map(|x| (
                                            g(x),
                                            (x.drop_ms - t.passages[0].drop_ms) / 60_000
                                        ))
                                        .collect::<Vec<_>>()
                                );
                            }
                        }
                    }
                }
            }
            for (w, s) in cut.iter().enumerate() {
                let n = s.changes.last().map_or(0, |c| c.1.len());
                unknown += (0..n)
                    .filter(|i| !l.parts.iter().any(|p| p.facing.contains_key(&(w, *i))))
                    .count();
            }
            eprintln!(
                "{n:4} | {from:3} | {placed}/{} | {bad} | {ok} {wrong} {unknown} | {t_ok} {t_wrong} {} {extra} | {:?}",
                cut.iter().filter(|s| !s.changes.is_empty()).count(),
                want.len() - found.len(),
                l.parts.iter().map(|p| p.order.len()).collect::<Vec<_>>()
            );
        }
    }
    eprintln!("facing that is not the import's, (group, signal): runs {wrong_facing:?}");
    let t = std::time::Instant::now();
    let l = learn(&sites, &class);
    eprintln!(
        "{} ms for all; unplaced {:?}",
        t.elapsed().as_millis(),
        l.unplaced
            .iter()
            .map(|(w, r)| (sites[*w].group, *r))
            .collect::<Vec<_>>()
    );
}

/// The hub's records of a line without an import: `runs` trains, each heard with its rear device
/// near `x` minutes from the first site. Returns the routes, the inputs, and the head times there.
fn route_case(n: usize, rear: bool) -> (Vec<std::sync::Arc<Route>>, Inputs, Vec<i64>) {
    let mut r = Rng(21);
    let runs = traffic(8, n, &mut r);
    let sites = signals(&[10, 20, 30, 40, 50, 60, 70, 80], &runs);
    // the receiver is half way between the sites 3 and 4
    let heads: Vec<i64> = runs
        .iter()
        .map(|run| {
            let at = |w: usize| run.iter().find(|p| p.0 == w).unwrap().1;
            (at(3) + at(4)) / 2
        })
        .collect();
    let d = db_with(802, &sites);
    if rear {
        for (k, h) in heads.iter().enumerate() {
            let rec = json!({"eot": {"closest": {"ms": h + REAR_MS}}}).to_string();
            d.conn
                .execute(
                    "INSERT INTO train_records (id, anchor_ms, start_ms, end_ms, keys, record) VALUES (?1, ?2, ?2, ?2, '', ?3)",
                    params![k as i64 + 1, h, rec],
                )
                .unwrap();
        }
    }
    let now = heads[n - 1] + HOUR;
    let routes: Vec<_> = d
        .learned_routes(now)
        .unwrap()
        .into_iter()
        .map(std::sync::Arc::new)
        .collect();
    let inp = d.train_inputs(0, now, 0, 120_000, &[], None).unwrap();
    (routes, inp, heads)
}

#[test]
fn trains_without_an_import_get_records_and_a_time_at_the_receiver() {
    let (routes, mut inp, heads) = route_case(24, true);
    assert_eq!(routes.len(), 1);
    let x = routes[0].station.unwrap();
    let (a, b) = (routes[0].order[3].minutes, routes[0].order[4].minutes);
    assert!((x - (a + b) / 2.0).abs() < 0.5, "{x} between {a} and {b}");
    assert!(
        train_model::build(&inp).is_empty(),
        "nothing without the routes"
    );
    inp.add_routes(&routes);
    let recs = train_model::build(&inp);
    assert_eq!(recs.len(), 24);
    for r in &recs {
        let h = r["at_station"]["head_ms"].as_i64().unwrap();
        assert!(heads.iter().any(|t| (t - h).abs() < 40_000), "{r}");
        assert_eq!(r["at_station"]["method"], "learned_place");
        assert_eq!(r["line"]["learned"], true);
        // no compass and no miles: said, not guessed
        assert!(r["direction"]["value"].is_null());
        let first = r["waysides"][0]["group"].as_i64().unwrap();
        let end = if first < 40 {
            "780299908003"
        } else {
            "780299901003"
        };
        assert_eq!(r["direction"]["towards"]["wiu"], end);
        assert_eq!(r["none"]["direction"], "no_compass");
        assert_eq!(r["none"]["speed_wayside"], "no_mileposts");
        assert!(r["speeds"]["wayside"].is_null() && r["length"]["block"].is_null());
    }
}

#[test]
fn without_rear_devices_the_place_of_the_receiver_stays_unknown() {
    let (routes, mut inp, _) = route_case(24, false);
    assert_eq!(routes[0].station, None);
    inp.add_routes(&routes);
    let recs = train_model::build(&inp);
    assert_eq!(recs.len(), 24);
    for r in &recs {
        assert!(r["at_station"].is_null() && r["line"]["minutes_left"].is_null());
        assert_eq!(r["none"]["at_station"], "place_not_known");
    }
}

#[test]
fn rear_devices_at_random_times_give_no_place() {
    let (routes, inp, heads) = route_case(24, true);
    let trk = routes[0].tracks(&inp.changes);
    let mut r = Rng(5);
    let span = (heads[23] - heads[0]) as f64;
    let any: Vec<i64> = (0..40)
        .map(|_| heads[0] + (r.next() * span) as i64)
        .collect();
    assert_eq!(place(&routes[0], &trk, &any), None);
    // few: not yet
    let few: Vec<i64> = heads[..3].iter().map(|h| h + REAR_MS).collect();
    assert_eq!(place(&routes[0], &trk, &few), None);
}

#[test]
fn an_import_wins_over_the_learned_route() {
    let (routes, mut inp, _) = route_case(24, true);
    inp.lines.push(Line {
        railroad: 802,
        line: 999,
        rising: "north".into(),
        falling: "south".into(),
        status: "inferred".into(),
        ..Default::default()
    });
    let want = train_model::build(&inp);
    inp.add_routes(&routes);
    assert_eq!(inp.lines.len(), 1);
    assert_eq!(train_model::build(&inp), want);
    assert!(want.iter().all(|r| r["direction"]["value"].is_string()));
}

#[test]
fn a_train_on_a_learned_route_on_the_live_page() {
    use crate::active::{activate, Geo};
    let (routes, inp, heads) = route_case(24, true);
    let geo = Geo::new(Vec::new(), inp.waysides.clone(), None);
    let state = |now: i64| {
        let mut i = inp.until(now);
        i.add_routes(&routes);
        let recs = train_model::build(&i);
        let mut a: Vec<Value> = recs.iter().filter_map(|r| activate(r, &geo, now)).collect();
        assert!(a.len() < 2, "one train at a time");
        a.pop()
    };
    // a train up the line, from site 0; the third site makes it a train
    let h = heads[20];
    let on_way = state(h - 30_000).unwrap();
    assert_eq!(on_way["state"], "approaching", "{on_way}");
    assert!(on_way["distance_mi"].is_null() && on_way["position"].is_null());
    // the arrival comes from the usual minutes and the pace of this train
    let eta = on_way["eta_s"].as_f64().unwrap();
    let error = on_way["eta_error_s"].as_f64().unwrap();
    assert!((eta - 30.0).abs() <= error && error < 90.0, "{on_way}");
    let at = on_way["eta_ms"].as_f64().unwrap();
    assert!((at - (h - 30_000) as f64 - eta * 1000.0).abs() <= 500.0); // eta_s is in whole seconds
                                                                       // the head time is known at the next site
    let here = state(h + 2 * MIN + 45_000).unwrap();
    assert!(here["head_ms"].is_i64(), "{here}");
    assert_ne!(here["state"], "approaching");
    assert!(state(h + 40 * MIN).is_none());
    // the record as it is stored: without the arrival
    let mut rec = on_way.clone();
    for k in ["eta_s", "eta_error_s", "eta_ms"] {
        rec.as_object_mut().unwrap().remove(k);
    }
    // far out: not shown, with the reason
    let far: Value = {
        let mut r = rec.clone();
        r["line"]["minutes_left"] = json!(45.0);
        activate(&r, &geo, h - 30_000).unwrap()
    };
    assert_eq!(far["hidden"], "too_far_time");
    assert!(far["eta_s"].is_null());

    // half as fast as usual: the minutes left count double
    let with = |pace: f64, left: f64, next: f64, after_ms: i64| -> Value {
        let mut r = rec.clone();
        r["line"]["pace"] = json!(pace);
        r["line"]["minutes_left"] = json!(left);
        r["line"]["minutes_to_next"] = json!(next);
        let last = r["waysides"].as_array().unwrap().last().unwrap()["head_ms"].as_i64();
        activate(&r, &geo, last.unwrap() + after_ms).unwrap()
    };
    assert_eq!(with(1.0, 10.0, 4.0, MIN)["eta_s"], json!(540.0));
    assert_eq!(with(2.0, 10.0, 4.0, MIN)["eta_s"], json!(1140.0));
    // late at the next site: it is slow or stands, so no arrival time
    let late = with(1.0, 10.0, 4.0, 8 * MIN);
    assert_eq!(late["state"], "approaching");
    assert!(late["eta_s"].is_null() && late["eta_error_s"].is_null());
}

#[test]
fn the_pace_and_the_next_site_of_a_learned_route() {
    let stop = |wiu: &str, minutes: f64| Stop {
        wiu: wiu.into(),
        minutes,
        ..Default::default()
    };
    let route = Route {
        order: vec![
            stop("a", 0.0),
            stop("b", 4.0),
            stop("c", 10.0),
            stop("d", 13.0),
        ],
        facing: [("a", true), ("b", false), ("c", true), ("d", false)]
            .map(|(w, up)| ((w.to_string(), 0), up))
            .into(),
        ..Default::default()
    };
    // a site without a signal for this direction does not count
    assert_eq!(route.minutes_to_next("a", true), Some(10.0));
    assert_eq!(route.minutes_to_next("d", false), Some(9.0));
    assert_eq!(route.minutes_to_next("c", true), None);
}

/// Learned routes against imported line data on a copy of a hub's database (private; the copy is
/// changed): `FREDHUB_ROUTE_DB`, `FREDHUB_STATION` (lat,lon). Prints counts only.
#[test]
#[ignore]
fn prod_routes() {
    let (Ok(path), Ok(st)) = (
        std::env::var("FREDHUB_ROUTE_DB"),
        std::env::var("FREDHUB_STATION"),
    ) else {
        eprintln!("SKIP: FREDHUB_ROUTE_DB or FREDHUB_STATION not set");
        return;
    };
    let (la, lo) = st.split_once(',').unwrap();
    let station = Some((la.parse().unwrap(), lo.parse().unwrap()));
    let db = std::sync::Mutex::new(Db::open(&path, 900_000).unwrap());
    let now: i64 = {
        let d = db.lock().unwrap();
        d.conn
            .query_row("SELECT MAX(ts_ms) FROM itc_wayside_changes", [], |r| {
                r.get(0)
            })
            .unwrap()
    };
    train_model::rebuild_all(&db, now, 0, 120_000, &[], station).unwrap();
    let truth = db.lock().unwrap().train_records(0, 100_000).unwrap();
    let ways = db.lock().unwrap().model_waysides().unwrap();
    let line = db.lock().unwrap().itc_lines().unwrap().remove(0);
    let sm = train_model::station_on_line(&Inputs {
        lines: vec![line.clone()],
        waysides: ways.clone(),
        station,
        ..Default::default()
    })
    .unwrap()
    .mp;
    db.lock()
        .unwrap()
        .conn
        .execute("DELETE FROM itc_lines", [])
        .unwrap();
    let t0 = std::time::Instant::now();
    let routes = db.lock().unwrap().learned_routes(now).unwrap();
    eprintln!("learned in {:?}: {} routes", t0.elapsed(), routes.len());
    let d = db.lock().unwrap();
    let closest: Vec<i64> = truth
        .iter()
        .filter_map(|r| r["eot"]["closest"]["ms"].as_i64())
        .collect();
    let joined = truth
        .iter()
        .filter(|r| r["at_station"].is_object() && r["eot"].is_object())
        .count();
    let with = truth.iter().filter(|r| r["waysides"].is_array()).count();
    let at_st = truth.iter().filter(|r| r["at_station"].is_object()).count();
    eprintln!("import: {} records, {with} with signals, {at_st} at the station, {joined} of them with EOT; {} EOT with closest", truth.len(), closest.len());
    let sites: Vec<Site> = d
        .heard_lines(now, |_, _| true)
        .unwrap()
        .into_values()
        .flatten()
        .collect();
    for r in &routes {
        let trk = r.tracks(&changes_of(&sites));
        let p = place(r, &trk, &closest);
        // the true place: the station milepost between the learned minutes of the sites around it
        let mut m: Vec<(f64, f64)> = r
            .order
            .iter()
            .filter_map(|s| {
                let w = ways.iter().find(|w| w.wiu == s.wiu)?;
                Some((line.cont(w.milepost?), s.minutes))
            })
            .collect();
        m.sort_by(|a, b| a.0.total_cmp(&b.0));
        let t = m
            .windows(2)
            .find(|w| w[0].0 <= sm && sm <= w[1].0)
            .map(|w| w[0].1 + (sm - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1));
        eprintln!(
            "{} sites, {:.1} min, {} tracks; place {:?}, by the import {:?}",
            r.order.len(),
            r.order.last().unwrap().minutes,
            trk.len(),
            p,
            t
        );
        // per train: the head time at the learned place against the one by the import
        let mut diff = Vec::new();
        let mut none = 0;
        for x in truth.iter().filter(|x| x["at_station"].is_object()) {
            let h = x["at_station"]["head_ms"].as_i64().unwrap();
            let best = trk
                .iter()
                .filter_map(|t| r.head_at(t, p?.0))
                .map(|v| (v.0 - h) as f64 / 1000.0)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()));
            match best.filter(|b| b.abs() < 900.0) {
                Some(b) => diff.push(b),
                None => none += 1,
            }
        }
        diff.sort_by(f64::total_cmp);
        let q = |f: f64| {
            diff.get((f * (diff.len().max(1) - 1) as f64) as usize)
                .copied()
        };
        eprintln!(
            "head time minus import, s: n {}, 10% {:?}, 50% {:?}, 90% {:?}; none {none}",
            diff.len(),
            q(0.1),
            q(0.5),
            q(0.9)
        );
    }
    // the records with the learned routes against those with the import, matched by a signal passed
    let mut inp = d.train_inputs(0, now, 0, 120_000, &[], station).unwrap();
    inp.add_routes(
        &routes
            .iter()
            .cloned()
            .map(std::sync::Arc::new)
            .collect::<Vec<_>>(),
    );
    let got = train_model::build(&inp);
    let key = |r: &Value| -> HashSet<(String, i64)> {
        r["waysides"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| {
                (
                    w["wiu"].as_str().unwrap().into(),
                    w["head_heard_ms"]
                        .as_i64()
                        .unwrap_or(w["head_ms"].as_i64().unwrap()),
                )
            })
            .collect()
    };
    let unit = |r: &Value| r["eot"]["unit_addr"].as_i64();
    let locos = |r: &Value| {
        r["locos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["radio_id"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>()
    };
    let mut c: BTreeMap<&str, usize> = BTreeMap::new();
    let with: Vec<&Value> = got.iter().filter(|r| r["waysides"].is_array()).collect();
    let mut hit = HashSet::new();
    for t in truth.iter().filter(|r| r["waysides"].is_array()) {
        let k = key(t);
        let Some((i, g)) = with
            .iter()
            .enumerate()
            .max_by_key(|(_, g)| key(g).intersection(&k).count())
            .filter(|(_, g)| key(g).intersection(&k).count() > 0)
        else {
            *c.entry("track missing").or_default() += 1;
            continue;
        };
        hit.insert(i);
        *c.entry("track found").or_default() += 1;
        *c.entry(match (unit(t), unit(g)) {
            (None, None) => "eot none both",
            (Some(a), Some(b)) if a == b => "eot same",
            (Some(_), Some(_)) => "eot OTHER",
            (Some(_), None) => "eot lost",
            _ => "eot extra",
        })
        .or_default() += 1;
        *c.entry(match (t["dpu"]["id"].as_i64(), g["dpu"]["id"].as_i64()) {
            (None, None) => "dpu none both",
            (a, b) if a == b => "dpu same",
            (Some(_), Some(_)) => "dpu OTHER",
            (Some(_), None) => "dpu lost",
            _ => "dpu extra",
        })
        .or_default() += 1;
        let (a, b) = (locos(t), locos(g));
        *c.entry("locos same").or_default() += a.intersection(&b).count();
        *c.entry("locos lost").or_default() += a.difference(&b).count();
        *c.entry("locos extra").or_default() += b.difference(&a).count();
    }
    *c.entry("track extra").or_default() += with.len() - hit.len();
    eprintln!("{} records (import {}): {c:#?}", got.len(), truth.len());
}

/// (way of the estimate, minutes left by it, estimate - real, late at the next site)
type Guess = (usize, f64, f64, bool);

/// Estimated arrivals on a learned route against the real ones, on a copy of a hub's stored changes
/// (private; the file of `prod_waysides`). The route comes from the first days, the trains from the
/// days after them. The import gives only the place of the receiver. Prints counts only.
#[test]
#[ignore]
fn prod_eta() {
    let (Ok(path), Ok(wf), Ok(lf)) = (
        std::env::var("FREDHUB_PROD_WAYSIDES"),
        std::env::var("FREDHUB_WAYSIDES"),
        std::env::var("FREDHUB_LINES"),
    ) else {
        eprintln!("SKIP: FREDHUB_PROD_WAYSIDES, FREDHUB_WAYSIDES or FREDHUB_LINES not set");
        return;
    };
    let p: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut d = Db::open(":memory:", 900_000).unwrap();
    d.import_waysides(&std::fs::read_to_string(wf).unwrap(), 1)
        .unwrap();
    d.import_lines(&std::fs::read_to_string(lf).unwrap(), 1)
        .unwrap();
    let line = d.itc_lines().unwrap().remove(0);
    let hand = d.model_waysides().unwrap();
    let mut sites = Vec::new();
    for w in p["waysides"].as_array().unwrap() {
        if w["railroad"] != line.railroad || w["line"] != line.line {
            continue;
        }
        let wiu = w["wiu"].as_str().unwrap();
        let mut changes: Vec<(i64, Vec<u8>)> = p["history"][wiu]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let s = c["devices"].as_array().unwrap().iter();
                let s = s.filter(|d| d["device"] == "signal");
                let codes = s.map(|d| d["code"].as_u64().unwrap() as u8).collect();
                (c["ts_ms"].as_i64().unwrap(), codes)
            })
            .collect();
        changes.sort();
        let group = w["group"].as_i64().unwrap();
        sites.push(Site {
            wiu: wiu.into(),
            name: None,
            group,
            changes,
        });
    }
    let groups: BTreeSet<i64> = sites.iter().map(|s| s.group).collect();
    eprintln!("{} sites, {} group numbers", sites.len(), groups.len());
    let class = |c: u8| codes::table(line.railroad as u16).unwrap().class(c).0;
    let (a, b) = sites
        .iter()
        .flat_map(|s| s.changes.iter().map(|c| c.0))
        .fold((i64::MAX, 0), |(a, b), t| (a.min(t), b.max(t)));
    let split = a + (b - a) * 6 / 10;
    let part = |from: i64, to: i64| -> Vec<Site> {
        let cut = |s: &Site| {
            s.changes
                .iter()
                .filter(|c| (from..to).contains(&c.0))
                .cloned()
                .collect()
        };
        sites
            .iter()
            .map(|s| Site {
                changes: cut(s),
                ..s.clone()
            })
            .collect()
    };
    let (old, new) = (part(a, split), part(split, i64::MAX));
    let l = learn(&old, &class);
    let mut route = Route::new(&old, &l.parts[0], 802, line.line);
    let station = (
        p["station"][0].as_f64().unwrap(),
        p["station"][1].as_f64().unwrap(),
    );
    let sm = train_model::station_on_line(&Inputs {
        lines: vec![line.clone()],
        waysides: hand.clone(),
        station: Some(station),
        ..Default::default()
    })
    .unwrap()
    .mp;
    let mut m: Vec<(f64, f64)> = route
        .order
        .iter()
        .filter_map(|s| {
            let w = hand.iter().find(|w| w.wiu == s.wiu)?;
            Some((line.cont(w.milepost?), s.minutes))
        })
        .collect();
    m.sort_by(|a, b| a.0.total_cmp(&b.0));
    route.station = m
        .windows(2)
        .find(|w| w[0].0 <= sm && sm <= w[1].0)
        .map(|w| w[0].1 + (sm - w[0].0) / (w[1].0 - w[0].0) * (w[1].1 - w[0].1));
    let x = route.station.unwrap();
    let trk = route.tracks(&changes_of(&new));
    eprintln!(
        "{} sites in order, {} trains after the learned days",
        route.order.len(),
        trk.len()
    );
    let mut rows: Vec<Guess> = Vec::new();
    for t in &trk {
        let Some((real, _)) = route.head_at(t, x) else {
            continue;
        };
        for (i, q) in t.passages.iter().enumerate().skip(1) {
            let left = route.minutes_left(&q.wiu, t.rising).unwrap();
            if left <= 0.0 {
                break;
            }
            let at = |k: usize| route.minutes(&t.passages[k].wiu).unwrap();
            // the pace of the last sites
            let from = i.saturating_sub(2);
            let took = (q.drop_ms - t.passages[from].drop_ms) as f64 / MIN as f64;
            let pace = (took / (at(i) - at(from)).abs()).clamp(0.67, 2.0);
            // the next site on the way that has a facing for this direction
            let next = route
                .order
                .iter()
                .filter(|s| {
                    route
                        .facing
                        .iter()
                        .any(|(n, f)| n.0 == s.wiu && *f == t.rising)
                })
                .filter_map(|s| {
                    let d = (s.minutes - at(i)) * if t.rising { 1.0 } else { -1.0 };
                    (d > 0.05).then_some(d)
                })
                .fold(f64::MAX, f64::min);
            let until = t.passages.get(i + 1).map_or(real, |n| n.drop_ms).min(real);
            let mut now = q.drop_ms + 15_000;
            while now < until {
                let gone = (now - q.drop_ms) as f64 / MIN as f64;
                let real_left = (real - now) as f64 / MIN as f64;
                for (k, e) in [
                    left - gone,
                    left * pace - gone,
                    left * (1.0 + pace) / 2.0 - gone,
                ]
                .into_iter()
                .enumerate()
                {
                    if left <= crate::active::APPROACH_MAX_MIN {
                        rows.push((k, e, e - real_left, gone > 1.5 * next * pace.max(1.0) + 1.0));
                    }
                }
                now += 30_000;
            }
        }
    }
    let show = |name: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let q = |f: f64| {
            v.get((f * (v.len().max(1) - 1) as f64) as usize)
                .copied()
                .unwrap_or(f64::NAN)
        };
        eprintln!("  {name}: n {} | error min p5 {:.1} p10 {:.1} p25 {:.1} p50 {:.1} p75 {:.1} p90 {:.1} p95 {:.1}",
            v.len(), q(0.05), q(0.1), q(0.25), q(0.5), q(0.75), q(0.9), q(0.95));
    };
    for (k, name) in ["usual", "pace", "half pace"].iter().enumerate() {
        eprintln!("{name}");
        let of = |f: &dyn Fn(&Guess) -> bool| -> Vec<f64> {
            rows.iter()
                .filter(|r| r.0 == k && f(r))
                .map(|r| r.2)
                .collect()
        };
        show("all", of(&|_| true));
        show("said nothing (late)", of(&|r| r.3));
        for (lo, hi) in [
            (-99.0, 0.0),
            (0.0, 3.0),
            (3.0, 7.0),
            (7.0, 12.0),
            (12.0, 20.0),
        ] {
            show(
                &format!("{lo}..{hi} left"),
                of(&|r| !r.3 && r.1 > lo && r.1 <= hi),
            );
            let band = |r: &&Guess| r.0 == k && !r.3 && r.1 > lo && r.1 <= hi;
            let n = rows.iter().filter(band).count().max(1);
            let inside = |s: f64, c: f64| {
                rows.iter()
                    .filter(band)
                    .filter(|r| r.2.abs() <= s * r.1.max(0.0) + c)
                    .count()
                    * 100
                    / n
            };
            eprintln!(
                "     in 0.5t+0.5: {}% 0.5t+1: {}% 0.5t+2: {}%",
                inside(0.5, 0.5),
                inside(0.5, 1.0),
                inside(0.5, 2.0)
            );
        }
    }
}
