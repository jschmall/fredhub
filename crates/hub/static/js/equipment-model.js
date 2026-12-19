// Equipment (#/equipment): locomotives, EOT units, their binding history and their day as one
// timeline (docs/ui-design.md, "Equipment"). Pure: no DOM, no fetch; tested with node
// (js-tests/equipment.test.mjs).
//
// Data: /api/itc/locos (A9: one row per radio -> road number binding, with `now`,
// `serving_base`, `trains`; `without_number`), /api/itc/locos/{radio} (visits with their link to
// a train: `joined`, `fragment`, `fits`, or none), /api/units and /api/units/{addr} (A10).
//
// The hide rule on this page: every list is history, so a tab stays while its decoder is down
// (its chip dashed, "not live now"); what is "now" follows the live decoders strictly (the
// "now" badge and the open visit need ITC live). The HOT polling column of the EOT list is a
// group of its own: shown while HOT is live, or while a listed unit recorded polling (chip
// dashed), else left out. DPU units are not listed (addresses not shown to be stable per unit).

import { esc, fmtTime, fmtDate, dayKey, ago, srcChip, num } from "./fmt.js";
import { roadHtml } from "./live-model.js";
import { dayLabel } from "./trains-model.js";

const H = 3_600_000;

/** Tabs: key, label, decoder. */
export const TABS = [
  { key: "locos", label: "Locomotives", src: "itc" },
  { key: "eot", label: "EOT units", src: "eot" },
  { key: "dpu", label: "DPU units", src: "dpu" },
];

/** Locomotive filters (first = default). */
export const LOCO_FILTERS = [
  { key: "24h", label: "Heard 24 h" },
  { key: "all", label: "All" },
  { key: "imported", label: "Imported, not heard" },
];

export const UNIT_FILTERS = [
  { key: "24h", label: "Heard 24 h" },
  { key: "all", label: "All" },
];

/** Why there is no DPU units list (the decision of Session 12, ui-design.md A10). */
export const DPU_NOTE = [
  "DPU units are not listed yet. A list of units needs a DPU address that stays with one locomotive, and the data so far cannot show that:",
  "few DPU trains are heard a day, most addresses were heard once, and an address heard again was a lead in one train and a remote in another.",
  "Distributed power is shown with each train instead.",
];

/** What the page shows for these live decoders and rows: tabs, column groups, what is hidden. */
export function view(src, { units = [] } = {}) {
  const tabs = TABS.map((t) => ({ ...t, live: src.isLive(t.src) }));
  const polled = units.some((u) => (u.hot_frames || 0) > 0 || u.last_polling_ms != null);
  const hotLive = src.isLive("hot");
  const polling = hotLive || polled;
  const hidden = polling ? [] : ["hot"];
  return {
    tabs,
    nowBadges: src.isLive("itc"),
    polling: polling ? { live: hotLive } : null,
    hidden,
  };
}

const SOURCE_NAMES = { live: "live handshake", import: "import" };

/** "import,live" -> "live handshake · import agrees". */
export function numberFrom(source) {
  const s = String(source || "").split(",").filter(Boolean);
  if (!s.length) return null;
  if (s.includes("live") && s.includes("import")) return "live handshake · import agrees";
  return s.map((x) => SOURCE_NAMES[x] || x).join(" · ");
}

const lastHeard = (r) => Math.max(r.last_sighting_ms ?? 0, r.source?.includes("live") ? r.last_ms ?? 0 : 0) || null;

/**
 * One row per radio: its latest binding (number, railroad, source), how many bindings it had,
 * and the A9 fields; radios without a number last. Newest first by last heard.
 */
