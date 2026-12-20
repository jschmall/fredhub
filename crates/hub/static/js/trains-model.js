// Trains list (#/trains): the table's columns, rows and filters (docs/ui-design.md, "Trains").
// Pure: no DOM, no fetch; tested with node (js-tests/trains.test.mjs).
//
// The hide rule on this page: the list shows records from the past, which keep what was
// recorded (open question 1), and the active ones, which follow the live decoders strictly.
// A decoder's column group is shown while that decoder is live, or while a past row on the
// page has a value from it (its chip then dashed: "not live now"). A decoder that is down and
// recorded nothing on the page has its group left out. In an active row, the cells of a
// decoder that is not live stay empty.

import { esc, num, fmtTime, fmtValue, noneMark, srcChip, dayKey, fmtDate, disagreeBadge, withStation } from "./fmt.js";
import { locosInOrder, roadHtml } from "./live-model.js";

/** Record classes, in the order of the filter chips (A12). */
export const CLASSES = [
  { key: "train", label: "Trains" },
  { key: "locos_only", label: "Locomotives only", needs: "itc" },
  { key: "polling", label: "Polling", needs: "hot" },
  { key: "idle", label: "Idle EOT", needs: "eot" },
  { key: "dpu_only", label: "DPU only", needs: "dpu" },
];

/** Time ranges of the top bar: key -> look-back in hours ("today": since local midnight). */
export const RANGES = [
  { key: "today", label: "Today" },
  { key: "24h", label: "24 h", hours: 24 },
  { key: "3d", label: "3 d", hours: 72 },
  { key: "7d", label: "7 d", hours: 168 },
];

/** Column groups, by source. `has(r)`: the record has a value from this source. */
export const GROUPS = [
  {
    src: "itc", label: "ITC · waysides and locomotives",
    cols: [{ key: "direction", label: "Direction" }, { key: "locos", label: "Locomotives" }, { key: "speed", label: "Speed", num: true }, { key: "length", label: "Length", num: true }],
    has: (r) => (r.sources || []).includes("itc"),
  },
  {
    src: "eot", label: "EOT",
    cols: [{ key: "unit", label: "Unit" }, { key: "bp", label: "Brake pipe", num: true }, { key: "doppler", label: "Doppler", num: true }],
    has: (r) => (r.sources || []).includes("eot"),
  },
  { src: "hot", label: "HOT", cols: [{ key: "hot", label: "Head end" }], has: (r) => (r.sources || []).includes("hot") },
  { src: "dpu", label: "DPU", cols: [{ key: "dpu", label: "Power" }], has: (r) => r.dpu != null || (r.sources || []).includes("dpu") },
];

/** Active records (from /api/trains/active) by id: their state only (the list ignores `hidden`). */
export const activeStates = (resp) => new Map((resp?.trains || []).map((t) => [t.id, t.state || "heard"]));

/**
 * The column groups shown, and the sources left out. `rows` are the page's records, `active`
 * the Map of active ids.
 */
export function columns(src, rows, active = new Map()) {
  const shown = [], hidden = [];
  for (const g of GROUPS) {
    const live = src.isLive(g.src);
    const recorded = rows.some((r) => !active.has(r.id) && g.has(r));
    if (live || recorded) shown.push({ ...g, live });
    else hidden.push(g.src);
  }
  return { groups: shown, hidden };
}

const why = (code, fallback) => noneMark(code || fallback);

/** Rising mileposts along the train's way (for the ◀ ▶ arrow), from its waysides in time order. */
export function risingMileposts(r) {
  const w = (r.waysides || []).filter((x) => x.milepost != null && x.head_ms != null).sort((a, b) => a.head_ms - b.head_ms);
  if (w.length < 2) return null;
  const d = w.at(-1).milepost - w[0].milepost;
  return d === 0 ? null : d > 0;
}

/** "▶ North", with ≠ when the sources disagree. */
export function dirCell(r) {
  const d = r.direction;
  if (!d?.value) return why(r.none?.direction, r.waysides ? "not_measured" : null);
  const rising = risingMileposts(r);
  const arrow = rising == null ? "" : rising ? "▶ " : "◀ ";
  const name = d.value.charAt(0).toUpperCase() + d.value.slice(1);
  const tip = d.disagree ? "the direction sources disagree (listed on the train page)" : "";
  return `<span class="dir">${arrow}${esc(name)}</span>${d.disagree ? disagreeBadge("", tip) : ""}`;
}

