//! Active trains for the Live page (`GET /api/trains/active`, `train` live messages).
//!
//! A train is active from its first evidence (a wayside drop, an EOT frame, a DPU message, a
//! locomotive handover joined to it) until a few minutes after its rear has cleared the
//! station, or until nothing new has been heard of it for [`ACTIVE_MS`]. HOT commands to its rear
//! device are no evidence: they go on when the device is silent. Its state:
//!
//! - `approaching`: a wayside track moving toward the station, head not past it yet; with the
//!   distance and the ETA (from the wayside speed) and their errors.
//! - `passing`: the head has passed the station, the rear has not.
//! - `leaving`: the rear has passed (EOT closest approach, else head time + length / speed,
//!   else [`CLEAR_DEFAULT_MS`] after the head).
//! - `heard`: no position (EOT or DPU alone, before a closest approach is known).
//!
//! A train that stopped near the receiver after it passed (`trains::nearby`) stays, as `heard`
//! with `nearby`, until its rear device is not heard that near for [`ACTIVE_MS`]. A train with a
//! wayside track leaves before that when it moves again and passes a signal.
//!
//! A train whose rear device reported no motion for [`STILL_MS`] is `heard` with `parked`: it stays,
//! where it stopped, while the device is heard, also when the device never moved. Any frame with
//! motion ends that. A train without a rear device is never parked: silence proves nothing.
//! After such a stop (`was_parked`) the train stays too while the device is heard, also when its
//! front passed the station before the stop. The time that it stood does not move it on.
//!
//! The head position is the last wayside the head passed, moved on at the speed of the last
//! [`FIT_WAYSIDES`] waysides for at most [`EXTRAPOLATE_MI`] and never past the next wayside of
//! the line (whose drop would have been heard). The state and the line diagram use the same
//! position: a train is `passing` as soon as its extrapolated head reaches the station.
//!
//! An approaching train further out than [`Geo::max_mi`], or one that has come less than
//! [`HOLD_MIN_MI`] closer in [`HOLD_MS`] while more than [`HOLD_NEAR_MI`] out, is kept in the
//! list with `hidden` and `none.position` set (`too_far`, `not_closing`): the Live page leaves
//! it off the map, the line diagram and "Passing now", and says why. Pure functions: the hub
//! passes the stored records, the line data and the time.

use crate::crossings::Crossings;
use crate::itc::inferred;
use crate::train_model::{station_on_lines, Inputs, Line, StationOnLine, Wayside};
use crate::trains;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

const MIN: i64 = 60_000;
/// Nothing new heard of a train for this long: it has gone.
pub const ACTIVE_MS: i64 = 10 * MIN;
/// A train stays on the Live page this long after its rear cleared the station.
pub const LEAVE_MS: i64 = 5 * MIN;
/// Rear at the station after the head when neither the EOT nor the length says.
pub const CLEAR_DEFAULT_MS: i64 = 3 * MIN;
/// The head is moved on from the last wayside at most this far.
pub const EXTRAPOLATE_MI: f64 = 3.0;
/// Milepost error of one wayside (intermediate signals are rough).
const MP_ERR_MI: f64 = 0.2;
/// Waysides (with a milepost) the position and ETA speed is fitted over: the last few only, so
/// a train that slows down near the station gets a later ETA (the 12-10 train ran 55-60 mph
/// 30 min out and 23-30 mph at the station).
pub const FIT_WAYSIDES: usize = 3;
/// The front is "near" a street only when its position is known this well ...
const NAME_ERR_MI: f64 = 0.3;
/// ... and when the crossing is at most this far from that position.
const NAME_NEAR_MI: f64 = 0.3;
/// The least error of an extrapolated position: this share of the distance moved on.
pub const POS_ERR_FRAC: f64 = 0.5;
/// Approaching trains further out than this are not shown (`too_far`), without FREDHUB_LIVE_DISTANCE_MI.
pub const APPROACH_MAX_MI: f64 = 15.0;
/// ... and on a learned route, which has no miles: more usual minutes of travel from the last
/// signal site than this (`too_far_time`).
pub const APPROACH_MAX_MIN: f64 = 20.0;
/// An approaching train more than [`HOLD_NEAR_MI`] out that came less than [`HOLD_MIN_MI`]
/// closer over the last [`HOLD_MS`] is not shown (`not_closing`): parked, working a yard, or
/// signal drops that only look like a train.
pub const HOLD_MS: i64 = 20 * MIN;
pub const HOLD_MIN_MI: f64 = 1.0;
pub const HOLD_NEAR_MI: f64 = 3.0;
/// The least error of an ETA: this share of the time left plus a constant (seconds).
pub const ETA_MIN_ERROR_FRAC: f64 = 0.5;
pub const ETA_MIN_ERROR_S: f64 = 30.0;
/// On a learned route, a train that needs more than this share of the time to the next site, plus
/// one minute, is late: no ETA.
const LATE_FRAC: f64 = 1.5;
/// A locomotive heard this recently, on no train, is listed.
pub const LOCO_RECENT_MS: i64 = 15 * MIN;
/// A train is parked when its rear device reported no motion for this long. (In 9 days of one
/// receiver, 34 stops of 18 devices were that long; half of them ended within 42 minutes.)
pub const STILL_MS: i64 = 30 * MIN;
/// A signal change of the head this long after the rear stopped: the two do not fit one parked train.
const STILL_HEAD_MS: i64 = 5 * MIN;
/// A train that moves again must reach the next wayside within this time more than its old speed
/// needs. After that its place is not known.
const RESUME_SLACK_MS: i64 = 10 * MIN;
/// A visit longer than this without a handover looks parked.
const PARKED_MS: i64 = 60 * MIN;