export function locoRows(resp) {
  const by = new Map();
  for (const b of resp?.locos || []) {
    const r = by.get(b.radio_id);
    if (!r) by.set(b.radio_id, { ...b, bindings: 1 });
    else {
      r.bindings += 1;
      if (b.last_ms > r.last_ms) Object.assign(r, { ...b, bindings: r.bindings });
    }
  }
  const rows = [...by.values()];
  for (const w of resp?.without_number || []) rows.push({ ...w, number: null, railroad: null, source: null, bindings: 0 });
  for (const r of rows) r.heard_ms = lastHeard(r);
  rows.sort((a, b) => (b.heard_ms ?? -1) - (a.heard_ms ?? -1) || String(a.radio_id).localeCompare(b.radio_id));
  return rows;
}

const norm = (s) => String(s || "").toLowerCase().replace(/\s+/g, "");

/** Filter rows: f (24h / all / imported), rr (railroad), q (number, "XR 4417" or radio ID). */
export function filterLocos(rows, { f = "24h", rr = "", q = "" } = {}, now = Date.now()) {
  const qq = norm(q);
  return rows.filter((r) => {
    if (f === "24h" && !(r.heard_ms >= now - 24 * H)) return false;
    if (f === "imported" && !(String(r.source || "").includes("import") && !r.last_sighting_ms)) return false;
    if (rr && String(r.railroad || "").toLowerCase() !== rr.toLowerCase()) return false;
    if (!qq) return true;
    return [r.number, `${r.railroad || ""}${r.number || ""}`, r.radio_id].some((x) => x && norm(x).includes(qq));
  });
}

export const railroads = (rows) => [...new Set(rows.map((r) => r.railroad).filter(Boolean))].sort();

export function filterUnits(units, { f = "24h", q = "" } = {}, now = Date.now()) {
  const qq = String(q || "").trim();
  return units.filter((u) => (f !== "24h" || u.last_ms >= now - 24 * H) && (!qq || String(u.unit_addr).includes(qq)));
}

/** Direction arrow of a train by the line's direction names. */
export function arrow(dir, names = { rising: "north", falling: "south" }) {
  if (!dir) return "";
  if (dir === names.rising) return "▶";
  if (dir === names.falling) return "◀";
  return "";
}

const roadOf = (r) => roadHtml({ radio_id: r.radio_id, number: r.number, railroad: r.railroad }, "mid");

/** "14:32 · base 48ff12" (the base only while it was serving at the last sighting). */
export function lastCell(r, now = Date.now()) {
  if (!r.heard_ms) return `<span class="none">not heard</span>`;
  const t = dayKey(r.heard_ms) === dayKey(now) ? fmtTime(r.heard_ms, { seconds: false }) : `${fmtDate(r.heard_ms)} ${fmtTime(r.heard_ms, { seconds: false })}`;
  return `${esc(t)}${r.serving_base?.base_id ? ` · base <span class="mono">${esc(r.serving_base.base_id)}</span>` : ""}`;
}

/** The "now" badge of a locomotive: on an active train, or heard now on none. */
export function nowBadge(r, v) {
  if (!v.nowBadges || !r.now) return "";
  return r.now.train
    ? ` <span class="state passing" title="on train ${esc(r.now.train.id)} now">now</span>`
    : ` <span class="live-dot" title="heard now, on no train">●</span>`;
}

export function locoTableHtml(rows, v, sel = null, now = Date.now()) {
  if (!rows.length) return `<div class="body"><p class="muted">No locomotive matches.</p></div>`;
  const tr = (r) => `<tr class="row${r.radio_id === sel ? " sel" : ""}" data-radio="${esc(r.radio_id)}">`
    + `<td class="c1">${r.number ? roadOf(r) : `<span class="none">no number yet</span>`}${nowBadge(r, v)}</td>`
    + `<td class="mono" data-l="radio">${esc(r.radio_id)}</td>`
    + `<td data-l="last">${lastCell(r, now)}</td>`
    + `<td class="num" data-l="visits">${r.visits ?? 0}</td>`
    + `<td class="num" data-l="trains">${r.trains ?? 0}${r.fits_notes ? ` <span class="cf possible" title="the model noted this radio fits several trains (not joined)">fits ${r.fits_notes}</span>` : ""}</td>`
    + `<td data-l="from">${numberFrom(r.source) ? esc(numberFrom(r.source)) : `<span class="none">—</span>`}</td></tr>`;
  return `<div class="scroll eq-list"><table class="cards"><thead><tr><th>Road number</th><th>Radio</th><th>Last heard</th><th class="num">Visits</th><th class="num">Trains</th><th>Number from</th></tr></thead><tbody>${rows.map(tr).join("")}</tbody></table></div>`;
}

