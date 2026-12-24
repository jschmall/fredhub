// Signals (#/waysides, #/wayside/{wiu}): signals and switches now and over time
// (docs/technical/web-ui.md, "Signals"). Pure: no DOM, no fetch; tested with node
// (js-tests/waysides.test.mjs).
//
// Data: /api/itc/waysides/history (A11: per wayside its lanes `segments` and change list, the
// trains that passed, with `clear_rear` and `late` for their block clears) and /api/itc/waysides (each
// wayside's fields now: layout, position, devices).
//
// The hide rule on this page: everything is ITC history, so it stays while ITC is down (states
// gray, with a note); what is "now" follows ITC strictly (the "Changed in the last 10 minutes"
// filter, "just now", the now line of the lanes). The trains that passed carry their locomotive
// number (ITC) and rear device (EOT): each is a group shown while its receiver is live, or while a
// train on the page recorded a value from it, else left out.

import { esc, num, fmtTime, fmtHm, fmtDate, dayKey, dur, ago, tip, reasonText } from "./fmt.js";
import { SIGNALS, bound, cap, count, signalClass, signalLabel, wordText } from "./words.js";
import { siteName, trainsFor } from "./line-view.js";
import { roadHtml } from "./live-model.js";
import { timeTicks } from "./train-model.js";

const MIN = 60_000;
const H = 60 * MIN;

/** Time ranges of the lanes (first = default is the second, 2 h). */
export const RANGES = [
  { key: "30m", label: "30 minutes", ms: 30 * MIN },
  { key: "2h", label: "2 hours", ms: 2 * H },
  { key: "12h", label: "12 hours", ms: 12 * H },
  { key: "24h", label: "24 hours", ms: 24 * H },
];
export const rangeOf = (key) => RANGES.find((r) => r.key === key) || RANGES[1];

/** Table filters (first = default). `more`: under "More filters". `needs`: a source that must be live (else the chip is left out). */
export const FILTERS = [
  { key: "24h", label: "Last 24 hours" },
  { key: "all", label: "All" },
  { key: "now", label: "Changed in the last 10 minutes", needs: "itc" },
  { key: "mismatch", label: "Does not agree with the list", count: true, more: true },
  { key: "nopos", label: "Not on the map", count: true, more: true },
];
/** "Changed now": the state changed in the last 10 minutes. */
export const NOW_MS = 10 * MIN;

/** What the page shows for these live decoders and trains: groups shown, what is hidden. */
export function view(src, hist = {}) {
  const itcLive = src.isLive("itc");
  const trains = hist.trains || [];
  const group = (k, has) => {
    const live = src.isLive(k);
    return live || trains.some(has) ? { live } : null;
  };
  const road = group("itc", (t) => t.lead != null);
  const eot = group("eot", (t) => t.unit_addr != null);
  const s = typeof src.get === "function" ? src.get() : null;
  return {
    itcLive,
    now: itcLive, // "now" parts: the Changed now chip, "just now", the now line
    road,
    eot,
    hidden: [...(road ? [] : ["itc"]), ...(eot ? [] : ["eot"])],
    itcSince: itcLive ? null : (s?.src?.itc?.last_ms ?? null),
  };
}

/** Text for ITC not live: the states are the last known ones. */
export function notLiveText(v, fmt = fmtHm) {
  if (v.itcLive) return null;
  return `The train-control receiver (ITC) sent ${v.itcSince != null ? `no report after ${fmt(v.itcSince)}` : "no report"}. The page shows the last known signals in gray.`;
}

/** A generic wayside name from the import file ("intermediate"): the milepost names it better. */
export const isGeneric = (name) => /^\s*intermediate\b/i.test(String(name || ""));

/**
 * The name of a signal site: its own name (a control point), else "Mile 123.4" (generic
 * "intermediate" signals and unnamed ones), else "Name unknown". `kind`: "intermediate" when the
 * import file says so.
 */
export function label(w) {
  const n = String(w?.name || "").trim();
  const kind = isGeneric(n) ? "intermediate" : null;
  if (n && !kind) return { text: n, kind, own: true };
  return { text: w?.milepost != null ? siteName({ milepost: w.milepost }) : "Name unknown", kind, own: false };
}

/** The mile marker of a signal site, with ~ when it is approximate. */
export const mileText = (w, digits) => `${w.milepost_c === "inferred" ? "~" : ""}${num(w.milepost, digits)}`;