/// The line data the positions need: lines, waysides with mileposts, the station.
pub struct Geo {
    pub lines: Vec<Line>,
    pub waysides: Vec<Wayside>,
    /// The lines that the station is on, the nearest first.
    pub stations: Vec<StationOnLine>,
    /// The rail crossings with their street names, when the hub has them.
    pub crossings: Option<Arc<Crossings>>,
    /// Approaching trains further out than this are not shown.
    pub max_mi: f64,
}

impl Geo {
    pub fn new(lines: Vec<Line>, waysides: Vec<Wayside>, station: Option<(f64, f64)>) -> Geo {
        let inp = Inputs {
            lines,
            waysides,
            station,
            ..Default::default()
        };
        let st = station_on_lines(&inp);
        Geo {
            lines: inp.lines,
            waysides: inp.waysides,
            stations: st,
            crossings: None,
            max_mi: APPROACH_MAX_MI,
        }
    }

    /// The street where the front of a train is (`ms` null) or was at the last signal (`ms`).
    /// Later than that, the position is not good enough to name a street.
    fn near(&self, now: (Option<(f64, f64)>, f64), last: (Option<(f64, f64)>, i64)) -> Value {
        let name = |ll: Option<(f64, f64)>, ms: Option<i64>| {
            let (lat, lon) = ll?;
            let max_m = NAME_NEAR_MI * 1609.344;
            let (c, street) = self.crossings.as_ref()?.near(lat, lon, max_m)?;
            Some(json!({"street": street, "city": c.city, "crossing": c.id, "ms": ms}))
        };
        if now.1 <= NAME_ERR_MI {
            name(now.0, None)
        } else {
            name(last.0, Some(last.1))
        }
        .unwrap_or_default()
    }

    fn line_of(&self, r: &Value) -> Option<usize> {
        let (rr, ln) = (r["line"]["railroad"].as_i64()?, r["line"]["line"].as_i64()?);
        self.lines
            .iter()
            .position(|l| l.railroad == rr && l.line == ln)
    }

    /// (continuous milepost, lat, lon) of the line's waysides with a milepost, in order.
    fn points(&self, li: usize) -> Vec<(f64, Option<(f64, f64)>)> {
        let l = &self.lines[li];
        let mut v: Vec<(f64, Option<(f64, f64)>)> = self
            .waysides
            .iter()
            .filter(|w| w.railroad == l.railroad && w.line == l.line)
            .filter_map(|w| Some((l.cont(w.milepost?), w.lat.zip(w.lon))))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    }
}

/// Linear position between the waysides with a position on either side (clamped at the ends).
fn lat_lon(pts: &[(f64, Option<(f64, f64)>)], c: f64) -> Option<(f64, f64)> {
    let p: Vec<(f64, (f64, f64))> = pts
        .iter()
        .filter_map(|(m, ll)| Some((*m, (*ll)?)))
        .collect();
    let first = p.first()?;
    if c <= first.0 {
        return Some(first.1);
    }
    for w in p.windows(2) {
        let ((m1, (a1, o1)), (m2, (a2, o2))) = (w[0], w[1]);
        if c <= m2 {
            let f = if m2 > m1 { (c - m1) / (m2 - m1) } else { 0.0 };
            return Some((a1 + f * (a2 - a1), o1 + f * (o2 - o1)));
        }
    }
    Some(p.last()?.1)
}

/// Newest evidence of a train: wayside drops and clears, EOT messages, DPU, handovers.
/// (A locomotive's visit as a whole is not: radios are heard long after the train.)
/// `eot.end_ms` also counts HOT commands to the device, so `eot.heard_ms` (`add_heard`) goes first.
pub fn last_ms(r: &Value) -> i64 {
    let mut t: Vec<i64> = Vec::new();
    for w in r["waysides"].as_array().into_iter().flatten() {
        t.extend(w["head_ms"].as_i64());
        // a clear that is not the rear (late, or a control point's next route) is not news of it
        if w["clear_rear"] != false {
            t.extend(w["clear_ms"].as_i64());
        }
    }
    let eot = &r["eot"];
    t.extend(eot["heard_ms"].as_i64().or(eot["end_ms"].as_i64()));
    t.extend(r["dpu"]["end_ms"].as_i64());
    for l in r["locos"].as_array().into_iter().flatten() {
        t.extend(l["handover"]["ms"].as_i64());
    }
    t.into_iter()
        .max()
        .or(r["span"]["end_ms"].as_i64())
        .unwrap_or(0)
}

