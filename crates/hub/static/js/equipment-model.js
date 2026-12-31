// Equipment (#/equipment): locomotives, EOT units, their binding history and their day as one
// timeline (docs/technical/web-ui.md, "Equipment"). Pure: no DOM, no fetch; tested with node
// (js-tests/equipment.test.mjs).
//
// Data: /api/itc/locos (A9: one row per radio -> road number binding, with `now`,
// `serving_base`, `trains`; `without_number`), /api/itc/locos/{radio} (visits with their link to
// a train: `joined`, `fragment`, `fits`, or none), /api/units and /api/units/{addr} (A10).
//
// The hide rule on this page: every list is history, so a tab stays while its decoder is down
// with a note; what is "now" follows the live decoders strictly (the
// "On a train now" badge and the open visit need ITC live). The front device messages of a rear
// device are shown while HOT is live, or while a listed unit recorded some, else left out. DPU units are not listed (addresses not shown to be stable per unit).

import { esc, fmtHm, fmtDate, dayKey, ago, num, tip } from "./fmt.js";
import { bound, count } from "./words.js";
import { directionHtml, roadHtml } from "./live-model.js";
import { dayLabel } from "./trains-model.js";

const H = 3_600_000;

/** Tabs: key, label, decoder. */
export const TABS = [
  { key: "locos", label: "Locomotives", src: "itc" },
  { key: "eot", label: "Rear devices", src: "eot" },
  { key: "dpu", label: "Remote locomotives", src: "dpu" },
];

/** Locomotive filters (first = default). */
export const LOCO_FILTERS = [
  { key: "24h", label: "Last 24 hours" },
  { key: "all", label: "All" },
  { key: "imported", label: "Never heard" },
];

export const UNIT_FILTERS = [
  { key: "24h", label: "Last 24 hours" },
  { key: "all", label: "All" },
];

