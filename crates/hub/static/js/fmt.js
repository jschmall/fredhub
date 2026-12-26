// Shared formatting (docs/technical/web-ui.md, "Confidence display"): times in the station's zone,
// speed units, ± errors, confidence words, text boxes, source chips and "No data" with a reason.
// Pure functions that return HTML strings; no DOM access, so `node --test` can load this module.
// The words themselves are in words.js.

import { RECEIVERS, WORDS, cap, confidence, rxName, wordText } from "./words.js";

export const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

/** At most `d` decimals, no trailing zeros, no float noise (-79.30000305 -> -79.3); "—" for no number. */
export const num = (v, d = 3) => (v == null || v === "" || Number.isNaN(+v) ? "—" : String(+(+v).toFixed(d)));

// ---------------------------------------------------------------- time

let zone; // undefined: the browser's own zone
const cache = new Map();
function dtf(key, opts) {
  const k = `${zone}|${key}`;
  let f = cache.get(k);
  if (!f) { f = new Intl.DateTimeFormat("en-US", { ...opts, timeZone: zone }); cache.set(k, f); }
  return f;
}

/** Show times in this IANA zone (FREDHUB_TIMEZONE); empty or not known: the browser's zone. Returns the zone used. */
export function setZone(tz) {
  zone = undefined;
  if (tz) {
    try { new Intl.DateTimeFormat("en-US", { timeZone: tz }); zone = tz; } catch (_) { /* unknown zone */ }
  }
  cache.clear();
  return zone;
}

const part = (f, ms, type) => f.formatToParts(new Date(ms)).find((p) => p.type === type)?.value ?? "";

/** 2:32:07 PM (12 h), or 2:32 PM with seconds: false. */
export function fmtTime(ms, { seconds = true } = {}) {
  if (ms == null) return "—";
  const f = dtf(seconds ? "hms" : "hm", { hour: "numeric", minute: "2-digit", second: seconds ? "2-digit" : undefined, hourCycle: "h12" });
  return f.format(new Date(ms)).replace(/\s/g, " "); // newer ICU data puts a narrow space before PM
}
/** 2:32 PM: the main pages show no seconds. */
export const fmtHm = (ms) => fmtTime(ms, { seconds: false });

/** Dec 18 */
export const fmtDate = (ms) => (ms == null ? "—" : dtf("md", { month: "short", day: "numeric" }).format(new Date(ms)));

/** Dec 18, 2:32:07 PM */
export const fmtDateTime = (ms, opts) => (ms == null ? "—" : `${fmtDate(ms)}, ${fmtTime(ms, opts)}`);

/** 2:32 PM, or 2:32 PM on Dec 18 when that is not today: for a time that can be from an earlier day. */
export const fmtWhen = (ms, now = Date.now()) => (ms == null || dayKey(ms) === dayKey(now) ? fmtHm(ms) : `${fmtHm(ms)} on ${fmtDate(ms)}`);

/** The zone's short name at that time: PST, PDT, UTC, GMT+1. */
export const zoneName = (ms = Date.now()) => part(dtf("tz", { timeZoneName: "short" }), ms, "timeZoneName");

/** 2:32 PM PST: the shell clock. */
export const fmtClock = (ms = Date.now()) => `${fmtHm(ms)} ${zoneName(ms)}`;

/** Calendar day in the shown zone (for grouping rows by day): 2026-12-18. */
export function dayKey(ms) {
  const f = dtf("ymd", { year: "numeric", month: "2-digit", day: "2-digit" });
  return `${part(f, ms, "year")}-${part(f, ms, "month")}-${part(f, ms, "day")}`;
}

const plural = (n, unit) => `${n} ${unit}${n === 1 ? "" : "s"}`;
/** "25 seconds", "25 minutes", "1 hour 37 minutes", "2 days 3 hours". */
export function dur(ms) {
  const s = Math.max(0, Math.round(ms / 1000)), m = Math.floor(s / 60), h = Math.floor(m / 60), d = Math.floor(h / 24);
  const two = (a, au, b, bu) => plural(a, au) + (b ? ` ${plural(b, bu)}` : "");
  return s < 60 ? plural(s, "second") : m < 60 ? plural(m, "minute") : h < 24 ? two(h, "hour", m % 60, "minute") : two(d, "day", h % 24, "hour");
}
/** The same in short form, for tables: "25 s", "25 min", "1 h 37 min", "2 d 3 h". */
export function durShort(ms) {
  return dur(ms).replace(/ seconds?/, " s").replace(/ minutes?/, " min").replace(/ hours?/, " h").replace(/ days?/, " d");
}