/// A record made only of locomotive visits (no waysides, EOT or DPU): not a train.
pub fn locos_only(r: &Value) -> bool {
    r["parts"].as_array().is_some_and(|p| {
        !p.is_empty()
            && p.iter()
                .all(|k| k.as_str().is_some_and(|k| k.starts_with("visit:")))
    })
}

/// Whether a record is a train for the Live page (HOT polling and idle EOTs are not).
fn is_train(r: &Value) -> bool {
    if locos_only(r) {
        return false;
    }
    let has_track = r["waysides"].as_array().is_some_and(|w| !w.is_empty());
    has_track || r["dpu"].is_object() || r["eot"]["kind"] == "train"
}

/// Wayside speed (mph, error): at the station, else the last legs of the track.
fn speed(r: &Value) -> Option<(f64, f64)> {
    let w = &r["speeds"]["wayside"];
    if let (Some(v), Some(e)) = (w["mph"].as_f64(), w["error_mph"].as_f64()) {
        return Some((v, e));
    }
    let legs = r["legs"].as_array()?;
    let last: Vec<&Value> = legs.iter().rev().take(3).collect();
    let (mut mi, mut s, mut e) = (0.0, 0.0, 0.0);
    for l in &last {
        let (m, sec) = (l["miles"].as_f64()?, l["seconds"].as_f64()?);
        mi += m;
        s += sec;
        e += l["error_mph"].as_f64().unwrap_or(0.0) * m;
    }
    (mi > 0.0 && s > 0.0).then(|| (mi / s * 3600.0, e / mi))
}

/// Speed (mph, 1-sigma error) from the last [`FIT_WAYSIDES`] waysides of the track: `mps` is
/// (continuous milepost, wayside) in head-time order.
fn recent_speed(mps: &[(f64, &Value)]) -> Option<(f64, f64)> {
    let k = mps.len().min(FIT_WAYSIDES);
    if k < 2 {
        return None;
    }
    let pts = &mps[mps.len() - k..];
    let (a, b) = (&pts[0], &pts[k - 1]);
    let miles = (b.0 - a.0).abs();
    let s = (b.1["head_ms"].as_i64()? - a.1["head_ms"].as_i64()?) as f64 / 1000.0;
    if miles < 0.1 || s <= 0.0 {
        return None;
    }
    let v = miles / s * 3600.0;
    // the same error model as the train model's legs: rough mileposts, 4 s per passage
    let rel = (2.0 * MP_ERR_MI.powi(2) / (miles * miles) + 2.0 * 16.0 / (s * s)).sqrt();
    Some((v, v * rel))
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The reasons of `hidden`.
const HELD: [&str; 3] = ["too_far", "too_far_time", "not_closing"];

/// Why an approaching train is not shown, if it is not: too far out, or not getting closer.
/// `mps`: the track's (continuous milepost, wayside) in head-time order; `d`: +1 rising.
fn held(
    mps: &[(f64, &Value)],
    d: f64,
    station: f64,
    dist: f64,
    max_mi: f64,
    now: i64,
) -> Option<&'static str> {
    if dist > max_mi {
        return Some("too_far");
    }
    if dist <= HOLD_NEAR_MI {
        return None;
    }
    // where the head was HOLD_MS ago: the last wayside passed by then
    let then = mps
        .iter()
        .rev()
        .find(|(_, w)| w["head_ms"].as_i64().is_some_and(|t| t <= now - HOLD_MS))?;
    let was = (station - then.0) * d;
    (was - dist < HOLD_MIN_MI).then_some("not_closing")
}

/// Since when the train is parked, from `still` (the frames without motion, see
/// [`crate::db::Db::still`]): long enough, heard now, and no signal change of the head since.
fn parked_since(r: &Value, now: i64) -> Option<i64> {
    let (since, last) = (
        r["parked"]["since_ms"].as_i64()?,
        r["parked"]["last_ms"].as_i64()?,
    );
    (last - since >= STILL_MS
        && now - last < ACTIVE_MS
        && !heads(r).any(|h| h <= now && h > since + STILL_HEAD_MS))
    .then_some(since)
}

fn heads(r: &Value) -> impl Iterator<Item = i64> + '_ {
    let ws = r["waysides"].as_array().into_iter().flatten();
    ws.filter_map(|w| w["head_ms"].as_i64())
}