export function locosCell(r) {
  const l = locosInOrder(r);
  if (!l.length) return why(r.none?.locos, r.waysides ? "no_handover_near_head" : "not_heard");
  const lead = l[0];
  const name = lead.confidence && lead.confidence !== "confirmed" ? fmtValue(roadHtml(lead), { source: "itc", ...lead }) : roadHtml(lead);
  const more = l.length > 1 ? ` <span class="more" title="${esc(l.slice(1).map((x) => (x.number ? `${String(x.railroad || "").toUpperCase()} ${x.number}` : `radio ${x.radio_id}`)).join(", "))}">+${l.length - 1}</span>` : "";
  return `${name}${more}`;
}

export function speedCell(r) {
  const w = r.speeds?.wayside;
  if (w?.mph == null) return why(r.none?.speed_wayside, r.waysides ? "not_measured" : null);
  const dop = r.speeds?.doppler?.mph;
  const dis = r.speeds?.compare?.disagree && dop != null;
  const html = fmtValue(`${num(w.mph, 0)} <span class="err">±${num(w.error_mph, 0)}</span>`, w);
  return dis ? html + disagreeBadge("", `Doppler ${Math.round(dop)} mph: more than 10 mph and 3σ apart`) : html;
}

export function lengthCell(r) {
  const b = r.length?.block;
  if (b?.miles == null) return why(r.none?.length, r.waysides ? "not_measured" : null);
  return fmtValue(`${num(b.miles, 1)} <span class="err">±${num(b.error_miles, 1)}</span>`, b);
}

/** EOT unit with its join: probable at the closest approach; "possible" while joined by presence only. */
export function unitCell(r) {
  if (r.unit_addr == null || !r.eot) return why(r.none?.eot, r.waysides ? "no_eot_presence_fits" : null);
  const early = r.eot.join === "presence_overlap";
  const conf = ["probable", "possible"].includes(r.eot.confidence) ? r.eot.confidence : "confirmed";
  const note = early
    ? `joined while the train approached (EOT heard ${fmtTime(r.eot.start_ms, { seconds: false })}–${fmtTime(r.eot.end_ms, { seconds: false })}); not confirmed by its closest approach yet`
    : r.eot.join === "closest_approach" ? "joined by its closest approach after the head" : "";
  let html = fmtValue(esc(r.unit_addr), { confidence: conf, source: "eot", note });
  if (early && conf === "possible") html += ` <span class="tag possible" title="${esc(note)}">possible</span>`;
  if (r.class === "idle") html += ` <span class="sub">idle · parked train?</span>`;
  if (r.class === "polling") html += ` <span class="sub">not heard · HOT polls it</span>`;
  return html;
}

export function bpCell(r) {
  if (!r.eot || (r.min_pressure == null && r.max_pressure == null)) return why(r.none?.brake_pipe, r.eot ? "no_eot_frames" : null);
  const a = r.min_pressure, b = r.max_pressure;
  return a === b || a == null || b == null ? `${a ?? b}` : `${a}–${b}`;
}

export function dopplerCell(r) {
  const d = r.speeds?.doppler?.mph;
  if (d == null) return why(r.none?.doppler, r.eot ? r.speed?.none : null);
  return fmtValue(num(d, 0), r.speeds.doppler);
}

export function hotCell(r) {
  if (r.eot && r.hot_frames > 0) return `polls ${esc(r.unit_addr)}`;
  return why(r.none?.hot, r.eot ? "no_hot_command" : null);
}

export function dpuCell(r) {
  const d = r.dpu;
  if (!d) return why(r.none?.dpu, null);
  const remotes = (d.units || []).filter((u) => u.role === "remote").length;
  const text = remotes ? `${remotes} remote${remotes > 1 ? "s" : ""}` : "heard";
  return fmtValue(esc(text), d);
}