/** "780299901203" -> "7 802 999 012 03" (the address parts). */
export function wiuText(wiu) {
  const s = String(wiu || "");
  return /^\d{12}$/.test(s) ? `${s[0]} ${s.slice(1, 4)} ${s.slice(4, 7)} ${s.slice(7, 10)} ${s.slice(10)}` : s;
}

// ---------------------------------------------------------------- aspects

/** Symbol class of a device ({code, aspect}): see SIGNALS in words.js. */
export const aspectClass = (d) => (!d || d.code == null ? "none" : signalClass(d.aspect));

/** What a signal shows: the symbol, and with `text` the label. The code is in the text box. */
export function aspectHtml(d, { text = false } = {}) {
  const c = aspectClass(d);
  const { label: name, text: means } = SIGNALS[c];
  const box = tip(`${name}. ${means}${d?.code != null ? ` Signal code: ${d.code}${d.aspect ? ` (${d.aspect})` : ""}.` : ""}`, { word: "signal" });
  const sym = (t) => `<i class="asp ${c}"${t}></i>`;
  return text ? `<span class="term"${box}>${sym("")} ${name}</span>` : sym(`${box} role="img" aria-label="${name}"`);
}

const SWITCH = { normal: "Main route", reverse: "Other route", "in transit": "Moves now", in_transit: "Moves now" };
/** The state of a switch in words. */
export const switchText = (state) => SWITCH[state] || (state ? cap(String(state).replace(/_/g, " ")) : "Unknown");
export const switchHtml = (d) => `<span class="sw${d?.state === "reverse" ? " r" : ""}"${tip(`Switch: ${switchText(d?.state).toLowerCase()}.${d?.state == null && d?.bits != null ? ` Data bits: ${d.bits}.` : ""}`, { word: "switch" })}>${esc(switchText(d?.state))}</span>`;

const signals = (devs) => (devs || []).filter((d) => d.device === "signal");
const switches = (devs) => (devs || []).filter((d) => d.device === "switch");

/** The equipment of a site: "2 switches, 4 signals", with a note when a report does not agree. */
export function layoutHtml(w) {
  const l = w.layout_override || w.layout;
  if (!l) return `<span class="none">No data</span>`;
  const t = `${count(l.switches, "switch", "switches")}, ${count(l.signals, "signal")}`;
  if (w.layout_c === "mismatch") return `${t} <span class="dis"${tip("A report from this site does not agree with the imported list.", { word: "site-equipment" })}>does not agree with the list</span>`;
  return w.layout_c === "confirmed" ? t : `${t} <span class="muted">(estimated)</span>`;
}

// ---------------------------------------------------------------- lanes

export const LANES = { w: 1200, l: 150, r: 14, t: 8, b: 22, lane: 14, gap: 5 };

/** Which half of a lane a signal's facing draws in: rising on top, falling below. */
const halves = (w) => {
  const f = new Set((w.signals || []).map((s) => s.facing).filter(Boolean));
  return f.has("rising") && f.has("falling");
};

/**
 * Geometry of the lanes: one lane per wayside, highest milepost on top (a train going to
 * rising mileposts climbs), x = time. A lane is split when its signals face both ways (upper
 * half: facing rising, lower half: falling), else drawn whole with the most restrictive aspect
 * of all its signals. Train passages: the head at each wayside (joined per train into its path),
 * the block clear behind it, and the clears that are not the rear (isRear) drawn apart.
 */