/// The last stop (first, last message without motion) of a train that is not parked now, and whose
/// rear device is heard now. Also when a signal of its track changed during the stop: in 7 days of
/// one receiver, 4 of 27 stops had that, and the front and the rear went on together after it.
fn parked_before(r: &Value, now: i64) -> Option<(i64, i64)> {
    let ms = |k: &str| r["was_parked"][k].as_i64();
    let stop = (ms("since_ms")?, ms("last_ms")?);
    (now - ms("heard_ms")? < ACTIVE_MS).then_some(stop)
}

/// The front passed a signal at `t0` while the rear device stood still: the two are not together
/// (cars left behind, or the signals of a different train), so that signal does not place the train.
fn went_without_rear(r: &Value, t0: i64) -> bool {
    ["parked", "was_parked"].iter().any(|k| {
        let ms = |f: &str| r[*k][f].as_i64();
        matches!((ms("since_ms"), ms("last_ms")),
            (Some(since), Some(last)) if t0 > since + STILL_HEAD_MS && t0 <= last)
    })
}

/// The active form of one record at `now`, or None when it is not (or no longer) active.
pub fn activate(r: &Value, geo: &Geo, now: i64) -> Option<Value> {
    let parked = parked_since(r, now);
    let resumed = match parked {
        None => parked_before(r, now),
        Some(_) => None,
    };
    if !is_train(r) && parked.is_none() && resumed.is_none() {
        return None;
    }
    let heard = parked.and(r["parked"]["last_ms"].as_i64());
    let heard = heard.or(resumed.and(r["was_parked"]["heard_ms"].as_i64()));
    let last = last_ms(r).max(heard.unwrap_or(0));
    if now - last >= ACTIVE_MS {
        return None;
    }
    let mut out = r.clone();
    let mut ws: Vec<&Value> = r["waysides"].as_array().into_iter().flatten().collect();
    ws.sort_by_key(|w| w["head_ms"].as_i64().unwrap_or(0));
    let li = geo.line_of(r);
    let head_at = r["at_station"]["head_ms"].as_i64();
    // a head time interpolated between two waysides is measured; an extrapolated one is not
    // (the position below extrapolates with the newer speed)
    let head_measured = head_at.filter(|_| r["at_station"]["method"] == "interpolated");
    let closest = r["eot"]["closest"]["ms"].as_i64();
    // it stopped near the receiver, and its own rear device is heard there: when it first stopped
    let near_stop = r["nearby"]["stopped_ms"].as_i64().filter(|_| {
        let heard = r["nearby"]["last_ms"].as_i64();
        heard.is_some_and(|t| now - t < ACTIVE_MS)
    });
    // since when its rear device reports no motion, if it does not now (see `add_parked`)
    let still = r["parked"]["since_ms"].as_i64();
    let mut state = "heard";
    // why the place of a train that moves again is not known
    let mut lost: Option<&str> = None;
    let mut head_ms: Option<i64> = None;
    let mut clear_ms: Option<i64> = None;

    // position along the line from the wayside track
    let line = li.map(|i| &geo.lines[i]);
    let pts = li.map(|i| geo.points(i)).unwrap_or_default();
    let mps: Vec<(f64, &Value)> = match line {
        Some(l) => ws
            .iter()
            .filter_map(|w| Some((l.cont(w["milepost"].as_f64()?), *w)))
            .collect(),
        None => Vec::new(),
    };
    let dir = match (mps.first(), mps.last()) {
        (Some(a), Some(b)) if (b.0 - a.0).abs() > 1e-6 => Some((b.0 - a.0).signum()),
        _ => None,
    };
    let spd = recent_speed(&mps).or_else(|| speed(r));
    if let (Some(l), Some(d), Some(&(c0, lw))) = (line, dir, mps.last()) {
        let t0 = lw["head_ms"].as_i64().unwrap_or(now);
        // a parked train did not go on after it stopped, nor one that stands near the receiver
        let moved_to = parked.or(near_stop.and(still)).map_or(now, |s| s.min(now));
        // nor while it stood, when it moves again
        let stood = resumed.map_or(0, |(since, last)| (last - since.max(t0)).max(0));
        let dt_h = ((moved_to - t0 - stood).max(0) as f64) / 3_600_000.0;
        // the next wayside of the line ahead of the head
        let next = pts
            .iter()
            .map(|p| p.0)
            .filter(|m| (m - c0) * d > 0.05)
            .map(|m| (m - c0).abs())
            .fold(f64::INFINITY, f64::min);
        let cap = EXTRAPOLATE_MI.min(next);
        let (adv, err) = match spd {
            Some((v, e)) => {
                let adv = (v * dt_h).min(cap);
                // trains change speed between waysides: the fit's error alone was 2-3 times
                // too small in the 12-10 replay, so at least half the distance moved on
                (adv, MP_ERR_MI + (e * dt_h).max(POS_ERR_FRAC * adv).min(adv))
            }
            None => (0.0, MP_ERR_MI),
        };
        // it moves again, but no signal change came where it should have been long ago
        let late = spd.map_or(true, |(v, _)| {
            dt_h > next / v.max(1.0) + RESUME_SLACK_MS as f64 / 3_600_000.0
        });
        if resumed.is_some() {
            lost = if went_without_rear(r, t0) {
                Some("front_without_rear")
            } else {
                late.then_some("moved_after_stop")
            };
        }
        let pos = c0 + d * adv;
        let ll = lat_lon(&pts, pos);
        out["position"] = json!({
            "milepost": r2(l.uncont(pos)), "mp_cont": r2(pos), "error_mi": r2(err),
            "lat": ll.map(|x| x.0), "lon": ll.map(|x| x.1), "ms": now,
            "method": if adv > 0.05 { "extrapolated" } else { "last_wayside" },
            "wiu": lw["wiu"], "wayside_name": lw["name"], "wayside_milepost": lw["milepost"],
            "wayside_ms": t0, "rising_mileposts": d > 0.0,
            "source": "itc", "confidence": "estimated",
        });
        // The street, only beside a wayside with a position of its own: between two of them the
        // place is a guess. (Without a speed, the head is only known to have been at the last one.)
        if let Some(at) = pts
            .iter()
            .find(|p| (p.0 - c0).abs() < 0.01)
            .and_then(|p| p.1)
        {
            let near = geo.near((ll, spd.map_or(f64::INFINITY, |_| err)), (Some(at), t0));
            if !near.is_null() {
                out["near"] = near;
            }
        }
        if let Some(len) = r["length"]["block"]["miles"].as_f64() {
            let rear = pos - d * len;
            let e = r["length"]["block"]["error_miles"].as_f64().unwrap_or(0.0);
            out["rear_position"] = json!({"milepost": r2(l.uncont(rear)), "mp_cont": r2(rear),
                "error_mi": r2(err + e), "source": "itc", "confidence": "estimated"});
        }
        if let Some(s) = geo.stations.iter().find(|s| Some(s.line) == li) {
            let dist = (s.mp - pos) * d;
            let passed = head_measured.is_some_and(|h| h <= now) || dist <= 0.0;
            if !passed {
                state = "approaching";
                out["distance_mi"] = json!(r1(dist.max(0.0)));
                if let Some(why) = held(&mps, d, s.mp, dist, geo.max_mi, now) {
                    out["hidden"] = json!(why);
                    out["none"]["position"] = json!(why);
                }
                let eta = match (head_measured, spd) {
                    (Some(h), _) => Some((
                        (h - now) as f64 / 1000.0,
                        r["at_station"]["error_s"].as_f64().unwrap_or(0.0),
                    )),
                    (None, Some((v, e))) if v > 1.0 => {
                        let t = dist.max(0.0) / v * 3600.0;
                        let et = ((t * e / v).powi(2) + (err / v * 3600.0).powi(2)).sqrt();
                        Some((t, et))
                    }
                    _ => None,
                };
                if let Some((t, e)) = eta {
                    // trains change speed near a station: the fit's error alone was 2-3 times
                    // too small in the 12-10 replay (a train slowing from 45 to 34 mph)
                    let e = e.max(ETA_MIN_ERROR_FRAC * t.max(0.0) + ETA_MIN_ERROR_S);
                    out["eta_s"] = json!(t.max(0.0).round());
                    out["eta_error_s"] = json!(e.round());
                    out["eta_ms"] = json!(now + (t.max(0.0) * 1000.0) as i64);
                }
            } else {
                // measured between two waysides, else when the extrapolated head reached it
                let crossed = spd
                    .filter(|v| v.0 > 1.0)
                    .map(|(v, _)| t0 + (((s.mp - c0) * d).max(0.0) / v * 3_600_000.0) as i64)
                    // the stop was before the station
                    .map(|h| match resumed {
                        Some((since, _)) if h > since => h + stood,
                        _ => h,
                    });
                head_ms = head_measured.or(crossed).or(head_at).or(Some(t0));
                if head_measured.is_none() {
                    out["head_method"] = json!("extrapolated");
                }
            }
        } else {
            // no station on this line: it is passing somewhere in range
            state = "passing";
            head_ms = head_at;
        }
    } else if let Some(h) = head_at {
        if h <= now {
            head_ms = Some(h);
        } else {
            state = "approaching";
        }
    } else if let Some(left) = r["line"]["minutes_left"].as_f64().filter(|m| *m > 0.0) {
        // a learned route: no miles, but the last site is before the receiver on the way
        state = "approaching";
        if left > APPROACH_MAX_MIN {
            out["hidden"] = json!("too_far_time");
            out["none"]["position"] = json!("too_far_time");
        } else if resumed.is_none() {
            if let Some((t, e)) = learned_eta(r, now) {
                out["eta_s"] = json!(t.round());
                out["eta_error_s"] = json!(e.round());
                out["eta_ms"] = json!(now + (t * 1000.0) as i64);
            }
        }
    }

    if let Some(h) = head_ms {
        let rear = closest.filter(|c| *c >= h - MIN).or_else(|| {
            let len = r["length"]["block"]["miles"].as_f64()?;
            let (v, _) = spd.filter(|s| s.0 > 1.0)?;
            Some(h + (len / v * 3_600_000.0) as i64)
        });
        let c = rear.unwrap_or(h + CLEAR_DEFAULT_MS);
        clear_ms = Some(c);
        state = if now < c { "passing" } else { "leaving" };
    } else if state == "heard" {
        // EOT alone: its closest approach is the rear at the station
        if let Some(c) = closest.filter(|c| *c <= now) {
            clear_ms = Some(c);
            state = "leaving";
        }
    }
    // it passed, but stopped here: not gone while its own rear device is heard as near
    let last_head = heads(r).filter(|h| *h <= now).max();
    let stays = clear_ms.is_some_and(|c| c <= now)
        && near_stop.is_some_and(|s| {
            // with a track: until it moves again and passes a signal, or after a long stop
            last_head.map_or(true, |h| {
                parked.is_none() && resumed.is_none() && (still.is_some() || h <= s)
            })
        });
    if stays {
        lost = match (last_head, still) {
            (None, _) => None,
            (Some(_), None) => Some("moved_after_stop"),
            (Some(h), Some(s)) => (h > s + STILL_HEAD_MS).then_some("front_without_rear"),
        };
    }
    let gone = clear_ms.is_some_and(|c| now >= c + LEAVE_MS);
    if stays || parked.is_some() || (resumed.is_some() && (gone || lost.is_some())) {
        state = "heard";
    } else if gone {
        return None;
    }
    if let Value::Object(m) = &mut out {
        if !stays {
            m.remove("nearby");
        }
        if parked.is_none() {
            m.remove("parked");
        }
        if resumed.is_none() {
            m.remove("was_parked");
        }
        if lost.is_some() {
            for k in ["position", "rear_position", "distance_mi", "near"] {
                m.remove(k);
            }
        }
        if parked.is_some() || lost.is_some() {
            // it does not come nearer, or nobody knows: no arrival
            for k in ["eta_s", "eta_error_s", "eta_ms"] {
                m.remove(k);
            }
        }
        if parked.is_some() || resumed.is_some() {
            // near enough to hear its rear device: no reason to leave it out
            m.remove("hidden");
            if let Some(n) = m.get_mut("none").and_then(Value::as_object_mut) {
                if n.get("position")
                    .is_some_and(|w| HELD.iter().any(|h| w == h))
                {
                    n.remove("position");
                }
            }
        }
    }
    if let Some(why) = lost {
        out["none"]["position"] = json!(why);
    }
    // what is not measured yet, while the train is still on its way
    if state == "approaching" || state == "passing" {
        if r["length"]["block"].is_null() && !ws.is_empty() && r["line"]["learned"] != true {
            out["none"]["length"] = json!("measured_at_station");
        }
        if r["eot"].is_null() {
            out["none"]["eot"] = json!("not_heard_yet");
        }
    }
    out["state"] = json!(state);
    out["head_ms"] = json!(head_ms);
    out["clear_ms"] = json!(clear_ms);
    out["leave_ms"] = json!(clear_ms
        .filter(|_| !stays && parked.is_none() && resumed.is_none())
        .map(|c| c + LEAVE_MS));
    out["last_ms"] = json!(last);
    Some(out)
}