/** Why there is no list of remote locomotives (the decision of Session 12, docs/archive/ui-design.md A10). */
export const DPU_NOTE = [
  "fredhub cannot make a list of remote locomotives. Their radio address does not stay with one locomotive.",
  "See the details of each train.",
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

const SOURCE_NAMES = { live: "Heard by radio", import: "From a list" };

/** Where the number comes from: "import,live" -> "Heard by radio; the list agrees". */
export function numberFrom(source) {
  const s = String(source || "").split(",").filter(Boolean);
  if (!s.length) return null;
  if (s.includes("live") && s.includes("import")) return "Heard by radio; the list agrees";
  return s.map((x) => SOURCE_NAMES[x] || x).join(", ");
}

const lastHeard = (r) => Math.max(r.last_sighting_ms ?? 0, r.source?.includes("live") ? r.last_ms ?? 0 : 0) || null;

/**
 * The numbers that a radio has now, the first one first. More than one when it gives them at the
 * same time: their times overlap, and none is 12 hours older than the newest. The order is that of
 * the hub (`binding_in` in itc.rs), so each page shows the same number first.
 */
export function numbersNow(bindings) {
  const bs = [...(bindings || [])].sort((a, b) => a.first_ms - b.first_ms);
  if (!bs.length) return [];
  const same = (a, b) => a.railroad === b.railroad && a.number === b.number;
  const at = bs.reduce((a, b) => (b.last_ms >= a.last_ms ? b : a));
  return bs.filter((b, i) => b === at || (b.last_ms > at.first_ms && b.first_ms < at.last_ms && b.last_ms >= at.last_ms - 12 * H
    && !bs.some((x, j) => j > i && same(x, b))));
}

/**
 * One row per radio: its number now (number, railroad, source), the other numbers that it gives
 * at the same time (`also`), how many bindings it had, and the A9 fields; radios without a number last. Newest first by last heard.
 */
export function locoRows(resp) {
  const by = new Map();
  for (const b of resp?.locos || []) {
    if (by.has(b.radio_id)) by.get(b.radio_id).push(b);
    else by.set(b.radio_id, [b]);
  }
  const rows = [...by.values()].map((bs) => {
    const [b, ...also] = numbersNow(bs);
    return { ...b, last_ms: Math.max(...bs.map((x) => x.last_ms)), also, bindings: bs.length };
  });
  for (const w of resp?.without_number || []) rows.push({ ...w, number: null, railroad: null, source: null, bindings: 0 });
  for (const r of rows) r.heard_ms = lastHeard(r);
  rows.sort((a, b) => (b.heard_ms ?? -1) - (a.heard_ms ?? -1) || String(a.radio_id).localeCompare(b.radio_id));
  return rows;
}

const norm = (s) => String(s || "").toLowerCase().replace(/\s+/g, "");

/** The number of a row: the one that a message gave, else the inferred one. */
const roadNow = (r) => (r.number ? r : r.inferred || r);

/** Filter rows: f (24h / all / imported), rr (railroad), q (number, "XR 4417" or radio ID). */
export function filterLocos(rows, { f = "24h", rr = "", q = "" } = {}, now = Date.now()) {
  const qq = norm(q);
  return rows.filter((r) => {
    if (f === "24h" && !(r.heard_ms >= now - 24 * H)) return false;
    if (f === "imported" && !(String(r.source || "").includes("import") && !r.last_sighting_ms)) return false;
    if (rr && String(roadNow(r).railroad || "").toLowerCase() !== rr.toLowerCase()) return false;
    if (!qq) return true;
    const n = roadNow(r);
    return [n, ...(r.also || [])].flatMap((x) => [x.number, `${x.railroad || ""}${x.number || ""}`]).concat(r.radio_id).some((x) => x && norm(x).includes(qq));
  });
}

export const railroads = (rows) => [...new Set(rows.map((r) => roadNow(r).railroad).filter(Boolean))].sort();

export function filterUnits(units, { f = "24h", q = "" } = {}, now = Date.now()) {
  const qq = String(q || "").trim();
  return units.filter((u) => (f !== "24h" || u.last_ms >= now - 24 * H) && (!qq || String(u.unit_addr).includes(qq)));
}

const SAME_ID = "Possibly two locomotives have the same radio ID.";
const alsoHtml = (also) => (also?.length ? ` <span class="muted"${tip(`This radio gives more than one number at the same time. ${SAME_ID}`)}>also ${also.map((b) => esc(rrNum(b))).join(", ")}</span>` : "");
const roadOf = (r) => roadHtml({ radio_id: r.radio_id, number: r.number, railroad: r.railroad, inferred: r.inferred }, "mid") + alsoHtml(r.also);

/** "2:32 PM", with the date when it is not today. */
export function lastCell(r, now = Date.now()) {
  if (!r.heard_ms) return `<span class="none">Never heard</span>`;
  return `${dayKey(r.heard_ms) === dayKey(now) ? "" : `${fmtDate(r.heard_ms)}, `}${fmtHm(r.heard_ms)}`;
}

/** The badge of a locomotive that fredhub hears now: on an active train, or on none. */
export function nowBadge(r, v) {
  if (!v.nowBadges || !r.now) return "";
  return r.now.train ? ` <span class="state passing">On a train now</span>` : ` <span class="state heard">Heard now</span>`;
}

export function locoTableHtml(rows, v, sel = null, now = Date.now()) {
  const fits = (n) => (n ? ` <span class="muted"${tip("The time of this locomotive agrees with more than one train.", { word: "match" })}>possible on ${n} more</span>` : "");
  const tr = (r) => `<tr class="row${r.radio_id === sel ? " sel" : ""}" data-radio="${esc(r.radio_id)}">`
    + `<td class="c1">${r.number || r.inferred ? roadOf(r) : `<span class="muted">Number unknown (radio <span class="mono">${esc(r.radio_id)}</span>)</span>`}${nowBadge(r, v)}</td>`
    + `<td data-l="Last heard">${lastCell(r, now)}</td>`
    + `<td data-l="Trains">${r.trains ?? 0}${fits(r.fits_notes)}</td></tr>`;
  return `<div class="scroll eq-list"><table class="cards"><thead><tr><th>Locomotive</th><th>Last heard</th><th>Trains</th></tr></thead><tbody>${rows.map(tr).join("")}</tbody></table></div>`;
}

export function unitTableHtml(units, v, sel = null, now = Date.now()) {
  const tr = (u) => `<tr class="row${String(u.unit_addr) === String(sel) ? " sel" : ""}" data-unit="${esc(u.unit_addr)}">`
    + `<td class="c1"><span class="road mid">${esc(u.unit_addr)}</span></td>`
    + `<td data-l="Last heard">${esc(ago(u.last_ms, now))}</td><td data-l="Trains">${u.trains ?? 0}</td></tr>`;
  return `<div class="scroll eq-list"><table class="cards"><thead><tr><th>Rear device</th><th>Last heard</th><th>Trains</th></tr></thead><tbody>${units.map(tr).join("")}</tbody></table></div>`;
}

const psi = (u) => (u.min_pressure == null ? "No data" : u.min_pressure === u.max_pressure ? `${u.max_pressure} psi` : `${u.min_pressure} to ${u.max_pressure} psi`);

export function tabsHtml(v, active, counts = {}) {
  return `<nav class="tabs">${v.tabs.map((t) => `<a href="#/equipment/${t.key}"${t.key === active ? ` class="on"` : ""}>${esc(t.label)}`
    + `${counts[t.key] != null ? `<span class="n">${counts[t.key]}</span>` : ""}</a>`).join("")}</nav>`
    + v.tabs.filter((t) => t.key === active && !t.live).map(() => `<p class="card-intro">This receiver does not report now. The list shows old data. <a href="#/decoders">See Receivers →</a></p>`).join("");
}

// ---------------------------------------------------------------- binding history

const day = (ms) => (ms == null ? "?" : fmtDate(ms));
/** As plain text: the caller escapes it. */
const rrNum = (b) => `${String(b.railroad || "").toUpperCase()} ${b.number}`;

/**
 * The radio's bindings over time, newest first, and the same numbers on other radios (numbers
 * are reused, radios swapped): [{ text, ms }]. `text` is plain text: the caller escapes it.
 */
export function bindingHistory(d) {
  const out = [];
  const bs = [...(d?.bindings || [])].sort((a, b) => a.first_ms - b.first_ms);
  const now = numbersNow(bs);
  bs.forEach((b) => {
    const from = numberFrom(b.source);
    const tail = from ? ` ${from}.` : "";
    out.push(now.includes(b)
      ? { ms: b.first_ms, text: `This radio has the number ${rrNum(b)} since ${day(b.first_ms)}.${tail}` }
      : { ms: b.first_ms, text: `This radio had the number ${rrNum(b)} from ${day(b.first_ms)} to ${day(b.last_ms)}.${tail}` });
  });
  for (const h of d?.number_history || []) {
    out.push({ ms: h.first_ms, text: `${rrNum(h)} was on radio ${h.radio_id} from ${day(h.first_ms)} to ${day(h.last_ms)}. ${numberFrom(h.source) || h.source}.` });
  }
  out.sort((a, b) => b.ms - a.ms);
  if (now.length > 1) {
    const all = now.map(rrNum);
    out.unshift({ ms: null, text: `This radio gives ${count(now.length, "number")} at the same time: ${all.slice(0, -1).join(", ")} and ${all.at(-1)}. ${SAME_ID}` });
  }
  if (!bs.length) out.push({ ms: null, text: "fredhub does not know the number of this locomotive." });
  else if (out.length === 1) out.push({ ms: null, text: "fredhub heard no other number for this radio." });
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

/** The radio towers of a visit, in order. */
export const handHtml = (v) => `<div class="hand">${(v.bases || []).map((b) => `<b class="mono">${esc(b.base_id)}</b>`).join(" ") || `<span class="none">No radio tower</span>`}</div>`;

const span = (a, b, now) => {
  return b != null && now - b < 10 * 60_000 ? `${fmtHm(a)} to now` : `${fmtHm(a)} to ${fmtHm(b)}`;
};
const small = (t) => `<div class="muted" style="font-size:12px">${t}</div>`;

/** One timeline item as a table row. */
export function itemHtml(it, { now = Date.now(), itcLive = true } = {}) {
  const when = span(it.start_ms, it.end_ms, itcLive ? now : Infinity);
  if (it.kind === "train") {
    const j = it.visits.filter((v) => v.link === "joined");
    const fr = it.visits.filter((v) => v.link === "fragment");
    const lead = j[0] || it.visits[0];
    const t = it.train;
    const more = fr.length ? small(`${count(fr.length, "more visit")} without a tower change: ${fr.map((v) => span(v.start_ms, v.end_ms, Infinity)).join(", ")}`) : "";
    return `<tr><td>${esc(when)}</td><td>${handHtml(lead)}${more}</td><td><a href="#/train/${esc(t.id)}?t=${esc(t.anchor_ms)}">${t.direction ? `${bound(t.direction)} train` : "Train"}, ${fmtHm(t.anchor_ms)}</a>${j.length ? "" : ` <span class="muted"${tip("fredhub matched this visit only by its time.", { word: "possible" })}>possible</span>`}</td></tr>`;
  }
  if (it.kind === "fits") {
    const list = it.records.map((r) => `<a href="#/train/${esc(r.id)}?t=${esc(r.anchor_ms)}">${fmtHm(r.anchor_ms)}</a>`).join(", ");
    return `<tr><td>${esc(when)}</td><td>${handHtml(it.visits[0])}${it.visits.length > 1 ? small(count(it.visits.length, "visit")) : ""}</td>`
      + `<td>Possible on ${count(it.n, "train")}. <span class="muted">It was near all day. It is possibly a local locomotive.</span><details><summary class="muted">These trains</summary>${list}</details></td></tr>`;
  }
  const v = it.visits[0];
  const n = it.visits.length;
  return `<tr><td>${esc(when)}</td><td>${handHtml(v)}${n > 1 ? small(count(n, "visit")) : ""}</td><td class="muted">No train matched</td></tr>`;
}

/** The locomotive detail: facts, its trains by day, and a fold with the radio data. */
export function locoDetailHtml(d, v, { now = Date.now(), page = false } = {}) {
  const [b, ...also] = numbersNow(d.bindings);
  const title = b ? roadHtml({ radio_id: d.radio_id, number: b.number, railroad: b.railroad }, "mid") + alsoHtml(also) : d.inferred ? roadHtml(d, "mid") : `<span class="muted">Number unknown</span>`;
  const hist = bindingHistory(d).map((h) => `<div>${esc(h.text)}</div>`).join("");
  const nowLine = v.nowBadges && d.now
    ? `<dt>Now</dt><dd>${d.now.train ? `On the <a href="#/train/${esc(d.now.train.id)}">${d.now.train.direction ? `${esc(d.now.train.direction)}bound ` : ""}train of ${fmtHm(d.now.train.anchor_ms)}</a>` : "Heard now, but not on a train"}</dd>`
    : "";
  const days = byDay(timeline(d), now);
  const tl = days.length
    ? days.map((g) => `<tr class="day"><td colspan="3">${esc(g.label)}</td></tr>${g.items.map((it) => itemHtml(it, { now, itcLive: v.nowBadges })).join("")}`).join("")
    : `<tr><td class="muted">No visits.</td></tr>`;
  return `<section class="card loco-detail">
    <header>${page ? `<a class="btn" href="#/equipment/locos" aria-label="Back to the list">←</a> ` : ""}${title}</header>
    <div class="body stack" style="gap:12px">
      <dl class="kv"><dt>Railroad</dt><dd>${b ? `<span${tip(`Radio address: ${b.address}.`)}>${esc(String(b.railroad).toUpperCase())}</span>` : esc(d.inferred ? String(d.inferred.railroad).toUpperCase() : "No data")}</dd>
        ${nowLine}
        <dt>First heard</dt><dd>${d.first_ms != null ? `${fmtDate(d.first_ms)}, ${fmtHm(d.first_ms)}` : "No data"}</dd>
        <dt>Trains</dt><dd>${count((d.trains || []).length, "train")}${d.fits ? `, possible on ${d.fits.n} more` : ""}</dd></dl>
      <details><summary>Technical details</summary><dl class="kv" style="margin-top:8px">
        <dt>Radio ID</dt><dd class="mono">${esc(d.radio_id)}</dd>
        ${d.now?.base_id && v.nowBadges ? `<dt>Radio tower now</dt><dd class="mono">${esc(d.now.base_id)}</dd>` : ""}
        <dt>Number source</dt><dd>${b ? esc(numberFrom(b.source) || "No data") : d.inferred ? "Estimated from the radio ID" : "No data"}</dd>
        <dt>Radio history</dt><dd>${hist}</dd>
        <dt>Messages</dt><dd>Messages that gave the locomotive number: ${num(d.packets ?? 0, 0)}. Messages that name this radio: ${num(d.sightings_total ?? 0, 0)}.</dd></dl></details>
      <div>
        <p class="muted" style="font-size:12.5px;margin:0 0 6px"><b>Visits by day.</b> A visit is a time when fredhub heard this locomotive without a long break. Each row shows the radio towers in order.</p>
        <table class="timeline"><tbody>${tl}</tbody></table>
      </div>
      <p class="muted" style="font-size:12px;margin:0">Railroads use a locomotive number again after some years. Use the number and the date in a search.</p>
    </div></section>`;
}

/** The rear device detail: facts, its trains (links to the train details), its visits. */
export function unitDetailHtml(u, d, v, { now = Date.now(), page = false } = {}) {
  const trains = (d?.trains || []).filter((t) => t.class === "train");
  const other = (d?.trains || []).filter((t) => t.class !== "train");
  const at = (ms) => `${fmtDate(ms)}, ${fmtHm(ms)}`;
  const kind = { idle: "Does not move", polling: "Front device only", dpu_only: "Remote locomotives only", locos_only: "Locomotives only" };
  const rec = (t) => `<tr><td><a href="#/train/${esc(t.id)}?t=${esc(t.anchor_ms)}">${at(t.anchor_ms)}</a></td><td>${t.class === "train" ? directionHtml({ direction: { value: t.direction } }) : `<span class="muted">${kind[t.class] || esc(t.class)}</span>`}</td></tr>`;
  const passes = (d?.passes || []).slice(0, 20).map((p) => `<tr><td>${at(p.start_ms)}</td><td>${count(p.frames, "message")}</td><td>${psi(p)}</td><td><a href="#/raw/eot?pass=${esc(p.id)}">Messages →</a></td></tr>`).join("");
  const poll = v.polling && (d?.last_polling_ms != null || v.polling.live)
    ? `<dt>Front device</dt><dd>${d?.last_polling_ms != null ? `${count(d.hot_frames, "message")}. Last: ${ago(d.last_polling_ms, now)}.` : "Not heard"}</dd>`
    : "";
  return `<section class="card unit-detail">
    <header>${page ? `<a class="btn" href="#/equipment/eot" aria-label="Back to the list">←</a> ` : ""}<span>Rear device <span class="road mid">${esc(u?.unit_addr ?? d?.unit_addr)}</span></span></header>
    <div class="body stack" style="gap:12px">
      <dl class="kv">${u ? `<dt>First heard</dt><dd>${at(u.first_ms)}</dd><dt>Last heard</dt><dd>${esc(ago(u.last_ms, now))}</dd>
        <dt>Visits</dt><dd>${u.passes}</dd><dt>Messages</dt><dd>${Number(u.frames).toLocaleString("en-US")}</dd><dt>Brake air pressure</dt><dd>${psi(u)}</dd>` : ""}
        ${poll}<dt>Trains</dt><dd>${trains.length}${other.length ? `. Other records: ${other.length}.` : ""}</dd></dl>
      ${d?.trains?.length ? `<div><h3>Trains and other records</h3><table><tbody>${d.trains.map(rec).join("")}</tbody></table></div>` : ""}
      ${passes ? `<div><h3>Latest visits</h3><div class="scroll"><table><tbody>${passes}</tbody></table></div></div>` : ""}
    </div></section>`;
}