export function lanesModel(hist, { now = Date.now(), size = LANES } = {}) {
  // highest milepost on top; waysides without a milepost at the bottom
  const all = hist?.waysides || [];
  const ws = [...all.filter((w) => w.mp_cont != null).reverse(), ...all.filter((w) => w.mp_cont == null)];
  const x0 = hist?.since_ms ?? now - 2 * H, x1 = hist?.until_ms ?? now;
  const { w, l, r, t, b, lane, gap } = size;
  const sx = (ms) => +(l + ((Math.min(Math.max(ms, x0), x1) - x0) / Math.max(1, x1 - x0)) * (w - l - r)).toFixed(1);
  const y = new Map();
  const lanes = ws.map((wy, i) => {
    const top = t + i * (lane + gap);
    y.set(wy.wiu, top);
    const split = halves(wy);
    const parts = [];
    for (const s of wy.segments || []) {
      const xa = sx(s.start_ms), xb = sx(s.end_ms);
      if (xb - xa <= 0) continue;
      if (split) {
        parts.push({ x: xa, w: +(xb - xa).toFixed(1), y: top, h: lane / 2 - 1, cls: s.heard ? s.rising || "none" : "none", side: "rising", seg: s });
        parts.push({ x: xa, w: +(xb - xa).toFixed(1), y: top + lane / 2 + 1, h: lane / 2 - 1, cls: s.heard ? s.falling || "none" : "none", side: "falling", seg: s });
      } else {
        parts.push({ x: xa, w: +(xb - xa).toFixed(1), y: top, h: lane, cls: s.heard ? s.all || "none" : "none", side: null, seg: s });
      }
    }
    return { wiu: wy.wiu, label: label(wy), milepost: wy.milepost, top, split, parts, w: wy };
  });
  const height = t + ws.length * (lane + gap) - gap + b;
  // passages: per wayside the facing of the signal that dropped picks the half
  const byWiu = new Map(ws.map((wy) => [wy.wiu, wy]));
  const mid = (p) => {
    const top = y.get(p.wiu);
    const wy = byWiu.get(p.wiu);
    const f = wy?.signals?.[(p.signal || 1) - 1]?.facing;
    if (!halves(wy || {}) || !f) return top + lane / 2;
    return f === "rising" ? top + lane / 4 : top + (3 * lane) / 4;
  };
  const inRange = (ms) => ms != null && ms >= x0 && ms <= x1;
  const trains = new Map();
  for (const p of hist?.passages || []) {
    if (!y.has(p.wiu)) continue;
    const tr = trains.get(p.record_id) || trains.set(p.record_id, { id: p.record_id, heads: [], loose: [], clears: [], notRear: [] }).get(p.record_id);
    const yy = +mid(p).toFixed(1);
    const placed = byWiu.get(p.wiu)?.mp_cont != null; // a path only through waysides with a milepost
    if (inRange(p.head_ms)) (placed ? tr.heads : tr.loose).push({ x: sx(p.head_ms), y: yy, ms: p.head_ms, p });
    if (inRange(p.clear_ms)) (isRear(p) ? tr.clears : tr.notRear).push({ x: sx(p.clear_ms), y: yy, ms: p.clear_ms, p });
  }
  const info = new Map((hist?.trains || []).map((tr) => [tr.id, tr]));
  const paths = [...trains.values()].map((tr) => ({ ...tr, heads: tr.heads.sort((a, c) => a.ms - c.ms), clears: tr.clears.sort((a, c) => a.ms - c.ms), train: info.get(tr.id) || { id: tr.id } }));
  let station = null;
  const st = hist?.line?.station_mp_cont;
  if (st != null) {
    // between the lanes on either side of the station's milepost
    for (let i = 0; i + 1 < lanes.length; i++) {
      const a = lanes[i].w.mp_cont, c = lanes[i + 1].w.mp_cont;
      if (a != null && c != null && a >= st && st >= c) { station = { y: +(lanes[i].top + lane + gap / 2).toFixed(1), mp: st }; break; }
    }
  }
  const ticks = timeTicks(x0, x1).map((ms) => ({ ms, x: sx(ms) }));
  return { size: { ...size, h: height }, x0, x1, sx, lanes, paths, station, ticks, now: now >= x0 && now <= x1 + MIN ? { x: sx(now), ms: now } : null };
}

const trainText = (tr) => {
  if (!tr) return "Train";
  const lead = tr.lead?.number ? `${String(tr.lead.railroad || "").toUpperCase()} ${tr.lead.number}` : null;
  return [lead, tr.unit_addr != null ? `rear device ${tr.unit_addr}` : null].filter(Boolean).join(", ") || "Train";
};