/// Seconds until the front of a train on a learned route is at the receiver, and the error. From
/// the usual minutes and the pace of this train between its last sites. None when the train is
/// late at the next site: then it is slow or stands, and nobody knows for how long.
fn learned_eta(r: &Value, now: i64) -> Option<(f64, f64)> {
    let l = |k: &str| r["line"][k].as_f64();
    let pace = l("pace")?;
    let gone = (now - heads(r).filter(|h| *h <= now).max()?) as f64 / MIN as f64;
    if l("minutes_to_next").is_some_and(|n| gone > LATE_FRAC * n * pace.max(1.0) + 1.0) {
        return None;
    }
    let t = (l("minutes_left")? * pace - gone) * 60.0;
    (t > 0.0).then_some((t, ETA_MIN_ERROR_FRAC * t + ETA_MIN_ERROR_S))
}

/// Every active train at `now`, the newest evidence first.
pub fn active(recs: &[Value], geo: &Geo, now: i64) -> Vec<Value> {
    let mut v: Vec<Value> = recs.iter().filter_map(|r| activate(r, geo, now)).collect();
    v.sort_by_key(|r| std::cmp::Reverse(r["last_ms"].as_i64().unwrap_or(0)));
    v
}

/// An open locomotive visit (from `itc_visits`).
#[derive(Debug, Clone)]
pub struct OpenVisit {
    pub id: i64,
    pub radio_id: String,
    pub railroad: Option<String>,
    pub number: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub base: Option<String>,
    pub bases: i64,
    /// Of a radio that gave no address yet: `id` is of another table, and no record holds it.
    pub kept: bool,
}