const CELLS = { direction: dirCell, locos: locosCell, speed: speedCell, length: lengthCell, unit: unitCell, bp: bpCell, doppler: dopplerCell, hot: hotCell, dpu: dpuCell };
const LABELS = { direction: "direction", locos: "locomotives", speed: "speed", length: "length", unit: "EOT", bp: "BP", doppler: "Doppler", hot: "HOT", dpu: "DPU" };

/** What the first column's time is: the head at the station, the EOT's closest approach, or the first evidence. */
export function anchorWhat(r) {
  if (r.at_station?.head_ms != null) return "head";
  if (r.eot?.closest?.ms != null && r.anchor_ms === r.eot.closest.ms) return "eot";
  return "first";
}

const trainLink = (r) => `#/train/${r.id}${r.anchor_ms != null ? `?t=${r.anchor_ms}` : ""}`;

/** First column: time at the station with a "now" / "soon" badge for an active record, or "not at station". */
export function firstCell(r, state) {
  const what = anchorWhat(r);
  const t = `<a href="${trainLink(r)}"><b>${fmtTime(r.anchor_ms, { seconds: false })}</b></a>`;
  const badge = state === "approaching" ? ` <span class="state approaching">soon</span>`
    : state === "passing" || state === "leaving" ? ` <span class="state passing">now</span>`
      : state ? ` <span class="state heard">now</span>` : "";
  if (what === "head") return t + badge;
  const label = r.class === "train" && r.waysides ? withStation("not at station") : what === "eot" ? "EOT closest" : "first heard";
  return `${t} <span class="muted sub">${label}</span>${badge}`;
}

/**
 * One table row. `groups` from `columns()`; `state` the active state of this record or null.
 * In an active row the cells of a decoder that is not live are empty (the strict rule).
 */
export function rowHtml(r, groups, src, state = null) {
  const cells = [`<td class="c1">${firstCell(r, state)}</td>`];
  for (const g of groups) {
    for (const c of g.cols) {
      const cls = c.num ? ` class="num"` : "";
      if (state && !g.live) {
        cells.push(`<td${cls} data-l="${LABELS[c.key]}" title="${esc(g.src.toUpperCase())} not live now"></td>`);
        continue;
      }
      cells.push(`<td${cls} data-l="${LABELS[c.key]}">${CELLS[c.key](r)}</td>`);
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
export function tableHtml(rows, src, active = new Map(), now = Date.now()) {
  const { groups } = columns(src, rows, active);
  const ncol = 1 + groups.reduce((n, g) => n + g.cols.length, 0);
  const grp = `<tr class="grp hide-n"><th>Passage</th>${groups.map((g) => `<th colspan="${g.cols.length}" class="g-${g.src}">${srcChip(g.src, g.live)} ${esc(g.label.replace(/^[A-Z]+( · )?/, ""))}</th>`).join("")}</tr>`;
  const head = `<tr><th>${esc(withStation("At station"))}</th>${groups.flatMap((g) => g.cols.map((c) => `<th class="g-${g.src}${c.num ? " num" : ""}">${esc(c.label)}</th>`)).join("")}</tr>`;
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
    .map((c) => `<button class="chip${s.classes.includes(c.key) ? " on" : ""}" data-class="${c.key}" aria-pressed="${s.classes.includes(c.key)}">${esc(c.label)} <b>${counts[c.key] ?? 0}</b>${c.needs && c.key === "polling" ? ` ${srcChip("hot", src.isLive("hot"))}` : ""}</button>`)
    .join("");
}

/** Footer line: "8 of 31 records · 3 with ambiguous joins (listed on each train)". */
export function footerText(resp, shown) {
  const total = resp?.total ?? shown;
  let t = `${shown} of ${total} record${total === 1 ? "" : "s"}`;
  if (resp?.ambiguous) t += ` · ambiguous joins: ${resp.ambiguous} record${resp.ambiguous === 1 ? "" : "s"} list a part that fits more than one train (listed on each train)`;
  return t;
}

/** Page buttons: 1 2 3 ... */
export function pagerHtml(s, total) {
  const n = Math.max(1, Math.ceil((total || 0) / PAGE_SIZE));
  if (n <= 1) return "";
  return `<span class="seg pager">${Array.from({ length: n }, (_, i) => `<button data-page="${i + 1}"${i + 1 === s.page ? ` class="on"` : ""}>${i + 1}</button>`).join("")}</span>`;
}
