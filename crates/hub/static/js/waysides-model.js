// Waysides (#/waysides, #/wayside/{wiu}): signals and switches now and over time
// (docs/ui-design.md, "Waysides"). Pure: no DOM, no fetch; tested with node
// (js-tests/waysides.test.mjs).
//
// Data: /api/itc/waysides/history (A11: per wayside its lanes `segments` and change list, the
// trains that passed with their late block clears flagged) and /api/itc/waysides (each
// wayside's fields now: layout, position, devices).
//
// The hide rule on this page: everything is ITC history, so it stays while ITC is down (states
// greyed, "ITC not live since ..."); what is "now" follows ITC strictly (the "Changed now"
// filter, "just now", the now line of the lanes). The trains that passed carry their road
// number (ITC) and EOT unit (EOT): each is a group shown while its decoder is live, or while a
// train on the page recorded a value from it (chip dashed), else left out.

import { esc, num, fmtTime, fmtDate, dayKey, dur, ago, srcChip } from "./fmt.js";
import { roadHtml } from "./live-model.js";
import { timeTicks } from "./train-model.js";

const MIN = 60_000;
const H = 60 * MIN;

/** Time ranges of the lanes (first = default is the second, 2 h). */
export const RANGES = [
  { key: "30m", label: "30 min", ms: 30 * MIN },
  { key: "2h", label: "2 h", ms: 2 * H },
  { key: "12h", label: "12 h", ms: 12 * H },
  { key: "24h", label: "24 h", ms: 24 * H },
];
export const rangeOf = (key) => RANGES.find((r) => r.key === key) || RANGES[1];