/** The lanes as SVG; `names`: the line's direction names ({ rising, falling }, empty when not known); `nowLine`: draw "now" (ITC live). */
export function lanesSvg(m, { names = {}, nowLine = true, selected = null, stationLabel = "the receiver" } = {}) {
  const { w, h, l, lane } = m.size;
  const fill = (p) => `<rect class="ln-${p.cls}" x="${p.x}" y="${p.y}" width="${p.w}" height="${p.h}"><title>${esc(segTitle(p, names))}</title></rect>`;
  let body = "";
  for (const ln of m.lanes) {
    const sel = ln.wiu === selected ? " sel" : "";
    const sides = ln.split ? `<text class="ln-side" x="${l - 6}" y="${ln.top + lane / 2 - 1}" text-anchor="end">${esc(names.rising?.[0]?.toUpperCase() || "▲")}</text><text class="ln-side" x="${l - 6}" y="${ln.top + lane}" text-anchor="end">${esc(names.falling?.[0]?.toUpperCase() || "▼")}</text>` : "";
    body += `<g class="lane${sel}" data-wiu="${esc(ln.wiu)}"><rect class="ln-hit" x="0" y="${ln.top - 2}" width="${w}" height="${lane + 4}"/>`
      + `<text class="ln-lbl" x="0" y="${ln.top + lane - 3}">${esc(ln.label.text.slice(0, 18))}</text>${sides}`
      + ln.parts.map(fill).join("") + `</g>`;
  }
  if (m.station) body += `<line class="ln-station" x1="${l}" x2="${w - m.size.r}" y1="${m.station.y}" y2="${m.station.y}"/><text class="ln-station-lbl" x="${w - m.size.r}" y="${m.station.y - 2}" text-anchor="end">${esc(cap(stationLabel))}, mile ${esc(num(m.station.mp, 1))}</text>`;
  for (const p of m.paths) {
    const t = trainText(p.train);
    const href = `#/train/${encodeURIComponent(p.id)}${p.train.anchor_ms != null ? `?t=${p.train.anchor_ms}` : ""}`;
    const line = (pts, cls) => (pts.length > 1 ? `<polyline class="${cls}" points="${pts.map((q) => `${q.x},${q.y}`).join(" ")}"/>` : "");
    body += `<a href="${esc(href)}" class="ln-train"><title>${esc(`${t}. ${p.train.direction ? `${bound(p.train.direction)}. ` : ""}Select the line to see the train.`)}</title>`
      + line(p.heads, "ln-head") + line(p.clears, "ln-rear")
      + [...p.heads, ...p.loose].map((q) => `<circle class="ln-hd" cx="${q.x}" cy="${q.y}" r="2.6"><title>${esc(`${t}. The front passed at ${fmtTime(q.ms)}.`)}</title></circle>`).join("")
      + p.clears.map((q) => `<circle class="ln-clr" cx="${q.x}" cy="${q.y}" r="2.6"><title>${esc(`${t}. The signal changed back at ${fmtTime(q.ms)}, ${dur(q.p.clear_after_s * 1000)} after the front passed. The rear was then at the next signal site.`)}</title></circle>`).join("")
      + p.notRear.map((q) => `<circle class="ln-late" cx="${q.x}" cy="${q.y}" r="4"><title>${esc(`${t}. ${notRearText(q.p)}`)}</title></circle>`).join("")
      + `</a>`;
  }
  for (const k of m.ticks) body += `<line class="ln-tick" x1="${k.x}" x2="${k.x}" y1="${m.size.t - 4}" y2="${h - 16}"/><text class="ln-time" x="${k.x}" y="${h - 4}" text-anchor="middle">${esc(fmtHm(k.ms))}</text>`;
  if (nowLine && m.now) body += `<line class="ln-now" x1="${m.now.x}" x2="${m.now.x}" y1="${m.size.t - 4}" y2="${h - 16}"/>`;
  return `<svg class="lanes" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="What the signals showed, in time. Each row is one signal site.">${body}</svg>`;
}

/** The text box of a lane part: time, trains, what the signal showed, codes. */
function segTitle(p, names) {
  const s = p.seg;
  const side = p.side ? `For ${trainsFor(names, p.side)}: ` : "";
  return `${fmtHm(s.start_ms)} to ${fmtHm(s.end_ms)}. ${side}${SIGNALS[p.cls]?.label || "No data"}.${s.codes?.length ? ` Signal codes: ${s.codes.map((c) => c ?? "none").join(", ")}.` : ""}`;
}

/**
 * Is the block clear of a passage the rear of the train? The train model says it (`clear_rear`).
 * A record from before the model stored it has only `late`, the rule of the delay.
 */
export const isRear = (p) => p.clear_ms != null && (p.clear_rear ?? !p.late);

/** A signal change that is not the rear of the train: the reason only when it is late (the record has no other). */
export const notRearText = (p) =>
  `The signal changed ${dur((p.clear_after_s || 0) * 1000)} after the front passed. This is ${p.late ? "too late for" : "not"} the rear of this train.`;