/** "Less than 1 minute ago", "4 minutes ago", "2 hours ago", "3 days ago". */
export function ago(ms, now = Date.now()) {
  const s = (now - ms) / 1000;
  return s < 60 ? "Less than 1 minute ago" : `${s < 3600 ? plural(Math.floor(s / 60), "minute") : s < 86400 ? plural(Math.floor(s / 3600), "hour") : plural(Math.floor(s / 86400), "day")} ago`;
}

// ---------------------------------------------------------------- units and errors

export const SPEED_UNITS = { mph: [2.236936, "mph"], kmh: [3.6, "km/h"], ms: [1, "m/s"] };
let speedUnits = ["mph", "kmh"];
/** FREDHUB_SPEED_UNITS (from /api/config speed_units): the first is shown large, the others small. */
export function setSpeedUnits(u) {
  const ok = (u || []).filter((x) => SPEED_UNITS[x]);
  speedUnits = ok.length ? ok : ["mph", "kmh"];
}

/** A value with its error in a smaller muted font: `47 mph (±4)`. */
export const fmtErr = (text, err, unit = "", d = 0) =>
  `${text}${unit ? ` ${unit}` : ""}${err != null ? ` <span class="err">(±${num(err, d)})</span>` : ""}`;

/** Speed in m/s (with an error in m/s) in the configured units: first unit large, the rest small. */
export function fmtSpeed(mps, { err_mps, units = speedUnits } = {}) {
  if (mps == null || Number.isNaN(+mps)) return noneMark();
  const [first, ...rest] = units;
  const [k, name] = SPEED_UNITS[first];
  const main = fmtErr(String(Math.round(mps * k)), err_mps == null ? null : err_mps * k, name);
  const more = rest.map((u) => `${Math.round(mps * SPEED_UNITS[u][0])} ${SPEED_UNITS[u][1]}`).join(" · ");
  return more ? `${main} <span class="u2">${more}</span>` : main;
}

/** Speed given in mph (the train model's wayside speed). */
export const fmtMph = (mph, err_mph, opts) =>
  fmtSpeed(mph == null ? null : mph / SPEED_UNITS.mph[0], { ...opts, err_mps: err_mph == null ? undefined : err_mph / SPEED_UNITS.mph[0] });

/** No freight train is longer than this: a larger result comes from a signal that stayed red. */
export const MAX_LENGTH_MI = 4;
/**
 * A train length for the main pages, never more exact than the data: "about 1.1 miles (±0.2)",
 * "less than 2.4 miles" when the error is half of the value or more, null when it is not reliable.
 */
export function lengthPhrase(mi, err) {
  if (mi == null || mi > MAX_LENGTH_MI || mi <= 0) return null;
  if (err != null && err >= mi / 2) return `less than ${num(Math.max(0.1, mi + err), 1)} miles`;
  return `about ${num(mi, 1)} ${num(mi, 1) === "1" ? "mile" : "miles"}${err != null ? ` <span class="err">(±${num(err, 1)})</span>` : ""}`;
}

// ---------------------------------------------------------------- text boxes

/**
 * Attributes that give an element a text box (js/tips.js): hover, tap, or the keyboard opens it.
 * `word`: a key of WORDS, for the link to the words page. `link: true` on a link or a button,
 * which keeps its own action and role.
 */
export function tip(text, { word, link = false } = {}) {
  if (!text) return "";
  return ` data-tip="${esc(text)}"${word && WORDS[word] ? ` data-word="${esc(word)}"` : ""}${link ? "" : ' tabindex="0" role="button"'}`;
}
/** A label with the explanation of its term: a dotted underline and a text box. `html` is escaped by the caller. */
export const term = (key, html) => `<span class="term"${tip(wordText(key), { word: key })}>${html ?? esc(cap(WORDS[key].name))}</span>`;