/// "Locomotives heard, not on a train": visits heard in the last [`LOCO_RECENT_MS`] that no
/// train record (one with waysides, an EOT or DPU) holds.
pub fn loose_locos(visits: &[OpenVisit], recs: &[Value], now: i64) -> Vec<Value> {
    let on_train: HashSet<String> = recs
        .iter()
        .filter(|r| !locos_only(r))
        .flat_map(|r| r["parts"].as_array().cloned().unwrap_or_default())
        .filter_map(|k| k.as_str().map(str::to_owned))
        .collect();
    let mut out: Vec<Value> = visits
        .iter()
        .filter(|v| {
            now - v.end_ms < LOCO_RECENT_MS
                && (v.kept || !on_train.contains(&format!("visit:{}", v.id)))
        })
        .map(|v| {
            let rec = recs.iter().filter(|_| !v.kept).find(|r| {
                r["parts"].as_array().is_some_and(|p| {
                    p.iter()
                        .any(|k| k.as_str() == Some(&format!("visit:{}", v.id)))
                })
            });
            let mut l = json!({"radio_id": v.radio_id, "railroad": v.railroad, "number": v.number,
                "base": v.base, "visit_id": (!v.kept).then_some(v.id), "start_ms": v.start_ms, "last_ms": v.end_ms,
                "parked": v.end_ms - v.start_ms > PARKED_MS && v.bases <= 1,
                "record_id": rec.and_then(|r| r["id"].as_i64())});
            inferred::add(&mut l);
            l
        })
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(v["last_ms"].as_i64().unwrap_or(0)));
    out
}