/** The key of the lanes. */
export function lanesLegend(m, names = {}) {
  const items = Object.entries(SIGNALS).map(([k, x]) => `<span class="term"${tip(x.text, { word: "signal" })}><i class="asp ${k}"></i> ${x.label}</span>`);
  if (m.lanes.some((x) => x.split)) items.push(`<span>Upper half: signals for ${esc(trainsFor(names, "rising"))}. Lower half: signals for ${esc(trainsFor(names, "falling"))}.</span>`);
  if (m.paths.length) items.push(`<span><b class="k-head">●─</b> The front of a train. Select the line to see the train.</span><span><b class="k-rear">○</b> The signal changed back behind the train</span>`);
  // one marker for both kinds: the wider text when one of them is not late
  const notRear = m.paths.flatMap((p) => p.notRear);
  const [word, text] = notRear.every((q) => q.p.late) ? ["late-change", "Late signal change, not used"] : ["not-rear", "Not the rear of the train, not used"];
  if (notRear.length) items.push(`<span class="term"${tip(wordText(word), { word })}><b class="k-late">◌</b> ${text}</span>`);
  return `<div class="legend">${items.join("")}</div>`;
}

// ---------------------------------------------------------------- table

/** Table rows: the line's waysides (from /api/itc/waysides) in the lanes' order, with the counts of the history. */
export function tableRows(all, hist) {
  const rr = hist?.line?.railroad, ln = hist?.line?.line;
  const h = new Map((hist?.waysides || []).map((w, i) => [w.wiu, { w, i }]));
  return (all || [])
    .filter((w) => (rr == null || w.railroad === rr) && (ln == null || w.line === ln))
    .map((w) => ({ ...w, label: label(w), changes_24h: h.get(w.wiu)?.w.changes_24h ?? null, mp_cont: h.get(w.wiu)?.w.mp_cont ?? w.milepost, order: h.get(w.wiu)?.i ?? 1e9 }))
    .sort((a, b) => (b.mp_cont ?? -1e9) - (a.mp_cont ?? -1e9) || a.order - b.order || String(a.wiu).localeCompare(String(b.wiu)));
}

const noPos = (w) => w.milepost == null || w.lat == null;

/** Count per filter chip that shows a count. */
export const filterCounts = (rows) => ({ mismatch: rows.filter((w) => w.layout_c === "mismatch").length, nopos: rows.filter(noPos).length });

export function filterRows(rows, { f = "24h", q = "" } = {}, now = Date.now(), v = { now: true }) {
  let out = rows;
  if (f === "24h") out = out.filter((w) => w.last_ms != null && now - w.last_ms <= 24 * H);
  if (f === "now" && v.now) out = out.filter((w) => w.since_ms != null && now - w.since_ms <= NOW_MS);
  if (f === "mismatch") out = out.filter((w) => w.layout_c === "mismatch");
  if (f === "nopos") out = out.filter(noPos);
  const s = q.trim().toLowerCase();
  if (s) {
    const digits = s.replace(/\s+/g, "");
    out = out.filter((w) => String(w.name || "").toLowerCase().includes(s) || w.label.text.toLowerCase().includes(s)
      || (w.milepost != null && String(w.milepost).startsWith(s)) || (/^\d{3,}$/.test(digits) && String(w.wiu).includes(digits)));
  }
  return out;
}

/** "2:22 PM", "Dec 18, 2:22 PM", with "just now" while ITC is live and the change is recent. */
export function changeCell(w, v, now = Date.now()) {
  if (w.since_ms == null) return `<span class="none">No data</span>`;
  return `${when(w.since_ms, now)}${v.now && now - w.since_ms <= 2 * MIN ? ` <span class="muted">just now</span>` : ""}`;
}

export function tableHtml(rows, v, sel = null, now = Date.now()) {
  const none = `<span class="none">None</span>`;
  const tr = (w) => `<tr class="row${w.wiu === sel ? " sel" : ""}${v.itcLive ? "" : " stale"}" data-wiu="${esc(w.wiu)}">`
    + `<td class="num c1">${w.milepost != null ? `<b>${esc(mileText(w, 1))}</b>` : `<span class="muted">Not on the map</span>`}</td>`
    + `<td data-l="Name">${w.label.own ? esc(w.label.text) : `<span class="muted">${w.milepost != null ? "Signal" : "Name unknown"}</span>`}</td>`
    + `<td data-l="Signals now"><span class="sigs">${signals(w.devices).map((d) => aspectHtml(d)).join("") || none}</span></td>`
    + `<td data-l="Switches">${switches(w.devices).map(switchHtml).join("") || none}</td>`
    + `<td data-l="Last change">${changeCell(w, v, now)}</td></tr>`;
  return `<div class="scroll ws-list"><table class="cards"><thead><tr><th class="num">Mile marker</th><th>Name</th><th>Signals now</th><th>Switches</th><th>Last change</th></tr></thead><tbody>${rows.map(tr).join("")}</tbody></table></div>`;
}

