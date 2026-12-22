// Trains list (#/trains): the table's columns, rows and filters (docs/technical/web-ui.md, "Trains").
// Pure: no DOM, no fetch; tested with node (js-tests/trains.test.mjs).
//
// The table shows time, direction, locomotives, speed and length. "Show technical columns" adds
// the groups of the rear device, the front device and the remote locomotives (`tech`).
//
// The hide rule on this page: the list shows records from the past, which keep what was
// recorded (open question 1), and the active ones, which follow the live decoders strictly.
// A decoder's column group is shown while that decoder is live, or while a past row on the
// page has a value from it (its chip then dashed: "not live now"). A decoder that is down and
// recorded nothing on the page has its group left out. In an active row, the cells of a
// decoder that is not live stay empty.

import { esc, num, fmtHm, fmtValue, noneMark, srcChip, dayKey, fmtDate, stationName, tip } from "./fmt.js";
import { directionHtml, lengthHtml, locosText, speedHtml, stateBadge, stateOf, timeAt } from "./live-model.js";
import { CLASS_LABEL, count } from "./words.js";

/** Record classes, in the order of the filter chips (A12). */
export const CLASSES = [
  { key: "train", label: CLASS_LABEL.train },
  { key: "locos_only", label: CLASS_LABEL.locos_only, needs: "itc" },
  { key: "polling", label: CLASS_LABEL.polling, needs: "hot" },
  { key: "idle", label: CLASS_LABEL.idle, needs: "eot" },
  { key: "dpu_only", label: CLASS_LABEL.dpu_only, needs: "dpu" },
];

/** Time ranges of the top bar: key -> look-back in hours ("today": since local midnight). */
export const RANGES = [
  { key: "today", label: "Today" },
  { key: "24h", label: "24 hours", hours: 24 },
  { key: "3d", label: "3 days", hours: 72 },
  { key: "7d", label: "7 days", hours: 168 },
];

/** Column groups, by source. `has(r)`: the record has a value from this source. */
export const GROUPS = [
  {
    src: "itc", label: "",
    cols: [{ key: "direction", label: "Direction" }, { key: "locos", label: "Locomotives" }, { key: "speed", label: "Speed" }, { key: "length", label: "Length" }],
    has: (r) => (r.sources || []).includes("itc"),
  },
  {
    src: "eot", tech: true, label: "Rear device",
    cols: [{ key: "unit", label: "Rear device" }, { key: "bp", label: "Brake air pressure" }, { key: "doppler", label: "Speed from the rear device" }],
    has: (r) => (r.sources || []).includes("eot"),
  },
  { src: "hot", tech: true, label: "Front device", cols: [{ key: "hot", label: "Front device" }], has: (r) => (r.sources || []).includes("hot") },
  { src: "dpu", tech: true, label: "Remote locomotives", cols: [{ key: "dpu", label: "Remote locomotives" }], has: (r) => r.dpu != null || (r.sources || []).includes("dpu") },
];

/** Active records (from /api/trains/active) by id: the state that the pages show (the list ignores `hidden`). */
export const activeStates = (resp) => new Map((resp?.trains || []).map((t) => [t.id, stateOf(t)]));

/**
 * The column groups shown, and the sources left out. `rows` are the page's records, `active`
 * the Map of active ids.
 */
export function columns(src, rows, active = new Map(), { tech = true } = {}) {
  const shown = [], hidden = [];
  for (const g of GROUPS) {
    if (g.tech && !tech) continue;
    const live = src.isLive(g.src);
    const recorded = rows.some((r) => !active.has(r.id) && g.has(r));
    if (live || recorded) shown.push({ ...g, live });
    else hidden.push(g.src);
  }
  return { groups: shown, hidden };
}

const why = (code, fallback) => noneMark(code || fallback);

const past = { past: true };
const RX_ALL = { visible: () => true };
export const locosCell = (r) => locosText(r, RX_ALL, past) || why(r.none?.locos, r.waysides ? "no_handover_near_head" : "not_heard");
export const speedCell = (r) => (r.speeds?.wayside?.mph == null ? why(r.none?.speed_wayside, "not_measured") : speedHtml(r, RX_ALL, past));

/** Rear device with its join: likely at the closest approach; possible while joined by presence only. */
export function unitCell(r) {
  if (r.unit_addr == null || !r.eot) return why(r.none?.eot, r.waysides ? "no_eot_presence_fits" : null);
  const early = r.eot.join === "presence_overlap";
  const conf = ["probable", "possible"].includes(r.eot.confidence) ? r.eot.confidence : "confirmed";
  const note = early
    ? `fredhub heard the device from ${fmtHm(r.eot.start_ms)} to ${fmtHm(r.eot.end_ms)}, but not at its nearest point.`
    : r.eot.join === "closest_approach" ? "Its nearest point came after the front passed." : "";
  let html = fmtValue(esc(r.unit_addr), { confidence: conf, source: "eot", note });
  if (r.class === "idle") html += ` <span class="sub">Does not move</span>`;
  if (r.class === "polling") html += ` <span class="sub">Not heard. A front device speaks to it.</span>`;
  return html;
}