/// What makes an active train worth a `train` update: the record, its state, and the ETA,
/// distance and head position in coarse steps.
fn fingerprint(a: &Value) -> String {
    let mut r = a.clone();
    for k in [
        "position",
        "rear_position",
        "eta_s",
        "eta_ms",
        "eta_error_s",
        "distance_mi",
    ] {
        if let Value::Object(m) = &mut r {
            m.remove(k);
        }
    }
    let eta = a["eta_s"].as_f64().map(|t| (t / 30.0).round() as i64);
    let dist = a["distance_mi"].as_f64().map(|d| (d * 5.0).round() as i64);
    // the map band and the line diagram bar move in quarter-mile steps
    let pos = a["position"]["mp_cont"]
        .as_f64()
        .map(|m| (m * 4.0).round() as i64);
    format!("{r}|{eta:?}|{dist:?}|{pos:?}|{}", a["position"]["wiu"])
}

/// The `train` live messages between the last active set (id -> (fingerprint, train)) and
/// this one: `new`, `update` (changed), `leave` (gone, with the last form of the train).
pub fn diff(prev: &mut BTreeMap<i64, (String, Value)>, cur: &[Value]) -> Vec<Value> {
    let mut ev = Vec::new();
    let mut next: BTreeMap<i64, (String, Value)> = BTreeMap::new();
    for a in cur {
        let Some(id) = a["id"].as_i64() else { continue };
        let fp = fingerprint(a);
        match prev.get(&id) {
            None => ev.push(json!({"kind": "train", "event": "new", "id": id, "record": a})),
            Some((old, _)) if *old != fp => {
                ev.push(json!({"kind": "train", "event": "update", "id": id, "record": a}))
            }
            _ => {}
        }
        next.insert(id, (fp, a.clone()));
    }
    for (id, (_, last)) in prev.iter() {
        if !next.contains_key(id) {
            ev.push(json!({"kind": "train", "event": "leave", "id": id, "record": last}));
        }
    }
    *prev = next;
    ev
}

