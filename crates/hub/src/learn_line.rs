//! What the trains show about a line that nobody has entered by hand: the order of its waysides,
//! which way each signal faces, and which way each train ran along that order.
//!
//! Input: the stored wayside changes and the railroad's code table (which codes are proceed and
//! which occupied). Nothing else: not the group numbers, not the mileposts or directions of an
//! import. Everything here is **inferred**, says how many trains show it, and stays unknown when
//! they are too few or do not agree. An order has two ends and no compass: "rising" means towards
//! the last wayside of the list, never north. Imported line data always wins; this only says
//! where the two do not agree.
//!
//! How:
//! 1. **Drops**: a signal that changes from proceed to occupied. When a train comes towards the
//!    back of a signal, that signal drops first (the block is taken) and the one that faces the
//!    train drops after it: a drop followed by a drop of another signal of the wayside is not counted.
//! 2. **Links**: signal q of one wayside drops again and again about the same time after signal p
//!    of another. The number of such pairs must be far above chance (`MIN_SCORE`) and be at least
//!    half of the drops of the signal with fewer.
//! 3. **Chains**: linked signals face the same way and get a place on a scale of travel time, from
//!    the strongest link to the weakest. A link that would put one wayside in two places is refused.
//! 4. The chains of the two directions are mirror images: they are laid over each other by the
//!    waysides that both have.
//! 5. **Checks**: a signal whose links do not agree with its place has no facing; of two waysides
//!    close together that share almost no trains (a branch), the one with fewer trains has no place.

use crate::db::Db;
use crate::train_model::{self, Change, Inputs, Line, Wayside};
use anyhow::Result;
use fredhub_core::itc::codes::{self, Class};
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const MIN: i64 = 60_000;
/// How far back the changes are read.
pub const DAYS: i64 = 30;
/// The newest drops of a signal that are used.
const MAX_DROPS: usize = 300;
/// Drops of one signal closer than this are one.
const SAME_MS: i64 = 90_000;
/// A later drop of another signal of the wayside within this time means that the train came from behind.
const BEHIND_MS: i64 = 20 * MIN;
/// Shortest and longest time between the drops of a link.
const LAG_MIN_MS: i64 = 20_000;
const LAG_MAX_MS: i64 = 30 * MIN;
/// The times of a link lie within this factor of its middle.
const SPREAD: f64 = 1.6;
/// Trains that a link needs.
const MIN_TRAINS: usize = 4;
/// How unlikely a link is by chance, as -log10 of the probability.
const MIN_SCORE: f64 = 6.0;
/// The part of the drops (of the signal with fewer) that a link explains.
const MIN_SHARE: f64 = 0.5;
/// Two chains put a shared wayside at the same place when they differ by less.
const PLACE_MS: f64 = 3.0 * MIN as f64;
/// Waysides that a part of a line needs to be shown.
const MIN_SITES: usize = 4;
/// Neighbours that share fewer trains than this (of the one with fewer) are not on one track.
const APART_SHARE: f64 = 0.2;
const APART_DROPS: usize = 5;
/// The part of the waysides between its first and last one that a train must have passed.
const TRAIN_SHARE: f64 = 0.5;
/// A train needs at least this part of the usual travel time.
const FASTEST: f64 = 0.5;
/// The newest trains listed for a part.
const MAX_TRAINS: usize = 20;

/// A signal: (wayside index, signal from 0).
type Node = (usize, usize);

/// One wayside's stored changes, oldest first: time and signal codes.
#[derive(Debug, Clone, Default)]
pub struct Site {
    pub wiu: String,
    pub group: i64,
    pub changes: Vec<(i64, Vec<u8>)>,
}

/// A piece of the line whose waysides are in order.
#[derive(Debug, Clone, Default)]
pub struct Part {
    /// (wayside index, place in minutes of travel from the first), in order.
    pub order: Vec<(usize, f64)>,
    /// Signals with a known facing: true = for trains towards the end of the list, and the
    /// trains of the signal's best link.
    pub facing: BTreeMap<Node, (bool, usize)>,
}