export function unitTableHtml(units, v, sel = null, now = Date.now()) {
  if (!units.length) return `<div class="body"><p class="muted">No EOT unit matches.</p></div>`;
  const pol = v.polling;
  const bp = (u) => (u.min_pressure == null ? `<span class="none">—</span>` : u.min_pressure === u.max_pressure ? `${u.max_pressure} psi` : `${u.min_pressure}–${u.max_pressure} psi`);
  const poll = (u) => (u.last_polling_ms != null ? `${esc(ago(u.last_polling_ms, now))} <span class="muted">· ${u.hot_frames} cmd</span>` : `<span class="none">—</span>`);
  const tr = (u) => `<tr class="row${String(u.unit_addr) === String(sel) ? " sel" : ""}" data-unit="${esc(u.unit_addr)}">`
    + `<td class="c1"><span class="road mid"><span class="rr">EOT</span>${esc(u.unit_addr)}</span></td>`
    + `<td data-l="last">${esc(ago(u.last_ms, now))}</td>`
    + `<td class="num" data-l="trains">${u.trains ?? 0}</td>`
    + (pol ? `<td data-l="polling">${poll(u)}</td>` : "")
    + `<td class="num" data-l="brake pipe">${bp(u)}</td></tr>`;
  const head = `<th>Unit</th><th>Last heard</th><th class="num">Trains</th>${pol ? `<th>Polled by HOT ${srcChip("hot", pol.live)}</th>` : ""}<th class="num">Brake pipe</th>`;
  return `<div class="scroll eq-list"><table class="cards"><thead><tr>${head}</tr></thead><tbody>${units.map(tr).join("")}</tbody></table></div>`;
}

export function tabsHtml(v, active, counts = {}) {
  return `<nav class="tabs">${v.tabs.map((t) => `<a href="#/equipment/${t.key}"${t.key === active ? ` class="on"` : ""}>${esc(t.label)}`
    + `${counts[t.key] != null ? `<span class="n">${counts[t.key]}</span>` : ""} ${srcChip(t.src, t.live)}${t.live ? "" : ` <span class="muted" style="font-size:11px">not live now</span>`}</a>`).join("")}</nav>`;
}

// ---------------------------------------------------------------- binding history

const day = (ms) => (ms == null ? "?" : fmtDate(ms));
const rrNum = (b) => `${String(b.railroad || "").toUpperCase()} ${b.number}`;

/**
 * The radio's bindings over time, newest first, and the same numbers on other radios (numbers
 * are reused, radios swapped): [{ text, ms }].
 */
export function bindingHistory(d) {
  const out = [];
  const bs = [...(d?.bindings || [])].sort((a, b) => a.first_ms - b.first_ms);
  bs.forEach((b, i) => {
    const from = numberFrom(b.source);
    const tail = from ? ` (${from})` : "";
    out.push(i === bs.length - 1
      ? { ms: b.first_ms, text: `this radio is ${rrNum(b)} since ${day(b.first_ms)}${tail}` }
      : { ms: b.first_ms, text: `this radio was ${rrNum(b)} from ${day(b.first_ms)} to ${day(b.last_ms)}${tail}` });
  });
  for (const h of d?.number_history || []) {
    out.push({ ms: h.first_ms, text: `${rrNum(h)} was on radio ${h.radio_id} from ${day(h.first_ms)} to ${day(h.last_ms)} (${numberFrom(h.source) || h.source})` });
  }
  out.sort((a, b) => b.ms - a.ms);
  if (!bs.length) out.push({ ms: null, text: "no road number heard or imported for this radio yet" });
  else if (out.length === 1) out.push({ ms: null, text: "before: not heard with another number, and the number on no other radio" });
  return out;
}