// ---------------------------------------------------------------- detail

const stateText = (dev, name, code) => {
  if (dev === "switch") return name ? switchText(name) : code == null ? "No data" : `Unknown (code ${code})`;
  return name ? signalLabel(name) : code == null ? "No data" : `Unknown (code ${code})`;
};

/** What one stored change did, in words: "Signal 2: Clear, then Very slow". */
export function changeText(c) {
  const devs = c.devices || [];
  const nOf = (i) => devs.slice(0, i + 1).filter((d) => d.device === devs[i]?.device).length;
  const parts = (c.changed || []).map((x) => {
    const dev = x.device || devs[x.i]?.device || "device";
    const a = stateText(dev, x.from_name, x.from), b = stateText(dev, x.to_name, x.to);
    return `${cap(dev)}${x.i != null ? ` ${nOf(x.i)}` : ""}: ${a === b ? `${a} (code ${x.from}, then ${x.to})` : `${a}, then ${b}`}`;
  });
  return parts.length ? parts.join(". ") : "First report";
}

/** The trains that passed one wayside (newest first), with their train fields. */
export function passedTrains(hist, wiu) {
  const info = new Map((hist?.trains || []).map((t) => [t.id, t]));
  return (hist?.passages || []).filter((p) => p.wiu === wiu).map((p) => ({ ...p, train: info.get(p.record_id) || { id: p.record_id } }))
    .sort((a, b) => (b.head_ms ?? b.clear_ms) - (a.head_ms ?? a.clear_ms));
}

function when(ms, now, opts = { seconds: false }) {
  if (ms == null) return "No data";
  return `${dayKey(ms) === dayKey(now) ? "" : `${fmtDate(ms)}, `}${fmtTime(ms, opts)}`;
}