export function bpCell(r) {
  if (!r.eot || (r.min_pressure == null && r.max_pressure == null)) return why(r.none?.brake_pipe, r.eot ? "no_eot_frames" : null);
  const a = r.min_pressure, b = r.max_pressure;
  return a === b || a == null || b == null ? `${a ?? b} psi` : `${a} to ${b} psi`;
}

export function dopplerCell(r) {
  const d = r.speeds?.doppler?.mph;
  if (d == null) return why(r.none?.doppler, r.eot ? r.speed?.none : null);
  return fmtValue(`${num(d, 0)} mph`, r.speeds.doppler);
}

export function hotCell(r) {
  if (r.eot && r.hot_frames > 0) return `Speaks to rear device ${esc(r.unit_addr)}`;
  return why(r.none?.hot, r.eot ? "no_hot_command" : null);
}

export function dpuCell(r) {
  const d = r.dpu;
  if (!d) return why(r.none?.dpu, null);
  const remotes = (d.units || []).filter((u) => u.role === "remote").length;
  const text = remotes ? count(remotes, "remote locomotive") : "Heard";
  return fmtValue(esc(text), d);
}

const CELLS = { direction: directionHtml, locos: locosCell, speed: speedCell, length: lengthHtml, unit: unitCell, bp: bpCell, doppler: dopplerCell, hot: hotCell, dpu: dpuCell };

const trainLink = (r) => `#/train/${r.id}${r.anchor_ms != null ? `?t=${r.anchor_ms}` : ""}`;

/** First column: the time at the station, else the time when fredhub first heard it; the state of an active train. */
export function firstCell(r, state) {
  const at = timeAt(r);
  const note = at.note ? ` <span class="muted sub"${at.note === "First heard" && r.waysides ? tip(`No signal data gives the time at ${stationName()}.`) : ""}>${at.note}</span>` : "";
  return `<a href="${trainLink(r)}"><b>${fmtHm(at.ms)}</b></a>${note}${state ? ` ${stateBadge(state)}` : ""}`;
}

/**
 * One table row. `groups` from `columns()`; `state` the active state of this record or null.
 * In an active row the cells of a decoder that is not live have no value (the strict rule).
 */
export function rowHtml(r, groups, src, state = null) {
  const cells = [`<td class="c1">${firstCell(r, state)}</td>`];
  for (const g of groups) {
    for (const c of g.cols) {
      const label = c.key === "direction" ? "" : ` data-l="${c.label}"`;
      if (state && !g.live) {
        cells.push(`<td${label}><span class="none">—</span></td>`);
        continue;
      }
      cells.push(`<td${label}>${CELLS[c.key](r)}</td>`);
    }
  }
  return `<tr class="row${state ? " active" : ""}" data-id="${esc(r.id)}">${cells.join("")}</tr>`;
}

/** "Today · Friday 18 December", "Yesterday · ...", else the date. */
export function dayLabel(ms, now = Date.now()) {
  const k = dayKey(ms);
  if (k === dayKey(now)) return `Today · ${fmtDate(ms)}`;
  if (k === dayKey(now - 86_400_000)) return `Yesterday · ${fmtDate(ms)}`;
  return fmtDate(ms);
}

/** The table: two header rows (groups, columns), rows grouped by the day of their time. */
export function tableHtml(rows, src, active = new Map(), now = Date.now(), { tech = false } = {}) {
  const { groups } = columns(src, rows, active, { tech });
  const ncol = 1 + groups.reduce((n, g) => n + g.cols.length, 0);
  const grp = groups.some((g) => g.tech) ? `<tr class="grp hide-n"><th></th>${groups.map((g) => `<th colspan="${g.cols.length}">${g.tech ? srcChip(g.src, g.live) : ""}</th>`).join("")}</tr>` : "";
  const head = `<tr><th>Time at ${esc(stationName())}</th>${groups.flatMap((g) => g.cols.map((c) => `<th>${esc(c.label)}</th>`)).join("")}</tr>`;
  let body = "", day = null;
  for (const r of rows) {
    const k = dayKey(r.anchor_ms);
    if (k !== day) {
      day = k;
      body += `<tr class="day"><td colspan="${ncol}">${esc(dayLabel(r.anchor_ms, now))}</td></tr>`;
    }
    body += rowHtml(r, groups, src, active.get(r.id) || null);
  }
  return `<div class="scroll"><table class="cards trains"><thead>${grp}${head}</thead><tbody>${body}</tbody></table></div>`;
}