// ---------------------------------------------------------------- the day as one timeline

/**
 * The radio's visits as one timeline, newest first: one item per train (its joined visit and
 * the visits that are fragments of the same presence), one per run of visits that "fit N
 * trains" (a unit near all day: shown once, not as N trains), and one per run of visits on no
 * train at the same bases.
 * Items: { kind: "train" | "fits" | "visit", start_ms, end_ms, visits, train?, n?, records? }.
 */
const chain = (v) => (v.bases || []).map((b) => b.base_id).join(">");

export function timeline(d) {
  const vs = [...(d?.visits || [])].sort((a, b) => a.start_ms - b.start_ms);
  const items = [];
  const byTrain = new Map();
  let fits = null;
  for (const v of vs) {
    if ((v.link === "joined" || v.link === "fragment") && v.train) {
      fits = null;
      let it = byTrain.get(v.train.id);
      if (!it) {
        it = { kind: "train", train: v.train, visits: [], start_ms: v.start_ms, end_ms: v.end_ms };
        byTrain.set(v.train.id, it);
        items.push(it);
      }
      it.visits.push(v);
      it.start_ms = Math.min(it.start_ms, v.start_ms);
      it.end_ms = Math.max(it.end_ms, v.end_ms);
    } else if (v.link === "fits") {
      if (!fits) {
        fits = { kind: "fits", n: 0, records: [], visits: [], start_ms: v.start_ms, end_ms: v.end_ms };
        items.push(fits);
      }
      fits.visits.push(v);
      fits.n = Math.max(fits.n, v.fits?.n || 0);
      for (const r of v.fits?.records || []) if (!fits.records.some((x) => x.id === r.id)) fits.records.push(r);
      fits.end_ms = Math.max(fits.end_ms, v.end_ms);
    } else {
      fits = null;
      // a run of visits on no train at the same bases: one item ("9 visits")
      const last = items.at(-1);
      if (last?.kind === "visit" && chain(last.visits[0]) === chain(v)) {
        last.visits.push(v);
        last.end_ms = Math.max(last.end_ms, v.end_ms);
      } else items.push({ kind: "visit", visits: [v], start_ms: v.start_ms, end_ms: v.end_ms });
    }
  }
  return items.sort((a, b) => b.start_ms - a.start_ms);
}

/** Timeline items by day of their start, newest day first: [{ key, label, items }]. */
export function byDay(items, now = Date.now()) {
  const out = [];
  for (const it of items) {
    const k = dayKey(it.start_ms);
    if (!out.length || out.at(-1).key !== k) out.push({ key: k, label: dayLabel(it.start_ms, now), items: [] });
    out.at(-1).items.push(it);
  }
  return out;
}

/** The base handover of a visit as a chain of base chips. */
export const handHtml = (v) => `<div class="hand">${(v.bases || []).map((b) => `<b class="mono">${esc(b.base_id)}</b>`).join("→") || `<span class="none">no base</span>`}</div>`;

const span = (a, b, now) => {
  const t = (ms) => fmtTime(ms, { seconds: false });
  return `${t(a)}–${b != null && now - b < 10 * 60_000 ? "now" : t(b)}`;
};