impl crate::db::Db {
    /// Locomotive visits heard since `since`, with the road number bound to the radio and the
    /// serving base.
    pub fn open_visits(&self, since: i64) -> anyhow::Result<Vec<OpenVisit>> {
        let mut st = self.conn.prepare(
            "SELECT v.id, v.radio_id, v.start_ms, v.end_ms, v.base_id,
               (SELECT COUNT(*) FROM itc_visit_bases b WHERE b.visit_id = v.id),
               (SELECT railroad FROM itc_locos l WHERE l.radio_id = v.radio_id ORDER BY last_ms DESC LIMIT 1),
               (SELECT number FROM itc_locos l WHERE l.radio_id = v.radio_id ORDER BY last_ms DESC LIMIT 1)
             FROM itc_visits v WHERE v.end_ms >= ?1 ORDER BY v.end_ms DESC LIMIT 500",
        )?;
        let v = st
            .query_map([since], |r| {
                Ok(OpenVisit {
                    id: r.get(0)?,
                    radio_id: r.get(1)?,
                    start_ms: r.get(2)?,
                    end_ms: r.get(3)?,
                    base: r.get(4)?,
                    bases: r.get(5)?,
                    railroad: r.get(6)?,
                    number: r.get(7)?,
                    kept: false,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// The latest visit of each radio heard since `since` that gave no address yet, but whose ID
    /// suggests a road number.
    fn open_inferred(&self, since: i64) -> anyhow::Result<Vec<OpenVisit>> {
        let mut st = self.conn.prepare_cached(
            "SELECT v.id, v.start_ms, v.end_ms, v.base_id,
               (SELECT COUNT(*) FROM itc_radio_visit_bases b WHERE b.visit_id = v.id)
             FROM itc_radio_visits v WHERE v.radio_id = ?1 AND v.sightings >= ?2
             ORDER BY v.end_ms DESC LIMIT 1",
        )?;
        let mut out = Vec::new();
        for k in self.inferred_radios(since)? {
            out.push(st.query_row(
                rusqlite::params![k.radio_id, inferred::MIN_SIGHTINGS],
                |r| {
                    Ok(OpenVisit {
                        id: r.get(0)?,
                        radio_id: k.radio_id.clone(),
                        railroad: None,
                        number: None,
                        start_ms: r.get(1)?,
                        end_ms: r.get(2)?,
                        base: r.get(3)?,
                        bases: r.get(4)?,
                        kept: true,
                    })
                },
            )?);
        }
        Ok(out)
    }

    /// The Live page's data at `now`: active trains and locomotives on no train.
    pub fn live_now(
        &self,
        now: i64,
        station: Option<(f64, f64)>,
        crossings: Option<Arc<Crossings>>,
        max_mi: f64,
    ) -> anyhow::Result<(Vec<Value>, Vec<Value>)> {
        let mut recs = self.train_records(now - 12 * 3_600_000, 2_000)?;
        for r in &mut recs {
            self.add_heard(r, now)?;
            self.add_nearby(r, now)?;
            self.add_parked(r, now)?;
        }
        let mut geo = Geo::new(self.itc_lines()?, self.model_waysides()?, station);
        geo.crossings = crossings;
        geo.max_mi = max_mi;
        let mut trains = active(&recs, &geo, now);
        inferred::add_to_trains(&mut trains);
        let mut visits = self.open_visits(now - LOCO_RECENT_MS)?;
        visits.extend(self.open_inferred(now - LOCO_RECENT_MS)?);
        Ok((trains, loose_locos(&visits, &recs, now)))
    }

    /// The EOT messages of a record without the HOT commands to its device, which `eot.start_ms` and
    /// `eot.end_ms` count too: `first_ms`, `heard_ms` (the newest) and `motion` of the newest.
    /// Read from the frames each time, not stored with the record.
    fn add_heard(&self, r: &mut Value, now: i64) -> anyhow::Result<()> {
        let e = &r["eot"];
        if let (Some(unit), Some(from), Some(to)) = (
            e["unit_addr"].as_i64(),
            e["start_ms"].as_i64(),
            e["end_ms"].as_i64(),
        ) {
            // an open record can have newer messages; those after an old one belong to the next record
            let to = if now - to < ACTIVE_MS { now } else { to };
            if let Some((first, last, motion)) = self.eot_heard(unit, from, to)? {
                r["eot"]["first_ms"] = json!(first);
                r["eot"]["heard_ms"] = json!(last);
                r["eot"]["motion"] = json!(motion);
            }
        }
        Ok(())
    }

    /// `nearby` of a train that may still be active.
    /// Read from the frames each time, not stored with the record.
    fn add_nearby(&self, r: &mut Value, now: i64) -> anyhow::Result<()> {
        if !is_train(r) || now - last_ms(r) >= ACTIVE_MS {
            return Ok(());
        }
        let e = &r["eot"];
        if let (Some(unit), Some(from), Some(to), Some(closest)) = (
            e["unit_addr"].as_i64(),
            e["start_ms"].as_i64(),
            e["end_ms"].as_i64(),
            e["closest"]["ms"].as_i64(),
        ) {
            let b = trains::bursts(&self.unit_points(unit, from, to)?);
            if let Some(n) = trains::nearby(&b, closest) {
                r["nearby"] = json!(n);
            }
        }
        Ok(())
    }

    /// `parked` of a record whose rear device is heard now and does not move: `since_ms` and
    /// `last_ms`, also when that is not long yet ([`parked_since`] decides). `was_parked`: the
    /// last long stop before that, and `heard_ms`. Not stored either.
    fn add_parked(&self, r: &mut Value, now: i64) -> anyhow::Result<()> {
        let e = &r["eot"];
        if let (Some(unit), Some(from), Some(heard)) = (
            e["unit_addr"].as_i64(),
            e["start_ms"].as_i64(),
            e["heard_ms"].as_i64(),
        ) {
            if now - heard < ACTIVE_MS {
                let s = self.still(unit, from, now, ACTIVE_MS, STILL_MS)?;
                if let Some((since, last)) = s.now {
                    r["parked"] = json!({"since_ms": since, "last_ms": last});
                }
                if let Some((since, last)) = s.before {
                    r["was_parked"] =
                        json!({"since_ms": since, "last_ms": last, "heard_ms": s.heard_ms});
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