/** Table filters (first = default). `needs`: a source that must be live (else the chip is left out). */
export const FILTERS = [
  { key: "24h", label: "Heard 24 h" },
  { key: "all", label: "All" },
  { key: "now", label: "Changed now", needs: "itc" },
  { key: "mismatch", label: "Layout mismatch", count: true },
  { key: "nopos", label: "No position", count: true },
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
export function notLiveText(v, fmt = (ms) => fmtTime(ms, { seconds: false })) {
  if (v.itcLive) return null;
  return v.itcSince != null
    ? `ITC not live since ${fmt(v.itcSince)}: the last known states, greyed.`
    : "ITC not live: the last known states, greyed.";
}

/** A generic wayside name from the import file ("intermediate"): the milepost names it better. */
export const isGeneric = (name) => /^\s*intermediate\b/i.test(String(name || ""));

/**
 * A wayside's name for the page: its own name (a control point), else "MP 216.5" (generic
 * "intermediate" signals and unnamed ones), else "no name". `kind`: "intermediate" when the
 * import file says so.
 */
export function label(w) {
  const n = String(w?.name || "").trim();
  const kind = isGeneric(n) ? "intermediate" : null;
  if (n && !kind) return { text: n, kind, own: true };
  if (w?.milepost != null) return { text: `MP ${num(w.milepost, 1)}`, kind, own: false };
  return { text: "no name", kind, own: false };
}

/** "780233501203" -> "7 802 335 012 03" (the address parts). */
export function wiuText(wiu) {
  const s = String(wiu || "");
  return /^\d{12}$/.test(s) ? `${s[0]} ${s.slice(1, 4)} ${s.slice(4, 7)} ${s.slice(7, 10)} ${s.slice(10)}` : s;
}

// ---------------------------------------------------------------- aspects

/** Aspect class of a device ({code, aspect}), as the lanes' classes. */
export function aspectClass(d) {
  if (!d || d.code == null) return "none";
  const a = String(d.aspect || "");
  if (a === "clear") return "clear";
  if (a === "approach" || a === "middle") return "approach";
  if (a.startsWith("diverging")) return "diverging";
  if (a === "restricting" || a === "stop" || a === "dark") return a;
  return "unknown";
}

const ASPECT_TEXT = { none: "not heard", unknown: "code not in the table" };

/** A signal's aspect as HTML: symbol, and with `text` its name (◇ unless confirmed) or code. */
export function aspectHtml(d, { text = false } = {}) {
  const c = aspectClass(d);
  const name = d?.aspect ? `${d.aspect}${d.c === "confirmed" ? "" : " (inferred)"}` : ASPECT_TEXT[c] || c;
  const tip = d?.code != null ? `${name} · code ${d.code}` : name;
  const sym = `<i class="asp ${c}" title="${esc(tip)}"></i>`;
  if (!text) return c === "unknown" ? `${sym}<span class="muted" style="font-size:11px">${esc(d.code)}</span>` : sym;
  if (c === "none") return `${sym} <span class="none">not heard</span>`;
  if (!d.aspect) return `${sym} <span class="cf unknown">code ${esc(d.code)}</span>`;
  return `${sym} <span class="cf ${d.c === "confirmed" ? "" : "inferred"}">${esc(d.aspect)}</span> <span class="muted mono" style="font-size:11px">${esc(d.code)}</span>`;
}

/** A switch state as a chip: N, R, or the state in words. */
export function switchHtml(d) {
  if (d?.state === "normal") return `<span class="sw" title="switch normal">N</span>`;
  if (d?.state === "reverse") return `<span class="sw r" title="switch reverse">R</span>`;
  return `<span class="muted" style="font-size:11px">${esc(d?.state ?? (d?.bits != null ? `bits ${d.bits}` : "?"))}</span>`;
}

const signals = (devs) => (devs || []).filter((d) => d.device === "signal");
const switches = (devs) => (devs || []).filter((d) => d.device === "switch");

/** The layout cell: "2 switches + 4 signals" (`short`: "2 sw + 4 sig"), ◇ when inferred, `mismatch` badge. */
export function layoutHtml(w, { short = false } = {}) {
  const l = w.layout_override || w.layout;
  if (!l) return `<span class="none">—</span>`;
  const t = short
    ? `${l.switches} sw + ${l.signals} sig`
    : `${l.switches} switch${l.switches === 1 ? "" : "es"} + ${l.signals} signal${l.signals === 1 ? "" : "s"}`;
  if (w.layout_c === "mismatch") return `${esc(t)} <span class="dis" title="a status heard does not fit the imported layout">mismatch</span>`;
  if (w.layout_c === "confirmed") return short ? `<span title="layout confirmed by the import">${esc(t)}</span>` : `${esc(t)} <span class="muted">· confirmed</span>`;
  return `<span class="cf inferred">${esc(t)}</span>`;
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
 * the block clear behind it, and the late clears (`late` from the hub) drawn apart.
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
    const tr = trains.get(p.record_id) || trains.set(p.record_id, { id: p.record_id, heads: [], loose: [], clears: [], late: [] }).get(p.record_id);
    const yy = +mid(p).toFixed(1);
    const placed = byWiu.get(p.wiu)?.mp_cont != null; // a path only through waysides with a milepost
    if (inRange(p.head_ms)) (placed ? tr.heads : tr.loose).push({ x: sx(p.head_ms), y: yy, ms: p.head_ms, p });
    if (inRange(p.clear_ms)) (p.late ? tr.late : tr.clears).push({ x: sx(p.clear_ms), y: yy, ms: p.clear_ms, p });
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
  if (!tr) return "train";
  const lead = tr.lead?.number ? `${String(tr.lead.railroad || "").toUpperCase()} ${tr.lead.number}` : null;
  return [lead, tr.unit_addr != null ? `EOT ${tr.unit_addr}` : null].filter(Boolean).join(" · ") || `train ${tr.id}`;
};

/** The lanes as SVG; `names`: the line's direction names; `nowLine`: draw "now" (ITC live). */
export function lanesSvg(m, { names = { rising: "north", falling: "south" }, nowLine = true, selected = null, stationLabel = "station" } = {}) {
  const { w, h, l, lane } = m.size;
  const fill = (p) => `<rect class="ln-${p.cls}" x="${p.x}" y="${p.y}" width="${p.w}" height="${p.h}"><title>${esc(segTitle(p, names))}</title></rect>`;
  let body = "";
  for (const ln of m.lanes) {
    const sel = ln.wiu === selected ? " sel" : "";
    const sides = ln.split ? `<text class="ln-side" x="${l - 6}" y="${ln.top + lane / 2 - 1}" text-anchor="end">${esc(names.rising[0]?.toUpperCase() || "▲")}</text><text class="ln-side" x="${l - 6}" y="${ln.top + lane}" text-anchor="end">${esc(names.falling[0]?.toUpperCase() || "▼")}</text>` : "";
    body += `<g class="lane${sel}" data-wiu="${esc(ln.wiu)}"><rect class="ln-hit" x="0" y="${ln.top - 2}" width="${w}" height="${lane + 4}"/>`
      + `<text class="ln-lbl" x="0" y="${ln.top + lane - 3}">${esc(ln.label.text.slice(0, 18))}</text>${sides}`
      + ln.parts.map(fill).join("") + `</g>`;
  }
  if (m.station) body += `<line class="ln-station" x1="${l}" x2="${w - m.size.r}" y1="${m.station.y}" y2="${m.station.y}"/><text class="ln-station-lbl" x="${w - m.size.r}" y="${m.station.y - 2}" text-anchor="end">${esc(stationLabel)} · MP ${esc(num(m.station.mp, 1))}</text>`;
  for (const p of m.paths) {
    const t = trainText(p.train);
    const href = `#/train/${encodeURIComponent(p.id)}${p.train.anchor_ms != null ? `?t=${p.train.anchor_ms}` : ""}`;
    const line = (pts, cls) => (pts.length > 1 ? `<polyline class="${cls}" points="${pts.map((q) => `${q.x},${q.y}`).join(" ")}"/>` : "");
    body += `<a href="${esc(href)}" class="ln-train"><title>${esc(`${t}: head ${p.heads.length ? fmtTime(p.heads[0].ms, { seconds: false }) : "before the range"}${p.train.direction ? ` · ${p.train.direction}` : ""}`)}</title>`
      + line(p.heads, "ln-head") + line(p.clears, "ln-rear")
      + [...p.heads, ...p.loose].map((q) => `<circle class="ln-hd" cx="${q.x}" cy="${q.y}" r="2.6"><title>${esc(`${t} · head ${fmtTime(q.ms)}`)}</title></circle>`).join("")
      + p.clears.map((q) => `<circle class="ln-clr" cx="${q.x}" cy="${q.y}" r="2.6"><title>${esc(`${t} · block clear ${fmtTime(q.ms)}, ${dur(q.p.clear_after_s * 1000)} after the head`)}</title></circle>`).join("")
      + p.late.map((q) => `<circle class="ln-late" cx="${q.x}" cy="${q.y}" r="4"><title>${esc(lateText(q.p, t))}</title></circle>`).join("")
      + `</a>`;
  }
  for (const k of m.ticks) body += `<line class="ln-tick" x1="${k.x}" x2="${k.x}" y1="${m.size.t - 4}" y2="${h - 16}"/><text class="ln-time" x="${k.x}" y="${h - 4}" text-anchor="middle">${esc(fmtTime(k.ms, { seconds: false }))}</text>`;
  if (nowLine && m.now) body += `<line class="ln-now" x1="${m.now.x}" x2="${m.now.x}" y1="${m.size.t - 4}" y2="${h - 16}"/>`;
  return `<svg class="lanes" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="Signal aspects over time, one lane per wayside">${body}</svg>`;
}

/** The tooltip of a lane part: time span, side, aspect, codes. */
function segTitle(p, names) {
  const s = p.seg;
  const side = p.side ? `facing ${names[p.side]}: ` : "";
  const what = s.heard ? (p.cls === "none" ? "no signal" : p.cls === "unknown" ? "code not in the table" : p.cls) : "not heard yet";
  return `${fmtTime(s.start_ms, { seconds: false })}–${fmtTime(s.end_ms, { seconds: false })} · ${side}${what}${s.codes?.length ? ` · codes ${s.codes.map((c) => c ?? "–").join(" ")}` : ""}`;
}

/** A late block clear's explanation. */
export const lateText = (p, t = "train") =>
  `${t} · block clear ${fmtTime(p.clear_ms)}, ${dur((p.clear_after_s || 0) * 1000)} after the head: the signal stayed at ${p.to_aspect || "stop"} for something else (a following train, a held route), so this is not the rear passing`;

/** The legend line of the lanes. */
export function lanesLegend(m, names = { rising: "north", falling: "south" }) {
  const items = [
    `<span><i class="asp clear"></i> clear</span><span><i class="asp approach"></i> approach / middle</span><span><i class="asp diverging"></i> diverging</span><span><i class="asp restricting"></i> restricting</span><span><i class="asp stop"></i> stop</span><span><i class="asp dark"></i> dark</span><span><i class="asp unknown"></i> code not in the table</span><span><i class="asp none"></i> not heard</span>`,
  ];
  if (m.lanes.some((x) => x.split)) items.push(`<span>upper half ${esc(names.rising)}-facing, lower half ${esc(names.falling)}-facing signals</span>`);
  if (m.paths.length) items.push(`<span><b class="k-head">●─</b> head of a train at each wayside: the drop to stop moving along the lanes (opens the train)</span><span><b class="k-rear">○</b> block clear behind it</span>`);
  const late = m.paths.reduce((n, p) => n + p.late.length, 0);
  if (late) items.push(`<span><b class="k-late">◌</b> ${late} late block clear${late > 1 ? "s" : ""}: hours after the head, not the rear</span>`);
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

/** "14:22", "Dec 18 14:22", with "just now" while ITC is live and the change is recent. */
export function changeCell(w, v, now = Date.now()) {
  if (w.since_ms == null) return `<span class="none">—</span>`;
  const t = dayKey(w.since_ms) === dayKey(now) ? fmtTime(w.since_ms, { seconds: false }) : `${fmtDate(w.since_ms)} ${fmtTime(w.since_ms, { seconds: false })}`;
  return `${esc(t)}${v.now && now - w.since_ms <= 2 * MIN ? ` <span class="muted">just now</span>` : ""}`;
}

export function tableHtml(rows, v, sel = null, now = Date.now()) {
  if (!rows.length) return `<div class="body"><p class="muted">No wayside matches.</p></div>`;
  const tr = (w) => `<tr class="row${w.wiu === sel ? " sel" : ""}${v.itcLive ? "" : " stale"}" data-wiu="${esc(w.wiu)}">`
    + `<td class="num c1">${w.milepost != null ? `<b>${esc(num(w.milepost, 1))}</b>` : `<span class="none">—</span>`}</td>`
    + `<td>${w.label.own ? esc(w.label.text) : w.milepost != null ? `<span class="muted">${esc(w.label.kind || "signal")}</span>` : `<span class="none">no name</span>`}</td>`
    + `<td class="mono hide-n" data-l="WIU">${esc(wiuText(w.wiu))}</td>`
    + `<td data-l="signals"><span class="sigs">${signals(w.devices).map((d) => aspectHtml(d)).join("") || `<span class="none">—</span>`}</span></td>`
    + `<td data-l="switches">${switches(w.devices).map(switchHtml).join("") || `<span class="none">—</span>`}</td>`
    + `<td class="hide-n" data-l="layout">${layoutHtml(w, { short: true })}</td>`
    + `<td data-l="changed">${changeCell(w, v, now)}</td>`
    + `<td class="num hide-n" data-l="24 h">${w.changes_24h ?? `<span class="none">—</span>`}</td></tr>`;
  return `<div class="scroll ws-list"><table class="cards"><thead><tr><th class="num">Milepost</th><th>Name</th><th>WIU</th><th>Signals now</th><th>Switches</th><th>Layout</th><th>Last change</th><th class="num">Changes 24 h</th></tr></thead><tbody>${rows.map(tr).join("")}</tbody></table></div>`;
}

// ---------------------------------------------------------------- detail

/** What one stored change did, in words: "signal 2: clear → restricting", "switch 1: normal → reverse". */
export function changeText(c) {
  const devs = c.devices || [];
  const nOf = (i) => devs.slice(0, i + 1).filter((d) => d.device === devs[i]?.device).length;
  const parts = (c.changed || []).map((x) => {
    const dev = x.device || devs[x.i]?.device || "device";
    const n = x.i != null ? nOf(x.i) : "";
    const a = x.from_name ?? (x.from == null ? "—" : x.from), b = x.to_name ?? (x.to == null ? "—" : x.to);
    return `${dev} ${n}: ${a} → ${b}`;
  });
  return parts.length ? parts.join(", ") : "first state heard";
}

/** The trains that passed one wayside (newest first), with their train fields. */
export function passedTrains(hist, wiu) {
  const info = new Map((hist?.trains || []).map((t) => [t.id, t]));
  return (hist?.passages || []).filter((p) => p.wiu === wiu).map((p) => ({ ...p, train: info.get(p.record_id) || { id: p.record_id } }))
    .sort((a, b) => (b.head_ms ?? b.clear_ms) - (a.head_ms ?? a.clear_ms));
}

const when = (ms, now) => (ms == null ? "—" : dayKey(ms) === dayKey(now) ? fmtTime(ms, { seconds: false }) : `${fmtDate(ms)} ${fmtTime(ms, { seconds: false })}`);

/** The table of trains that passed: head, train (road number: ITC group; EOT unit: EOT group), direction, aspects, block clear. */
export function passedHtml(list, v, { now = Date.now() } = {}) {
  if (!list.length) return `<p class="muted">No train passed in this range.</p>`;
  const road = v.road, eot = v.eot;
  const clear = (p) => {
    if (p.clear_ms == null) return `<span class="none" title="no block clear heard">—</span>`;
    const t = `${when(p.clear_ms, now)} <span class="muted">+${esc(dur((p.clear_after_s || 0) * 1000))}</span>`;
    return p.late ? `<span class="late" title="${esc(lateText(p))}">◌ ${t} <span class="dis">late</span></span>` : t;
  };
  const row = (p) => `<tr><td><a href="#/train/${esc(p.record_id)}${p.train.anchor_ms != null ? `?t=${p.train.anchor_ms}` : ""}">${esc(when(p.head_ms, now))}</a></td>`
    + (road ? `<td>${p.train.lead ? roadHtml(p.train.lead) + (p.train.locos > 1 ? ` <span class="muted">+${p.train.locos - 1}</span>` : "") : `<span class="none">—</span>`}</td>` : "")
    + (eot ? `<td>${p.train.unit_addr != null ? `<span class="mono">${esc(p.train.unit_addr)}</span>` : `<span class="none">—</span>`}</td>` : "")
    + `<td>${esc(p.train.direction || "—")}</td>`
    + `<td>signal ${esc(p.signal ?? "?")}: ${esc(p.from_aspect || p.from || "?")} → ${esc(p.to_aspect || p.to || "?")}</td>`
    + `<td>${clear(p)}</td></tr>`;
  const head = `<th>Head</th>${road ? `<th>Train ${srcChip("itc", road.live)}</th>` : ""}${eot ? `<th>EOT unit ${srcChip("eot", eot.live)}</th>` : ""}<th>Direction</th><th>Signal</th><th>Block clear</th>`;
  return `<div class="scroll"><table class="ws-passed"><thead><tr>${head}</tr></thead><tbody>${list.map(row).join("")}</tbody></table></div>`;
}

/**
 * The detail of one wayside: signals (facing, aspect, code, confidence), switches, position,
 * layout, last heard, the trains that passed in the range and the change list.
 * `w`: its /api/itc/waysides row; `h`: its entry in the history; `hist`: the whole answer.
 */
export function detailHtml(w, h, hist, v, { names = { rising: "north", falling: "south" }, now = Date.now(), page = false, rangeLabel = "" } = {}) {
  if (!w) return `<section class="card"><div class="body"><p class="muted">Pick a wayside for its signals, the trains that passed and its changes.</p></div></section>`;
  const lb = label(w);
  const sigs = signals(w.devices);
  const facing = (i) => h?.signals?.[i]?.facing;
  const sigRows = sigs.map((d, i) => `<tr><td>signal ${i + 1}</td><td>${facing(i) ? `faces ${esc(names[facing(i)])}` : `<span class="none">—</span>`}</td><td>${aspectHtml(d, { text: true })}</td></tr>`).join("");
  const sws = switches(w.devices).map((d, i) => `<tr><td>switch ${i + 1}</td><td>${switchHtml(d)}</td><td class="muted">${esc(d.state || "")}</td></tr>`).join("");
  const pos = w.lat != null
    ? `${esc(w.position_source || "imported")}${w.position_confidence ? ` <span class="muted">(${esc(w.position_confidence)})</span>` : ""}${w.position_error_m != null ? ` ±${esc(num(w.position_error_m, 0))} m` : ""}`
    : `<span class="none">no position</span>`;
  const passed = passedTrains(hist, w.wiu);
  const late = passed.filter((p) => p.late).length;
  const changes = (h?.history || []).slice(0, 200).map((c) => `<tr><td class="nowrap">${esc(when(c.ts_ms, now))}<span class="muted">:${esc(new Date(c.ts_ms).getSeconds().toString().padStart(2, "0"))}</span></td><td>${esc(changeText(c))}</td></tr>`).join("");
  return `<section class="card ws-detail${v.itcLive ? "" : " stale"}">
    <header>${page ? `<a class="btn" href="#/waysides">←</a> ` : ""}<b>${esc(lb.text)}</b>${lb.kind ? ` <span class="muted">${esc(lb.kind)}</span>` : ""} <span class="right mono">${esc(wiuText(w.wiu))}</span></header>
    <div class="body stack" style="gap:12px">
      <dl class="kv"><dt>Milepost</dt><dd>${w.milepost != null ? esc(num(w.milepost, 2)) : `<span class="none">—</span>`}${w.subdivision ? ` <span class="muted">· ${esc(w.subdivision)}</span>` : ""}</dd>
        <dt>Position</dt><dd>${pos}</dd>
        <dt>Layout</dt><dd>${layoutHtml(w)}</dd>
        <dt>Last heard</dt><dd>${w.last_ms != null ? `${esc(ago(w.last_ms, now))} ${srcChip("itc", v.itcLive)}` : `<span class="none">not heard</span>`}</dd>
        <dt>State since</dt><dd>${esc(when(w.since_ms, now))} · ${esc(num(w.changes ?? 0, 0))} changes kept</dd></dl>
      ${sigRows ? `<div><div class="muted sec">Signals ${v.itcLive ? "now" : "(last known)"}</div><table><tbody>${sigRows}</tbody></table></div>` : ""}
      ${sws ? `<div><div class="muted sec">Switches</div><table><tbody>${sws}</tbody></table></div>` : ""}
      <div><div class="muted sec">Trains that passed${rangeLabel ? ` · ${esc(rangeLabel)}` : ""}${late ? ` · ${late} late block clear${late > 1 ? "s" : ""} (◌: hours after the head, not the rear)` : ""}</div>${passedHtml(passed, v, { now })}</div>
      <div><div class="muted sec">Changes${rangeLabel ? ` · ${esc(rangeLabel)}` : ""}, newest first</div>${changes ? `<div class="scroll ws-changes"><table><tbody>${changes}</tbody></table></div>` : `<p class="muted">No change in this range.</p>`}</div>
    </div></section>`;
}