// ---------------------------------------------------------------- confidence, sources, reasons

export const SOURCES = ["eot", "hot", "dpu", "itc"];

const words = (s) => String(s ?? "").replace(/_/g, " ");

/** How the hub found a value (the API's `method`), in plain words. */
export const METHODS = {
  base_order: "order of the radio towers", handover: "tower change", wayside_sequence: "order of the signal sites",
  learned_order: "order of the signal sites, learned from the trains", learned_place: "place where the rear devices are nearest",
  waysides: "times at the signal sites", block_clearing: "signal times", doppler: "frequency change of the rear device",
  eot_closest_after_head: "time of the rear device after the front", rf_peak: "strongest signal",
};

/** Text for the box of a value: "Likely. From: Train-control radio (ITC), tower change." */
export function confTip(v = {}) {
  const from = [v.source && String(v.source).toLowerCase().split("+").map((k) => (RECEIVERS[k] ? rxName(k) : k)).join(" and "),
    v.method && (METHODS[v.method] || words(v.method))].filter(Boolean).join(", ");
  return [v.confidence && `${confidence(v.confidence)}.`, from && `From: ${from}.`, v.note].filter(Boolean).join(" ");
}

/** The confidence words that a value carries after it. The others are in its text box only. */
export const CONF_WORD = { probable: "likely", possible: "possible" };
const CONFS = ["confirmed", "probable", "possible", "inferred", "estimated", "unknown"];

/**
 * A model value: `html` is the formatted value (already escaped), `v` the API object that carries
 * `confidence`, `source`, `method` (and `note`). probable: "likely" after the value; possible:
 * muted, with "possible" after it; unknown: faint; an estimated value has its error in `html`.
 * `quiet: true` on a link or in a table row: no text box of its own.
 */
export function fmtValue(html, v = {}, { disagree, quiet = false } = {}) {
  const c = CONFS.includes(v.confidence) ? v.confidence : "";
  const word = CONF_WORD[c] ? ` <span class="cw">${CONF_WORD[c]}</span>` : "";
  const t = quiet ? "" : tip(confTip(v), { word: { probable: "likely", possible: "possible", inferred: "signal", estimated: "estimated" }[c] });
  const body = `<span class="cf${c ? ` ${c}` : ""}"${t}>${html}${word}</span>`;
  return disagree ? body + disagreeBadge(disagree === true ? "" : disagree) : body;
}

/** The ≠ badge: two methods disagree; `other` is the other value when it is short. */
export const disagreeBadge = (other = "", text = "") =>
  `<span class="dis"${tip(text || (other ? `Two methods disagree. The other result is ${other}.` : "Two methods disagree."), { word: "disagree" })}>≠${other ? ` ${esc(other)}` : ""}</span>`;