/** The trains that passed: front, locomotives (ITC group), direction; the rest in a fold. */
export function passedHtml(list, v, { now = Date.now() } = {}) {
  if (!list.length) return `<p class="muted">No trains in this time.</p>`;
  const link = (p) => `<a href="#/train/${esc(p.record_id)}${p.train.anchor_ms != null ? `?t=${p.train.anchor_ms}` : ""}">${when(p.head_ms ?? p.clear_ms, now)}</a>`;
  const none = `<span class="none">No data</span>`;
  const clear = (p) => {
    if (p.clear_ms == null) return `<span class="term"${tip(reasonText("no_block_clear_heard"))}>No data</span>`;
    const time = `${when(p.clear_ms, now)} <span class="muted">(${dur((p.clear_after_s || 0) * 1000)} later)</span>`;
    if (isRear(p)) return time;
    const not = (word, text) => `<span class="term late"${tip(notRearText(p), { word })}>${text}, not used</span>`;
    return p.late ? not("late-change", "Late signal change") : `${time} ${not("not-rear", "Not the rear of this train")}`;
  };
  const table = (head, rows) => `<div class="scroll"><table class="ws-passed"><thead><tr>${head.map((h) => `<th>${h}</th>`).join("")}</tr></thead><tbody>${rows.map((c) => `<tr>${c.map((x) => `<td>${x}</td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
  const row = (p) => [link(p), ...(v.road ? [p.train.lead ? roadHtml(p.train.lead) + (p.train.locos > 1 ? ` <span class="muted">and ${p.train.locos - 1} more</span>` : "") : none] : []), p.train.direction ? bound(p.train.direction) : none];
  const sig = (name, code) => (name || code != null ? stateText("signal", name, code) : "No data");
  const more = (p) => [link(p), ...(v.eot ? [p.train.unit_addr != null ? `<span class="mono">${esc(p.train.unit_addr)}</span>` : none] : []),
    `Signal ${esc(p.signal ?? "unknown")}: ${sig(p.from_aspect, p.from)}, then ${sig(p.to_aspect, p.to)}`, clear(p)];
  return table(["Front passed", ...(v.road ? ["Locomotives"] : []), "Direction"], list.map(row))
    + `<details data-fold="passed"><summary>More data about these trains</summary>${table(["Front passed", ...(v.eot ? ["Rear device"] : []), "Signal change", "Signal changed back"], list.map(more))}</details>`;
}

/**
 * The detail of one signal site: what the signals (with the trains they are for) and the switches
 * show, the trains that passed, and in folds the changes and the technical data.
 * `w`: its /api/itc/waysides row; `h`: its entry in the history; `hist`: the whole answer.
 */
export function detailHtml(w, h, hist, v, { names = {}, now = Date.now(), page = false, rangeLabel = "" } = {}) {
  if (!w) return `<section class="card"><div class="body"><p class="muted">Select a signal site to see its signals and its trains.</p></div></section>`;
  const lb = label(w);
  const facing = (i) => h?.signals?.[i]?.facing;
  const sigRows = signals(w.devices).map((d, i) => `<tr><td>Signal ${i + 1}</td><td>${facing(i) ? `For ${esc(trainsFor(names, facing(i)))}` : `<span class="muted">Direction unknown</span>`}</td><td>${aspectHtml(d, { text: true })}</td></tr>`).join("");
  const sws = switches(w.devices).map((d, i) => `<tr><td>Switch ${i + 1}</td><td>${switchHtml(d)}</td></tr>`).join("");
  const src = [w.position_source, w.position_confidence].filter(Boolean).join(", ");
  const pos = w.lat != null
    ? `<span${src ? ` class="term"${tip(`Source of the position: ${src}.`)}` : ""}>${w.position_error_m != null ? `Estimated, ±${esc(num(w.position_error_m, 0))} m${w.from_pack?.position ? " (data pack)" : ""}` : w.from_pack?.position ? "From the data pack" : "From the imported list"}</span>`
    : "Unknown";
  const passed = passedTrains(hist, w.wiu);
  const changes = (h?.history || []).slice(0, 200).map((c) => `<tr><td class="nowrap">${when(c.ts_ms, now, {})}</td><td>${esc(changeText(c))}</td></tr>`).join("");
  const range = rangeLabel ? `, ${esc(rangeLabel)}` : "";
  return `<section class="card ws-detail${v.itcLive ? "" : " stale"}">
    <header>${page ? `<a class="btn" href="#/waysides" aria-label="Back to the list">←</a> ` : ""}<b>${lb.own ? "Signal site " : ""}${esc(lb.text)}</b></header>
    <div class="body stack" style="gap:14px">
      <dl class="kv">${w.milepost != null ? `<dt>Mile marker</dt><dd>${esc(mileText(w, 2))}</dd>` : ""}${w.subdivision ? `<dt>Line section</dt><dd>${esc(w.subdivision)}</dd>` : ""}
        <dt>Last heard</dt><dd>${w.last_ms != null ? esc(ago(w.last_ms, now)) : "Never heard"}</dd></dl>
      ${sigRows ? `<div><h3>${v.itcLive ? "Signals now" : "Last known signals"}</h3><table><tbody>${sigRows}</tbody></table></div>` : ""}
      ${sws ? `<div><h3>Switches</h3><table><tbody>${sws}</tbody></table></div>` : ""}
      <div><h3>Trains that passed${range}</h3>${passedHtml(passed, v, { now })}</div>
      <details data-fold="changes"><summary>Changes${range}</summary>${changes ? `<div class="scroll ws-changes"><table><tbody>${changes}</tbody></table></div>` : `<p class="muted">No changes in this time.</p>`}</details>
      <details data-fold="tech"><summary>Technical details</summary><dl class="kv" style="margin-top:8px">
        <dt>Site ID (WIU)</dt><dd class="mono">${esc(wiuText(w.wiu))}</dd>
        <dt>Equipment at this site</dt><dd>${layoutHtml(w)}</dd>
        <dt>Position</dt><dd>${pos}</dd>
        <dt>Changes in 24 hours</dt><dd>${w.changes_24h ?? h?.changes_24h ?? "No data"}</dd>
        <dt>Last change</dt><dd>${w.since_ms != null ? `No change after ${when(w.since_ms, now)}. ` : ""}fredhub keeps ${count(w.changes ?? 0, "change")}.</dd></dl></details>
    </div></section>`;
}