// ---------------------------------------------------------------- filters and the API query

/** The page's state from the route's query (`#/trains?range=3d&class=train&q=..&dir=..&page=2`). */
export function stateFromQuery(q = {}) {
  const classes = String(q.class || "train").split(",").filter((c) => CLASSES.some((x) => x.key === c));
  return {
    range: RANGES.some((r) => r.key === q.range) ? q.range : q.since || q.until ? "custom" : "24h",
    since: q.since ? +q.since : null,
    until: q.until ? +q.until : null,
    classes: classes.length ? classes : ["train"],
    q: q.q || "",
    dir: q.dir || "",
    sort: q.sort === "end" ? "end" : "anchor",
    page: Math.max(1, +q.page || 1),
  };
}

/** The route query of a state (defaults left out). */
export function queryOf(s) {
  const p = new URLSearchParams();
  if (s.range !== "24h") p.set("range", s.range);
  if (s.range === "custom") {
    if (s.since != null) p.set("since", s.since);
    if (s.until != null) p.set("until", s.until);
  }
  if (s.classes.join(",") !== "train") p.set("class", s.classes.join(","));
  if (s.q) p.set("q", s.q);
  if (s.dir) p.set("dir", s.dir);
  if (s.sort !== "anchor") p.set("sort", s.sort);
  if (s.page > 1) p.set("page", s.page);
  return p.toString();
}

/** Start of the local day of `now` in the station's zone (dayKey), by stepping back from now. */
export function dayStart(now = Date.now()) {
  const k = dayKey(now);
  let lo = now - 26 * 3_600_000, hi = now;
  while (hi - lo > 1000) {
    const mid = Math.floor((lo + hi) / 2);
    if (dayKey(mid) === k) hi = mid; else lo = mid;
  }
  return hi;
}

export const PAGE_SIZE = 100;

/** /api/trains parameters for a state. */
export function apiParams(s, now = Date.now(), { csv = false } = {}) {
  const p = new URLSearchParams();
  const r = RANGES.find((x) => x.key === s.range);
  const since = s.range === "custom" ? s.since ?? now - 24 * 3_600_000 : s.range === "today" ? dayStart(now) : now - (r?.hours ?? 24) * 3_600_000;
  p.set("since", Math.floor(since));
  if (s.range === "custom" && s.until != null) p.set("until", s.until);
  p.set("sort", s.sort);
  p.set("class", s.classes.join(","));
  if (s.q) p.set("q", s.q);
  if (s.dir) p.set("dir", s.dir);
  if (csv) p.set("format", "csv");
  else {
    p.set("limit", PAGE_SIZE);
    p.set("offset", (s.page - 1) * PAGE_SIZE);
  }
  return p.toString();
}

/** Filter chips with counts; chips of a decoder that is not live and counted nothing are left out. */
export function chipsHtml(s, counts = {}, src) {
  return CLASSES.filter((c) => !c.needs || src.isLive(c.needs) || (counts[c.key] || 0) > 0)
    .map((c) => `<button class="chip${s.classes.includes(c.key) ? " on" : ""}" data-class="${c.key}" aria-pressed="${s.classes.includes(c.key)}">${esc(c.label)} <b>${counts[c.key] ?? 0}</b></button>`)
    .join("");
}

/** Footer line: "8 of 31 trains. 3 trains have uncertain matches. The train details list them." */
export function footerText(resp, shown, noun = "train") {
  const n = resp?.ambiguous;
  return `${shown} of ${count(resp?.total ?? shown, noun)}.${n ? ` ${count(n, noun)} ${n === 1 ? "has" : "have"} uncertain matches. The train details list them.` : ""}`;
}

/** Page buttons: 1 2 3 ... */
export function pagerHtml(s, total) {
  const n = Math.max(1, Math.ceil((total || 0) / PAGE_SIZE));
  if (n <= 1) return "";
  return `<span class="seg pager">${Array.from({ length: n }, (_, i) => `<button data-page="${i + 1}"${i + 1 === s.page ? ` class="on"` : ""}>${i + 1}</button>`).join("")}</span>`;
}

/** Rising mileposts along the train's way (for the arrow), from its waysides in time order. */
export function risingMileposts(r) {
  const w = (r.waysides || []).filter((x) => x.milepost != null && x.head_ms != null).sort((a, b) => a.head_ms - b.head_ms);
  if (w.length < 2) return null;
  const d = w.at(-1).milepost - w[0].milepost;
  return d === 0 ? null : d > 0;
}