#[derive(Debug, Clone, Default)]
pub struct Learned {
    /// Most waysides first.
    pub parts: Vec<Part>,
    /// Waysides without a place: index, reason (`few_trains`, `not_linked`, `other_track`).
    pub unplaced: Vec<(usize, &'static str)>,
}

#[derive(Debug, Clone, Copy)]
struct Link {
    score: f64,
    trains: usize,
    lag: f64,
}

/// The times each signal dropped as a train passed it from the front.
fn drops(sites: &[Site], class: &dyn Fn(u8) -> Class) -> BTreeMap<Node, Vec<i64>> {
    let mut out: BTreeMap<Node, Vec<i64>> = BTreeMap::new();
    let fell = |a: &[u8], b: &[u8], i: usize| {
        class(a[i]) == Class::Proceed && class(b[i]) == Class::Occupied
    };
    for (si, s) in sites.iter().enumerate() {
        let ch = &s.changes;
        for k in 1..ch.len() {
            let (a, (t, b)) = (&ch[k - 1].1, &ch[k]);
            if a.len() != b.len() {
                continue;
            }
            let mut d = (0..b.len()).filter(|&i| fell(a, b, i));
            // two at once: signals set to stop, not a train
            let (Some(i), None) = (d.next(), d.next()) else {
                continue;
            };
            let from_behind = (k + 1..ch.len())
                .take_while(|&m| {
                    ch[m].0 - t <= BEHIND_MS
                        && ch[m].1.len() == b.len()
                        && class(ch[m].1[i]) == Class::Occupied
                })
                .any(|m| (0..b.len()).any(|j| j != i && fell(&ch[m - 1].1, &ch[m].1, j)));
            if from_behind {
                continue;
            }
            let v = out.entry((si, i)).or_default();
            if v.last().map_or(true, |l| t - l > SAME_MS) {
                v.push(*t);
            }
        }
    }
    for v in out.values_mut() {
        v.drain(..v.len().saturating_sub(MAX_DROPS));
    }
    out
}

/// -log10 of the probability of `k` or more hits in `n` tries with probability `p`.
fn unlikely(n: usize, k: usize, p: f64) -> f64 {
    if p >= 1.0 || k as f64 <= n as f64 * p {
        return 0.0;
    }
    // the terms from k on, each from the one before; the first in logarithms
    let mut ln = k as f64 * p.ln() + (n - k) as f64 * (-p).ln_1p();
    for i in 0..k {
        ln += ((n - i) as f64 / (k - i) as f64).ln();
    }
    let (mut term, mut sum) = (1.0, 1.0);
    for j in k..n {
        term *= (n - j) as f64 / (j + 1) as f64 * p / (1.0 - p);
        sum += term;
        if term < 1e-9 * sum {
            break;
        }
    }
    -(ln + f64::ln(sum)) / std::f64::consts::LN_10
}

/// Whether `b` drops again and again about the same time after `a`.
fn link(a: &[i64], b: &[i64], span: f64) -> Option<Link> {
    let need = MIN_TRAINS.max((MIN_SHARE * a.len().min(b.len()) as f64).ceil() as usize);
    let mut lags: Vec<(i64, usize)> = Vec::new();
    for (i, t) in a.iter().enumerate() {
        let from = b.partition_point(|x| *x < t + LAG_MIN_MS);
        lags.extend(
            b[from..]
                .iter()
                .take_while(|x| *x - t <= LAG_MAX_MS)
                .map(|x| (x - t, i)),
        );
    }
    if lags.len() < need {
        return None;
    }
    lags.sort_unstable();
    let rate = b.len() as f64 / span;
    let mut best: Option<Link> = None;
    let (mut hi, mut seen, mut trains) = (0, vec![0u32; a.len()], 0);
    for lo in 0..lags.len() {
        let top = lags[lo].0 as f64 * SPREAD * SPREAD;
        while hi < lags.len() && lags[hi].0 as f64 <= top {
            trains += usize::from(seen[lags[hi].1] == 0);
            seen[lags[hi].1] += 1;
            hi += 1;
        }
        if trains >= need {
            let p = 1.0 - (-rate * (top - lags[lo].0 as f64)).exp();
            let score = unlikely(a.len(), trains, p);
            if best.map_or(true, |b| score > b.score) {
                let lag = lags[(lo + hi - 1) / 2].0 as f64;
                best = Some(Link { score, trains, lag });
            }
        }
        seen[lags[lo].1] -= 1;
        trains -= usize::from(seen[lags[lo].1] == 0);
    }
    best.filter(|b| b.score >= MIN_SCORE)
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// Signals with a place (ms of travel) and a side (1.0 or -1.0).
type Chain = BTreeMap<Node, (f64, f64)>;

/// The place of each wayside of a chain.
fn places(c: &Chain) -> BTreeMap<usize, f64> {
    let mut v: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for (n, (x, _)) in c {
        v.entry(n.0).or_default().push(*x);
    }
    v.into_iter()
        .map(|(w, mut x)| (w, median(&mut x)))
        .collect()
}

/// Chains of signals that face the same way, from the strongest link to the weakest.
fn chains(links: &[(Node, Node, Link)]) -> Vec<Chain> {
    let mut chains: Vec<Chain> = Vec::new();
    let mut of: HashMap<Node, usize> = HashMap::new();
    for (p, q, l) in links {
        for n in [p, q] {
            of.entry(*n).or_insert_with(|| {
                chains.push(Chain::from([(*n, (0.0, 1.0))]));
                chains.len() - 1
            });
        }
        let (a, b) = (of[p], of[q]);
        if a == b {
            continue;
        }
        let off = chains[a][p].0 + l.lag - chains[b][q].0;
        let (pa, pb) = (places(&chains[a]), places(&chains[b]));
        if pb
            .iter()
            .any(|(w, x)| pa.get(w).is_some_and(|y| (x + off - y).abs() > PLACE_MS))
        {
            continue;
        }
        for (n, (x, s)) in std::mem::take(&mut chains[b]) {
            chains[a].insert(n, (x + off, s));
            of.insert(n, a);
        }
    }
    chains.retain(|c| !c.is_empty());
    chains.sort_by_key(|c| std::cmp::Reverse(c.len()));
    chains
}

/// How chain `b` lies on chain `a` (side, offset), from the waysides that both have: in the same
/// order or mirrored, at the same places.
fn overlay(a: &Chain, b: &Chain) -> Option<(f64, f64)> {
    let (pa, pb) = (places(a), places(b));
    let both: Vec<(f64, f64)> = pa
        .iter()
        .filter_map(|(w, x)| Some((*x, *pb.get(w)?)))
        .collect();
    if both.len() < 2 {
        return None;
    }
    let range = |v: &BTreeMap<usize, f64>| {
        v.values().copied().fold(f64::MIN, f64::max) - v.values().copied().fold(f64::MAX, f64::min)
    };
    // travel times add up along a chain, and so do their errors
    let tol = PLACE_MS.max(0.15 * range(&pa));
    [-1.0, 1.0].into_iter().find_map(|s| {
        let off = median(&mut both.iter().map(|(x, y)| x - s * y).collect::<Vec<_>>());
        let near = both
            .iter()
            .filter(|(x, y)| (x - s * y - off).abs() <= tol)
            .count();
        let (mut same, mut other) = (0, 0);
        for (i, u) in both.iter().enumerate() {
            for v in &both[..i] {
                let z = (u.0 - v.0) * (u.1 - v.1) * s;
                same += usize::from(z > 0.0);
                other += usize::from(z < 0.0);
            }
        }
        (same > 0 && same >= 9 * other && near as f64 >= 0.7 * both.len() as f64)
            .then_some((s, off))
    })
}

/// Lay the chains over each other until none fits another.
fn merge(mut c: Vec<Chain>) -> Vec<Chain> {
    'again: loop {
        for i in 0..c.len() {
            for j in i + 1..c.len() {
                if let Some((s, off)) = overlay(&c[i], &c[j]) {
                    for (n, (x, f)) in c.remove(j) {
                        c[i].insert(n, (s * x + off, s * f));
                    }
                    continue 'again;
                }
            }
        }
        return c;
    }
}

/// Better places from all links between signals of one side (least squares, outliers count less).
fn settle(chain: &Chain, links: &[(Node, Node, Link)]) -> BTreeMap<usize, f64> {
    let mut x = places(chain);
    let steps: Vec<(usize, usize, f64, f64)> = links
        .iter()
        .filter_map(|(p, q, l)| {
            let (a, b) = (chain.get(p)?, chain.get(q)?);
            (a.1 == b.1).then_some((p.0, q.0, a.1 * l.lag, l.score / (l.lag * l.lag)))
        })
        .collect();
    for _ in 0..8 {
        let mut near: BTreeMap<usize, Vec<(usize, f64, f64)>> = BTreeMap::new();
        for &(a, b, d, w) in &steps {
            let e = (x[&b] - x[&a] - d) / (0.3 * d);
            let w = w / (1.0 + e * e);
            near.entry(b).or_default().push((a, d, w));
            near.entry(a).or_default().push((b, -d, w));
        }
        for _ in 0..60 {
            for (v, n) in &near {
                let sum: f64 = n.iter().map(|(_, _, w)| w).sum();
                x.insert(
                    *v,
                    n.iter().map(|(u, d, w)| w * (x[u] + d)).sum::<f64>() / sum,
                );
            }
        }
    }
    x
}

/// Learn from the waysides of one line. `class`: the railroad's code classes.
pub fn learn(sites: &[Site], class: &dyn Fn(u8) -> Class) -> Learned {
    let ev = drops(sites, class);
    let (first, last) = ev
        .values()
        .flatten()
        .fold((i64::MAX, i64::MIN), |(a, b), t| (a.min(*t), b.max(*t)));
    let span = (last.saturating_sub(first)).max(12 * 60 * MIN) as f64;
    let mut links: Vec<(Node, Node, Link)> = Vec::new();
    for (p, a) in &ev {
        for (q, b) in &ev {
            if p.0 != q.0 {
                links.extend(link(a, b, span).map(|l| (*p, *q, l)));
            }
        }
    }
    links.sort_by(|a, b| b.2.score.total_cmp(&a.2.score));
    let mut out = Learned::default();
    let mut placed = BTreeSet::new();
    for chain in merge(chains(&links)) {
        let mut x = settle(&chain, &links);
        // a signal's links must agree with the places: for it, against it, best trains
        let mut votes: BTreeMap<Node, (f64, f64, usize)> = BTreeMap::new();
        for (p, q, l) in &links {
            let (Some(a), Some(b)) = (x.get(&p.0), x.get(&q.0)) else {
                continue;
            };
            let r = l.lag / (b - a).abs();
            if (1.0 / SPREAD..=SPREAD).contains(&r) {
                for n in [p, q] {
                    let v = votes.entry(*n).or_default();
                    if b > a {
                        v.0 += l.score;
                    } else {
                        v.1 += l.score;
                    }
                    v.2 = v.2.max(l.trains);
                }
            }
        }
        let mut facing: BTreeMap<Node, (bool, usize)> = chain
            .iter()
            .filter_map(|(n, (_, s))| {
                let v = votes.get(n)?;
                let (up, w, l) = (*s > 0.0, v.0.max(v.1), v.0.min(v.1));
                (w >= 3.0 * l && (v.0 > v.1) == up).then_some((*n, (up, v.2)))
            })
            .collect();
        x.retain(|w, _| facing.keys().any(|n| n.0 == *w));
        while let Some(w) = apart(&x, &facing, &ev) {
            x.remove(&w);
            facing.retain(|n, _| n.0 != w);
            out.unplaced.push((w, "other_track"));
            placed.insert(w);
        }
        if x.len() < MIN_SITES {
            continue;
        }
        let mut order: Vec<(usize, f64)> = x.into_iter().collect();
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        // the end with the higher group numbers last, as in imported line data; only a choice of
        // the end to start with, the order itself does not use them
        let up: i64 = order
            .windows(2)
            .map(|w| (sites[w[1].0].group - sites[w[0].0].group).signum())
            .sum();
        let ends = (&sites[order[0].0].wiu, &sites[order[order.len() - 1].0].wiu);
        if up < 0 || (up == 0 && ends.0 > ends.1) {
            order.reverse();
            order.iter_mut().for_each(|o| o.1 = -o.1);
            facing.values_mut().for_each(|f| f.0 = !f.0);
        }
        let x0 = order[0].1;
        for o in &mut order {
            o.1 = (o.1 - x0) / MIN as f64;
            placed.insert(o.0);
        }
        out.parts.push(Part { order, facing });
    }
    out.parts.sort_by_key(|p| std::cmp::Reverse(p.order.len()));
    for i in (0..sites.len()).filter(|i| !placed.contains(i)) {
        let most = ev.range((i, 0)..(i + 1, 0)).map(|(_, v)| v.len()).max();
        let few = most.unwrap_or(0) < MIN_TRAINS;
        out.unplaced
            .push((i, if few { "few_trains" } else { "not_linked" }));
    }
    out.unplaced.sort_unstable();
    out
}

/// A wayside that shares almost no trains with another one close to it, although both have
/// trains: of the two, the one with fewer drops. The worst pair first.
fn apart(
    x: &BTreeMap<usize, f64>,
    facing: &BTreeMap<Node, (bool, usize)>,
    ev: &BTreeMap<Node, Vec<i64>>,
) -> Option<usize> {
    let mut at: BTreeMap<(usize, bool), Vec<i64>> = BTreeMap::new();
    for (n, (up, _)) in facing {
        at.entry((n.0, *up)).or_default().extend(&ev[n]);
    }
    at.values_mut().for_each(|v| v.sort_unstable());
    let none = Vec::new();
    let get = |w: usize, up: bool| at.get(&(w, up)).unwrap_or(&none);
    let total = |w: usize| get(w, true).len() + get(w, false).len();
    let mut worst: Option<(f64, usize)> = None;
    for (&u, xu) in x {
        for (&v, xv) in x {
            let d = xv - xu;
            if !(0.0..=LAG_MAX_MS as f64).contains(&d) || u == v {
                continue;
            }
            let (mut hit, mut of) = (0, 0);
            for up in [true, false] {
                let (a, b) = if up {
                    (get(u, up), get(v, up))
                } else {
                    (get(v, up), get(u, up))
                };
                // wide: a slow train, or one that waited, still counts
                hit += a
                    .iter()
                    .filter(|t| {
                        let k = b.partition_point(|y| y < t);
                        b.get(k)
                            .is_some_and(|y| ((y - **t) as f64) <= 2.5 * d + 5.0 * MIN as f64)
                    })
                    .count();
                of += a.len().min(b.len());
            }
            let share = hit as f64 / of.max(1) as f64;
            if of >= APART_DROPS && share < APART_SHARE && worst.map_or(true, |w| share < w.0) {
                worst = Some((share, if total(u) < total(v) { u } else { v }));
            }
        }
    }
    worst.map(|w| w.1)
}

/// The trains that ran along a part: the same chaining as the train model, with the learned order
/// for the group numbers and the learned facing for the line data. No milepost is used.
pub fn trains(sites: &[Site], part: &Part, railroad: i64, line: i64) -> Vec<train_model::Track> {
    let index: HashMap<&str, usize> = part
        .order
        .iter()
        .map(|(w, _)| (sites[*w].wiu.as_str(), *w))
        .collect();
    let inp = Inputs {
        lines: vec![Line {
            railroad,
            line,
            rising: String::new(),
            falling: String::new(),
            first_signal_rising: false,
            equations: Vec::new(),
            status: "inferred".into(),
        }],
        waysides: part
            .order
            .iter()
            .enumerate()
            .map(|(k, (w, _))| Wayside {
                wiu: sites[*w].wiu.clone(),
                railroad,
                line,
                group: k as i64,
                name: None,
                milepost: None,
                lat: None,
                lon: None,
                error_m: None,
                switches: None,
            })
            .collect(),
        changes: part
            .order
            .iter()
            .flat_map(|(w, _)| {
                sites[*w].changes.iter().map(|(t, s)| Change {
                    wiu: sites[*w].wiu.clone(),
                    ts_ms: *t,
                    signals: s.clone(),
                    ..Default::default()
                })
            })
            .collect(),
        ..Default::default()
    };
    let mut trk = train_model::tracks_by(&inp, &|_, w, i| {
        let w = index.get(w.wiu.as_str())?;
        part.facing.get(&(*w, i)).map(|f| f.0)
    });
    // a train drops the signals of most waysides on its way and needs time for it; a few drops
    // that are too close or too far apart are chance
    trk.retain(|t| {
        let (a, b) = (&t.passages[0], &t.passages[t.passages.len() - 1]);
        let way = (a.group - b.group).abs() + 1;
        let usual = (part.order[a.group as usize].1 - part.order[b.group as usize].1).abs();
        let took = (b.drop_ms - a.drop_ms) as f64 / MIN as f64;
        t.passages.len() as f64 >= TRAIN_SHARE * way as f64 && took >= FASTEST * usual
    });
    trk
}

/// Where the learned facing is not what the imported line data says: (wayside index, signal,
/// learned rising). Only when the learned order runs clearly along the group numbers.
pub fn against(sites: &[Site], part: &Part, line: &Line) -> Vec<(usize, usize, bool)> {
    if !in_group_order(sites, part) {
        return Vec::new();
    }
    part.facing
        .iter()
        .filter(|(n, (up, _))| (n.1 == 0) != (*up == line.first_signal_rising))
        .map(|(n, (up, _))| (n.0, n.1, *up))
        .collect()
}

/// The group numbers of the part rise along the learned order, without an exception.
pub fn in_group_order(sites: &[Site], part: &Part) -> bool {
    part.order
        .windows(2)
        .all(|w| sites[w[0].0].group <= sites[w[1].0].group)
}

/// The import's `first_signal` that fits the learned facing, and the signals it does not fit.
pub fn first_signal(sites: &[Site], part: &Part) -> Option<(&'static str, usize)> {
    if !in_group_order(sites, part) {
        return None;
    }
    let up = part
        .facing
        .iter()
        .filter(|(n, f)| (n.1 == 0) == f.0)
        .count();
    let down = part.facing.len() - up;
    let (name, wrong) = if up > down {
        ("rising", down)
    } else {
        ("falling", up)
    };
    (10 * wrong <= part.facing.len()).then_some((name, wrong))
}

impl Db {
    /// `GET /api/itc/lines/learned`: per line heard, what its trains show. Computed from the
    /// stored changes of the last [`DAYS`]; nothing is stored.
    pub fn learned_lines(&self, now: i64) -> Result<Value> {
        let mut by: BTreeMap<(i64, i64), Vec<Site>> = BTreeMap::new();
        let mut names: HashMap<String, Option<String>> = HashMap::new();
        for w in self.model_waysides()? {
            if w.railroad == 0 {
                continue;
            }
            by.entry((w.railroad, w.line)).or_default().push(Site {
                wiu: w.wiu.clone(),
                group: w.group,
                changes: Vec::new(),
            });
            names.insert(w.wiu, w.name);
        }
        let lines = self.itc_lines()?;
        let mut q = self.conn.prepare_cached(
            "SELECT ts_ms, devices FROM itc_wayside_changes WHERE wiu = ?1 AND ts_ms >= ?2 ORDER BY ts_ms, id",
        )?;
        #[derive(serde::Deserialize)]
        struct Dev<'a> {
            #[serde(borrow)]
            device: std::borrow::Cow<'a, str>,
            code: Option<u8>,
        }
        let mut out = Vec::new();
        for ((railroad, line), mut sites) in by {
            for s in &mut sites {
                let rows = q.query_map(params![s.wiu, now - DAYS * 1440 * MIN], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?;
                for r in rows {
                    let (t, d) = r?;
                    let d: Vec<Dev> = serde_json::from_str(&d).unwrap_or_default();
                    let codes = d
                        .iter()
                        .filter(|d| d.device == "signal")
                        .map(|d| d.code.unwrap_or(0))
                        .collect();
                    s.changes.push((t, codes));
                }
            }
            sites.retain(|s| !s.changes.is_empty());
            if sites.is_empty() {
                continue;
            }
            let data = lines
                .iter()
                .find(|l| l.railroad == railroad && l.line == line);
            out.push(line_json(railroad, line, &sites, data, &names));
        }
        // most waysides first
        out.sort_by_key(|l| std::cmp::Reverse(l["heard"].as_u64()));
        Ok(json!({"now_ms": now, "days": DAYS, "status": "inferred", "lines": out}))
    }
}

fn line_json(
    railroad: i64,
    line: i64,
    sites: &[Site],
    data: Option<&Line>,
    names: &HashMap<String, Option<String>>,
) -> Value {
    let table = u16::try_from(railroad).ok().and_then(codes::table);
    let learned = table.map(|t| learn(sites, &|c| t.class(c).0));
    let state = match &learned {
        None => "no_codes",
        Some(l) if l.parts.is_empty() => "too_few_trains",
        Some(_) => "learned",
    };
    let learned = learned.unwrap_or_default();
    let name = |w: usize| names.get(&sites[w].wiu).cloned().flatten();
    let way = |up: bool| if up { "rising" } else { "falling" };
    let parts: Vec<Value> = learned
        .parts
        .iter()
        .map(|p| {
            let trk = trains(sites, p, railroad, line);
            let up = trk.iter().filter(|t| t.rising).count();
            let ws: Vec<Value> = p
                .order
                .iter()
                .map(|&(w, x)| {
                    let n = sites[w].changes.last().map_or(0, |c| c.1.len());
                    let signals: Vec<Value> = (0..n)
                        .map(|i| {
                            let f = p.facing.get(&(w, i));
                            json!({"n": i + 1, "facing": f.map(|f| way(f.0)), "trains": f.map_or(0, |f| f.1)})
                        })
                        .collect();
                    json!({"wiu": sites[w].wiu, "name": name(w), "group": sites[w].group,
                        "minutes": (x * 10.0).round() / 10.0, "signals": signals})
                })
                .collect();
            let newest: Vec<Value> = trk
                .iter()
                .rev()
                .take(MAX_TRAINS)
                .map(|t| {
                    let (a, b) = (&t.passages[0], &t.passages[t.passages.len() - 1]);
                    json!({"direction": way(t.rising), "start_ms": a.drop_ms, "end_ms": b.drop_ms,
                        "from_wiu": a.wiu, "to_wiu": b.wiu, "waysides": t.passages.len()})
                })
                .collect();
            let differs: Vec<Value> = data
                .map(|l| against(sites, p, l))
                .unwrap_or_default()
                .into_iter()
                .map(|(w, i, up)| {
                    json!({"wiu": sites[w].wiu, "name": name(w), "n": i + 1, "learned": way(up),
                        "imported": way(!up), "trains": p.facing[&(w, i)].1})
                })
                .collect();
            let first = first_signal(sites, p);
            json!({"waysides": ws, "group_order": in_group_order(sites, p),
                "first_signal": first.map(|f| f.0), "first_signal_exceptions": first.map(|f| f.1),
                "trains_rising": up, "trains_falling": trk.len() - up, "trains": newest,
                "differs": differs})
        })
        .collect();
    let unplaced: Vec<Value> = learned
        .unplaced
        .iter()
        .map(|&(w, why)| {
            json!({"wiu": sites[w].wiu, "name": name(w), "group": sites[w].group, "reason": why})
        })
        .collect();
    json!({"railroad": railroad, "line": line, "state": state, "line_data": data.is_some(),
        "heard": sites.len(), "parts": parts, "unplaced": unplaced})
}

#[cfg(test)]
mod tests;
