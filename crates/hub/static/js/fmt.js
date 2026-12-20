// Shared formatting (docs/ui-design.md, "Confidence display"): times in the station's zone,
// speed units, ± errors, confidence marks, the ≠ badge, source chips and "—" with a reason.
// Pure functions that return HTML strings; no DOM access, so `node --test` can load this module.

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

/** 14:32:07 (24 h), or 14:32 with seconds: false. */
export function fmtTime(ms, { seconds = true } = {}) {
  if (ms == null) return "—";
  const f = dtf(seconds ? "hms" : "hm", { hour: "2-digit", minute: "2-digit", second: seconds ? "2-digit" : undefined, hourCycle: "h23" });
  return f.format(new Date(ms));
}

/** Dec 18 */
export const fmtDate = (ms) => (ms == null ? "—" : dtf("md", { month: "short", day: "numeric" }).format(new Date(ms)));

/** Dec 18, 14:32:07 */
export const fmtDateTime = (ms, opts) => (ms == null ? "—" : `${fmtDate(ms)}, ${fmtTime(ms, opts)}`);

/** The zone's short name at that time: PST, PDT, UTC, GMT+1. */
export const zoneName = (ms = Date.now()) => part(dtf("tz", { timeZoneName: "short" }), ms, "timeZoneName");

/** 14:32:07 PST: the shell clock. */
export const fmtClock = (ms = Date.now()) => `${fmtTime(ms)} ${zoneName(ms)}`;

/** Calendar day in the shown zone (for grouping rows by day): 2026-12-18. */
export function dayKey(ms) {
  const f = dtf("ymd", { year: "numeric", month: "2-digit", day: "2-digit" });
  return `${part(f, ms, "year")}-${part(f, ms, "month")}-${part(f, ms, "day")}`;
}

export function dur(ms) {
  const s = Math.round(ms / 1000), m = Math.floor(s / 60), h = Math.floor(m / 60), d = Math.floor(h / 24);
  return s < 60 ? `${s}s` : m < 60 ? `${m}m ${s % 60}s` : h < 24 ? `${h}h ${m % 60}m` : `${d}d ${h % 24}h`;
}