/** Why a value is missing while its receiver is on (API `none` codes, A5). "the station" becomes the label. */
export const REASONS = {
  no_track_distance: "The position of the receiver is not configured.",
  too_few_bursts: "fredhub heard too few messages directly from the train.",
  no_direct_frames: "No message is known to come directly from the train.",
  line_not_known: "More than one rail line is near, and fredhub does not know which line this train used.",
  not_proven: "Not measured. fredhub does not show this speed until tests show that it is correct.",
  no_clear_pass: "The train was slow or stopped, or fredhub did not hear it at the nearest point.",
  no_block_clearing_at_station: "fredhub did not hear when the rear passed the signals.",
  not_at_station: "No signal data shows this train at the station.",
  no_eot_presence_fits: "No rear device matches this train.",
  ambiguous: "More than one match is possible. fredhub did not select one.",
  not_heard: "Not heard.",
  parked: "The train is parked.",
  not_measured: "Not measured.",
  not_heard_yet: "Not heard yet.",
  measured_at_station: "fredhub measures this when the train passes the station.",
  no_wayside_speed: "fredhub heard too few signal sites near the station.",
  too_few_waysides: "fredhub knows too few signal sites with a mile marker near the station.",
  no_station_on_line: "The station is not on this rail line, or fredhub has no data for this line.",
  no_hot_command: "fredhub heard no front device for this train.",
  no_dpu: "fredhub heard no remote locomotives for this train.",
  no_mileposts: "fredhub does not know the distances between the signal sites on this rail line.",
  no_compass: "The signals do not show the compass direction.",
  place_not_known: "fredhub does not know yet where trains on this rail line pass the station.",
  too_far_time: "This page shows trains that are about 20 minutes away or less.",
  too_far: "This page shows trains up to {miles} miles away.",
  moved_after_stop: "The train moved after a long stop, and fredhub did not hear it pass a signal since then.",
  front_without_rear: "A signal changed while the rear device of the train did not move. The change can be from a different train.",
  not_closing: "It does not come nearer.",
  no_handover_near_head: "No locomotive radio matches the time of this train.",
  eot_joined_early: "fredhub did not hear the rear device pass the station.",
  not_moving: "The rear device did not move.",
  no_eot_frames: "fredhub heard only the front device.",
  no_wayside_track: "No signal changes match this train.",
  no_closest_approach: "The radio signal does not show when the rear was nearest.",
  eot_closest_before_head: "The times of the front and the rear do not agree.",
  no_block_clear_heard: "fredhub did not hear when the signal changed back.",
  not_yet: "Not yet.",
  first_wayside: "This is the first signal site for this train.",
  no_milepost: "The mile marker of this signal site is unknown.",
  no_dpu_state: "fredhub heard no status from this locomotive.",
};
let maxMiles = 15;
/** How far out Live shows trains: FREDHUB_LIVE_DISTANCE_MI (/api/config `approach_max_mi`). A hub before 0.37.0 does not send it. */
export function setMaxMiles(n) { maxMiles = n > 0 ? n : 15; }
export const reasonText = (code) => withStation((REASONS[code] || `${cap(words(code))}.`).replace("{miles}", String(maxMiles)));

const NO_LABEL = "the receiver";
let stationLabel = NO_LABEL;
/** The name of the place from FREDHUB_STATION_LABEL (/api/config `station_label`). Without one, the hub sends "station": then "the receiver". */
export function setStationLabel(l) { const t = String(l ?? "").trim(); stationLabel = t && t !== "station" ? t : NO_LABEL; }
export const hasStationLabel = () => stationLabel !== NO_LABEL;
export const stationName = () => stationLabel;
/** A text with the label in place of "the station": "near the station" -> "near Hilltop". */
export const withStation = (s) => String(s).replace(/\b([Tt]he )?station\b/g, (m) => (m[0] === "T" ? cap(stationLabel) : stationLabel));

/** "No data" in the faint color with the reason in a text box; "—" when there is no reason to give. */
export function noneMark(reason) {
  if (!reason) return `<span class="none" aria-label="No data">—</span>`;
  return `<span class="none"${tip(reasonText(reason), { word: "no-data" })}>No data</span>`;
}

/** Source chip (EOT blue, HOT teal, DPU amber, ITC violet) with its name in a text box; dashed while that receiver does not report. */
export function srcChip(src, live = true, { link = false } = {}) {
  const s = String(src).toLowerCase(), R = RECEIVERS[s];
  const text = `${R ? rxName(s) : s.toUpperCase()}${live ? "" : ": the receiver does not report now"}`;
  return `<span class="s ${esc(s)}${live ? "" : " off"}"${tip(text, { word: R?.word, link })}>${esc(s.toUpperCase())}</span>`;
}

/** The box for a failed request: what it means first, the technical text in a fold. */
export const errorHtml = (e, what = "fredhub cannot show this data now. Try again in one minute.") =>
  `<div class="body err-box"><p>${what}</p><details><summary>Technical details</summary><p class="mono">${esc(e?.message || e)}</p></details></div>`;

/** The line at the foot of each data page that explains the marks. */
export const LEGEND = `<div class="legend"><span><b>Likely</b> and <b>possible</b>: fredhub is not sure of the match.</span>`
  + `<span><b>±</b>: the usual size of the error.</span><span><b>No data</b>: select it to see the reason.</span>`
  + `<a href="#/words">What do these words mean?</a></div>`;