/** One timeline item as a table row. */
export function itemHtml(it, { names, now = Date.now(), itcLive = true } = {}) {
  const when = span(it.start_ms, it.end_ms, itcLive ? now : Infinity);
  if (it.kind === "train") {
    const j = it.visits.filter((v) => v.link === "joined");
    const fr = it.visits.filter((v) => v.link === "fragment");
    const lead = j[0] || it.visits[0];
    const t = it.train;
    const a = arrow(t.direction, names);
    const more = fr.length ? `<div class="muted" style="font-size:12px">+ ${fr.length} more visit${fr.length > 1 ? "s" : ""} of this presence (no handover): ${fr.map((v) => span(v.start_ms, v.end_ms, Infinity)).join(", ")}</div>` : "";
    return `<tr><td>${esc(when)}</td><td>${handHtml(lead)}${more}</td><td><a href="#/train/${esc(t.id)}?t=${esc(t.anchor_ms)}">train ${a ? `${a} ` : ""}${esc(fmtTime(t.anchor_ms, { seconds: false }))}</a>${j.length ? "" : ` <span class="cf possible" title="by radio and time: this radio is joined to the train, this visit is not">by time</span>`}</td></tr>`;
  }
  if (it.kind === "fits") {
    const list = it.records.map((r) => `<a href="#/train/${esc(r.id)}?t=${esc(r.anchor_ms)}">${esc(fmtTime(r.anchor_ms, { seconds: false }))}</a>`).join(", ");
    return `<tr><td>${esc(when)}</td><td>${handHtml(it.visits[0])}${it.visits.length > 1 ? `<div class="muted" style="font-size:12px">${it.visits.length} visits</div>` : ""}</td>`
      + `<td><span class="cf possible">fits ${it.n} trains</span> <span class="muted">not joined: near all day (a local or yard unit?)</span><details><summary class="muted">the trains</summary>${list}</details></td></tr>`;
  }
  const v = it.visits[0];
  const n = it.visits.length;
  return `<tr><td>${esc(when)}</td><td>${handHtml(v)}${n > 1 ? `<div class="muted" style="font-size:12px">${n} visits</div>` : ""}</td><td class="muted">not on a train</td></tr>`;
}

/** The locomotive detail: facts, binding history, the timeline by day. */
export function locoDetailHtml(d, v, { names, now = Date.now(), page = false } = {}) {
  const b = [...(d.bindings || [])].sort((x, y) => y.first_ms - x.first_ms)[0];
  const title = b ? roadHtml({ radio_id: d.radio_id, number: b.number, railroad: b.railroad }, "mid") : `<span class="none">no number yet</span>`;
  const hist = bindingHistory(d).map((h) => `<div>${esc(h.text)}</div>`).join("");
  const nowLine = v.nowBadges && d.now
    ? `<dt>Now</dt><dd>${d.now.train ? `on <a href="#/train/${esc(d.now.train.id)}">train ${esc(arrow(d.now.train.direction, names))} ${esc(fmtTime(d.now.train.anchor_ms, { seconds: false }))}</a>` : "heard, on no train"}${d.now.base_id ? ` · base <span class="mono">${esc(d.now.base_id)}</span>` : ""}</dd>`
    : "";
  const days = byDay(timeline(d), now);
  const tl = days.length
    ? days.map((g) => `<tr class="day"><td colspan="3">${esc(g.label)}</td></tr>${g.items.map((it) => itemHtml(it, { names, now, itcLive: v.nowBadges })).join("")}`).join("")
    : `<tr><td class="muted">No visits kept.</td></tr>`;
  const summary = `${(d.trains || []).length} train${(d.trains || []).length === 1 ? "" : "s"}${d.fits ? ` · fits ${d.fits.n} trains on ${d.fits.records} records (not joined)` : ""}`;
  return `<section class="card loco-detail">
    <header>${page ? `<a class="btn" href="#/equipment/locos">←</a> ` : ""}${title} <span class="right mono">radio ${esc(d.radio_id)}</span></header>
    <div class="body stack" style="gap:12px">
      <dl class="kv"><dt>Railroad</dt><dd>${b ? `${esc(String(b.railroad).toUpperCase())} <span class="muted">(from the address ${esc(b.address)})</span>` : `<span class="none">—</span>`}</dd>
        <dt>Number from</dt><dd>${b ? esc(numberFrom(b.source) || "—") : `<span class="none">—</span>`}</dd>
        ${nowLine}
        <dt>Radio bindings</dt><dd>${hist}</dd>
        <dt>First heard</dt><dd>${d.first_ms != null ? esc(`${fmtDate(d.first_ms)} ${fmtTime(d.first_ms, { seconds: false })}`) : "—"}</dd>
        <dt>Packets</dt><dd>${num(d.packets ?? 0, 0)} · sightings ${num(d.sightings_total ?? 0, 0)}</dd>
        <dt>Trains</dt><dd>${esc(summary)}</dd></dl>
      <div>
        <div class="muted" style="font-size:12px;margin-bottom:6px">Visits by day (base handover). Visits of one presence that did not hand over are shown with the train the radio joined.</div>
        <table class="timeline"><tbody>${tl}</tbody></table>
      </div>
      <div class="muted" style="font-size:12px">Road numbers are reused over the years: a lookup elsewhere must use the number and the date.</div>
    </div></section>`;
}