export function ago(ms, now = Date.now()) {
  const s = (now - ms) / 1000;
  return s < 60 ? "just now" : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`;
}

// ---------------------------------------------------------------- units and errors

export const SPEED_UNITS = { mph: [2.236936, "mph"], kmh: [3.6, "km/h"], ms: [1, "m/s"] };
let speedUnits = ["mph", "kmh"];
/** FREDHUB_SPEED_UNITS (from /api/config speed_units): the first is shown large, the others small. */
export function setSpeedUnits(u) {
  const ok = (u || []).filter((x) => SPEED_UNITS[x]);
  speedUnits = ok.length ? ok : ["mph", "kmh"];
}

/** A value with its error in a smaller muted font: `47 ±4 mph`. */
export const fmtErr = (text, err, unit = "", d = 0) =>
  `${text}${err != null ? ` <span class="err">±${num(err, d)}</span>` : ""}${unit ? ` ${unit}` : ""}`;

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

// ---------------------------------------------------------------- confidence, sources, reasons

/** The API's confidence words and the mark drawn before the value (shape, never colour alone). */
export const CONF_MARK = { confirmed: "", probable: "◐", possible: "○", inferred: "◇", estimated: "", unknown: "" };

export const SOURCES = ["eot", "hot", "dpu", "itc"];

const words = (s) => String(s ?? "").replace(/_/g, " ");

/** Hover text: "probable · ITC · handover · <note>". */
export function confTip(v = {}) {
  return [v.confidence, v.source && String(v.source).toUpperCase().replace("+", " + "), v.method && words(v.method), v.note]
    .filter(Boolean).join(" · ");
}

/**
 * A model value: `html` is the formatted value (already escaped), `v` the API object that carries
 * `confidence`, `source`, `method` (and `note`). confirmed: plain; probable ◐; possible ○ muted with
 * "?"; inferred ◇; estimated plain (its error is part of `html`); unknown: faint.
 */
export function fmtValue(html, v = {}, { disagree } = {}) {
  const c = CONF_MARK[v.confidence] !== undefined ? v.confidence : "";
  const tip = confTip(v);
  const body = `<span class="cf${c ? ` ${c}` : ""}"${tip ? ` title="${esc(tip)}"` : ""}>${html}</span>`;
  return disagree ? body + disagreeBadge(disagree === true ? "" : disagree) : body;
}

/** The ≠ badge: sources disagree; `other` is the other value when it is short. */
export const disagreeBadge = (other = "", tip = "the sources disagree") =>
  `<span class="dis" title="${esc(tip)}">≠${other ? ` ${esc(other)}` : ""}</span>`;

/** Why a value is missing while its decoder is live (API `none` codes, A5). */
export const REASONS = {
  no_track_distance: "no track distance (set FREDHUB_LAT/LON or FREDHUB_TRACK_DISTANCE_M)",
  too_few_bursts: "too few bursts",
  no_clear_pass: "no clear pass: slow, stopped or closest approach not heard",
  no_block_clearing_at_station: "no block clearing heard at the station",
  not_at_station: "the train did not pass the station",
  no_eot_presence_fits: "no EOT presence fits this train",
  ambiguous: "more than one candidate; not joined",
  not_heard: "not heard",
  not_measured: "not measured here",
  // Live page (0.13.0): from the train model and the active-train state
  not_heard_yet: "not heard yet",
  measured_at_station: "measured when the train clears the blocks at the station",
  no_wayside_speed: "no wayside speed: too few waysides heard near the station",
  too_few_waysides: "too few waysides with a milepost around the station",
  no_station_on_line: "the station is not on this line (or no line data)",
  no_hot_command: "no HOT command heard for this EOT unit",
  no_dpu: "no DPU messages for this train",
  // Live page (0.14.0): approaching trains left off the map and "Passing now"
  too_far: "further out than the Live page shows",
  not_closing: "not getting closer: parked, working a yard, or signal drops that only look like a train",
  // Trains list (0.15.0)
  no_handover_near_head: "no locomotive handed over between bases near the time the head passed",
  eot_joined_early: "EOT joined while the train approached: no Doppler pass yet",
  not_moving: "the EOT did not move",
  no_eot_frames: "only HOT commands heard, no EOT frames",
  // Train page (0.16.0)
  no_wayside_track: "no wayside track: no signals were heard dropping behind this train",
  no_closest_approach: "no closest approach: no Doppler fit and no RF peak that stands out",
  eot_closest_before_head: "the EOT's closest approach came before the head: they do not fit as one train",
  no_block_clear_heard: "the block behind the rear was not heard clearing",
  not_yet: "not yet",
  first_wayside: "the first wayside of the track: no leg before it",
  no_milepost: "no milepost for this wayside",
  no_dpu_state: "no state message heard from this unit",
};

let stationLabel = "station";
/** The station's name from FREDHUB_STATION_LABEL (/api/config `station_label`), default "station". */
export function setStationLabel(l) { stationLabel = l && String(l).trim() ? String(l).trim() : "station"; }
export const stationName = () => stationLabel;
/**
 * A text that names the station, with the label in its place: "Head at station" ->
 * "Head at Hilltop", "near the station" -> "near Hilltop". Unchanged while no label is set.
 */
export const withStation = (s) => (stationLabel === "station" ? String(s)
  : String(s).replace(/\b(?:the )?station\b/g, () => stationLabel));

/** "—" in the faint colour; with a reason, a dotted underline and the reason on hover or tap. */
export function noneMark(reason) {
  if (!reason) return `<span class="none">—</span>`;
  const text = withStation(REASONS[reason] || words(reason));
  return `<span class="none" title="${esc(text)}" tabindex="0">—</span>`;
}

/** Source chip (EOT blue, HOT teal, DPU amber, ITC violet); dashed while that decoder is not live now. */
export function srcChip(src, live = true) {
  const s = String(src).toLowerCase(), name = s.toUpperCase();
  return `<span class="s ${esc(s)}${live ? "" : " off"}"${live ? "" : ` title="${esc(name)} not live now"`}>${esc(name)}</span>`;
}

/** The legend line at the foot of each data page. */
export const LEGEND = `<div class="legend"><span>◐ probable</span><span class="cf possible">possible</span><span>◇ inferred (code table)</span>`
  + `<span>47 <span class="err">±4</span> estimated</span><span><span class="none">—</span> not measured (hover for why)</span>`
  + `<span>${disagreeBadge()} sources disagree</span></div>`;