/** The EOT unit detail: facts, its trains (links to the Train page), its passes. */
export function unitDetailHtml(u, d, v, { names, now = Date.now(), page = false } = {}) {
  const trains = (d?.trains || []).filter((t) => t.class === "train");
  const other = (d?.trains || []).filter((t) => t.class !== "train");
  const rec = (t) => `<tr><td>${esc(`${fmtDate(t.anchor_ms)} ${fmtTime(t.anchor_ms, { seconds: false })}`)}</td><td>${esc(arrow(t.direction, names))} ${esc(t.direction || "")}</td><td><a href="#/train/${esc(t.id)}?t=${esc(t.anchor_ms)}">${t.class === "train" ? "train" : esc(t.class.replace("_", " "))} ${esc(t.id)}</a></td></tr>`;
  const passes = (d?.passes || []).slice(0, 20).map((p) => `<tr><td>${esc(`${fmtDate(p.start_ms)} ${fmtTime(p.start_ms, { seconds: false })}`)}</td><td class="num">${p.frames}${p.hot_frames ? ` <span class="muted">+${p.hot_frames} HOT</span>` : ""}</td><td class="num">${p.min_pressure == null ? "—" : `${p.min_pressure}–${p.max_pressure} psi`}</td><td><a href="#/raw/eot?pass=${esc(p.id)}">frames</a></td></tr>`).join("");
  const poll = v.polling && (d?.last_polling_ms != null || v.polling.live)
    ? `<dt>Polled by HOT ${srcChip("hot", v.polling.live)}</dt><dd>${d?.last_polling_ms != null ? `${esc(ago(d.last_polling_ms, now))} · ${d.hot_frames} commands` : `<span class="none">—</span> <span class="muted">no HOT command to this unit kept</span>`}</dd>`
    : "";
  return `<section class="card unit-detail">
    <header>${page ? `<a class="btn" href="#/equipment/eot">←</a> ` : ""}<span class="road mid"><span class="rr">EOT</span>${esc(u?.unit_addr ?? d?.unit_addr)}</span> <span class="right"><a href="#/eot/${esc(d?.unit_addr)}?view=old">old page</a></span></header>
    <div class="body stack" style="gap:12px">
      <dl class="kv">${u ? `<dt>First heard</dt><dd>${esc(`${fmtDate(u.first_ms)} ${fmtTime(u.first_ms, { seconds: false })}`)}</dd><dt>Last heard</dt><dd>${esc(ago(u.last_ms, now))}</dd>
        <dt>Passes</dt><dd>${u.passes} · ${num(u.frames, 0)} frames</dd><dt>Brake pipe</dt><dd>${u.min_pressure == null ? "—" : `${u.min_pressure}–${u.max_pressure} psi`}</dd>` : ""}
        ${poll}<dt>Trains</dt><dd>${trains.length}${other.length ? ` <span class="muted">· ${other.length} other record${other.length > 1 ? "s" : ""} (idle, polling)</span>` : ""}</dd></dl>
      ${d?.trains?.length ? `<div><div class="muted" style="font-size:12px;margin-bottom:6px">Train records</div><table><tbody>${d.trains.map(rec).join("")}</tbody></table></div>` : ""}
      ${passes ? `<div><div class="muted" style="font-size:12px;margin-bottom:6px">Latest passes</div><table><tbody>${passes}</tbody></table></div>` : ""}
    </div></section>`;
}
