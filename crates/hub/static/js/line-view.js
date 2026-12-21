// The station's line on the Live page (docs/ui-design.md, "Live", A7): train bands along the
// line on the map, the line diagram (mileposts left to right, signals facing each way above and
// below the track, trains as bars from rear to head), and which of them the live decoders allow.
// Pure: no DOM, no Leaflet, no fetch. `line` is a /api/itc/line response; trains are
// /api/trains/active records (position.mp_cont, rear_position.mp_cont, position.rising_mileposts).

import { esc, num, withStation } from "./fmt.js";

/** A train whose length is not known yet is drawn this long behind its head, dashed. */
export const STUB_MI = 0.3;

/** Whether the response has a line to draw. */
export const hasLine = (line) => !!(line && line.line && Array.isArray(line.waysides) && line.waysides.length >= 2);

/** Why there is no line, in words for the page. */
export function noLineText(line) {
  const why = {
    no_line_data: "no line data imported (lines.tsv and waysides-import.tsv go in through the import API)",
    no_station: "the station position is not set (FREDHUB_LAT / FREDHUB_LON)",
    no_wayside_positions: withStation("no imported wayside has a position near the station"),
  }[line?.reason] || "the line data could not be read";
  return `${withStation("The map and the line diagram need the station's line")}: ${why}. Showing the table view.`;
}

/**
 * What the Live page shows now. The map and train cards: full view (ITC, EOT and HOT live) with a
 * line. The line diagram: ITC live with a line, in either view (open question 2). Without a line
 * the page stays in the table view and says why.
 */
export function layout(src, line) {
  const itc = src.isLive("itc");
  const lineOk = hasLine(line);
  const full = src.fullView() && lineOk;
  return {
    full,
    map: full,
    diagram: itc && lineOk,
    note: src.fullView() && !lineOk && line ? noLineText(line) : null,
  };
}

/** The map key, one line in this order (#7): aspect class and label, then the ITC base symbol. */
export const MAP_KEY = [["clear", "Proceed"], ["approach", "Approach"], ["restricting", "Restricting"], ["stop", "Stop"], ["dark", "Dark"], ["unknown", "Unknown"]];
export const MAP_KEY_BASE = "ITC Base";

// ---------------------------------------------------------------- geometry

/** Waysides with a position, in milepost order: [{ c, lat, lon }]. */
export function linePoints(line) {
  return (line?.waysides || [])
    .filter((w) => w.mp_cont != null && w.lat != null && w.lon != null)
    .map((w) => ({ c: w.mp_cont, lat: w.lat, lon: w.lon }))
    .sort((a, b) => a.c - b.c);
}

/** [lat, lon] at continuous milepost c: linear between the waysides on either side, held at the ends. */
export function latLonAt(pts, c) {
  if (!pts.length) return null;
  if (c <= pts[0].c) return [pts[0].lat, pts[0].lon];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1], b = pts[i];
    if (c <= b.c) {
      const f = b.c > a.c ? (c - a.c) / (b.c - a.c) : 0;
      return [a.lat + f * (b.lat - a.lat), a.lon + f * (b.lon - a.lon)];
    }
  }
  const z = pts[pts.length - 1];
  return [z.lat, z.lon];
}

/** Head and rear of an active train (continuous mileposts), or null without a position. */
export function trainSpan(t) {
  const p = t?.position;
  if (p?.mp_cont == null) return null;
  const rising = !!p.rising_mileposts;
  const rear = t.rear_position?.mp_cont;
  return {
    head: p.mp_cont,
    rear: rear ?? p.mp_cont - (rising ? 1 : -1) * STUB_MI,
    stub: rear == null,
    rising,
    err: p.error_mi ?? 0,
    method: p.method || null,
  };
}

/** The band from rear to head along the line: [[lat, lon], ...] with the wayside points in between. */
export function bandPoints(pts, span) {
  if (!span || pts.length < 2) return [];
  const { head, rear } = span;
  const lo = Math.min(head, rear), hi = Math.max(head, rear);
  const mid = pts.filter((p) => p.c > lo && p.c < hi);
  if (head < rear) mid.reverse(); // from the rear towards the head
  return [latLonAt(pts, rear), ...mid.map((p) => [p.lat, p.lon]), latLonAt(pts, head)];
}

/** Compass bearing (degrees) the head moves along, for the arrow on the map. */
export function headBearing(pts, span) {
  if (!span || pts.length < 2) return 0;
  const d = span.rising ? 1 : -1;
  const a = latLonAt(pts, span.head - d * 0.05), b = latLonAt(pts, span.head + d * 0.05);
  const dy = b[0] - a[0], dx = (b[1] - a[1]) * Math.cos((a[0] * Math.PI) / 180);
  return ((Math.atan2(dx, dy) * 180) / Math.PI + 360) % 360;
}

/** The milepost as signed on the line from a continuous one (inverse of the equations). */
export function signedMp(line, c) {
  const eq = line?.line?.equations || [];
  const cont = (mp) => eq.filter((e) => mp >= e.ahead).reduce((x, e) => x - (e.ahead - e.back), mp);
  let best = null;
  for (const e of eq) {
    const ca = cont(e.ahead);
    if (ca <= c && (!best || ca > best.ca)) best = { ca, ahead: e.ahead };
  }
  return best ? best.ahead + (c - best.ca) : c;
}

// ---------------------------------------------------------------- signals

const RANK = { none: 0, dark: 1, unknown: 1, clear: 2, diverging: 3, approach: 4, restricting: 5, stop: 6 };

/** Aspect class of one signal (the aspect colours and shapes of the design). */
export function aspectClass(sig) {
  if (!sig || sig.code == null) return "none";
  const a = String(sig.aspect || "");
  if (a === "clear") return "clear";
  if (a === "approach" || a === "middle") return "approach";
  if (a === "diverging" || a.startsWith("diverging")) return "diverging";
  if (a === "restricting") return "restricting";
  if (a === "stop") return "stop";
  if (a === "dark") return "dark";
  return "unknown";
}

/** The most restrictive aspect of the signals facing one way (null when none faces that way). */
export function sideAspect(w, facing) {
  const sigs = (w.signals || []).filter((s) => s.facing === facing);
  if (!sigs.length) return null;
  return sigs.map(aspectClass).reduce((a, b) => (RANK[b] > RANK[a] ? b : a));
}

/** Apply a `wayside` live message to the line: new codes for its signals, in device order. */
export function applyWayside(line, m) {
  const w = (line?.waysides || []).find((x) => x.wiu === m?.wiu);
  if (!w || !Array.isArray(m.devices)) return false;
  const sigs = m.devices.filter((d) => d.device === "signal");
  sigs.forEach((d, i) => {
    const s = w.signals[i] || (w.signals[i] = { n: i + 1, facing: w.signals[0]?.facing === "rising" ? "falling" : "rising" });
    s.code = d.code ?? null;
    s.aspect = d.aspect ?? null;
    s.c = d.c ?? null;
  });
  w.switches = m.devices.filter((d) => d.device === "switch").map((d, i) => ({ n: i + 1, state: d.state ?? null, bits: d.bits ?? null }));
  w.since_ms = m.ms ?? w.since_ms;
  w.last_ms = m.ms ?? w.last_ms;
  return true;
}

// ---------------------------------------------------------------- the line diagram

export const DIAGRAM = { w: 1300, h: 176, pad: 46, track: 88, up: 56, down: 120 };

/** The diagram's milepost range: the station ± the approach distance, within the waysides. */
export function diagramRange(line) {
  const ws = (line?.waysides || []).filter((w) => w.mp_cont != null);
  if (ws.length < 2) return null;
  const st = line.station?.mp_cont ?? (ws[0].mp_cont + ws[ws.length - 1].mp_cont) / 2;
  const r = line.approach_max_mi || 15;
  const from = Math.max(Math.min(...ws.map((w) => w.mp_cont)), st - r);
  const to = Math.min(Math.max(...ws.map((w) => w.mp_cont)), st + r);
  return to > from ? { from, to } : null;
}

/** x of a continuous milepost: falling mileposts to the left, rising to the right (`flip` swaps). */
export function xOf(range, c, flip = false) {
  const { w, pad } = DIAGRAM;
  const f = (c - range.from) / (range.to - range.from);
  return pad + (flip ? 1 - f : f) * (w - 2 * pad);
}

/** Milepost ticks: a round step giving at most 8 labels. */
export function ticks(range) {
  const span = range.to - range.from;
  const step = [1, 2, 5, 10, 20, 50].find((s) => span / s <= 8) || 100;
  const out = [];
  for (let c = Math.ceil(range.from / step) * step; c <= range.to + 1e-9; c += step) out.push(c);
  return out;
}

function sym(cls, x0, y, title) {
  const t = `<title>${esc(title)}</title>`;
  const x = Math.round(x0 * 10) / 10;
  switch (cls) {
    case "stop": return `<rect class="a-stop" x="${x - 6}" y="${y - 6}" width="12" height="12" rx="2">${t}</rect>`;
    case "restricting": return `<rect class="a-restricting" x="${x - 5}" y="${y - 5}" width="10" height="10" transform="rotate(45 ${x} ${y})">${t}</rect>`;
    case "dark": return `<circle class="a-dark" cx="${x}" cy="${y}" r="5.5">${t}</circle>`;
    case "unknown": return `<circle class="a-unknown" cx="${x}" cy="${y}" r="5.5">${t}</circle>`;
    case "none": return `<circle class="a-none" cx="${x}" cy="${y}" r="5.5">${t}</circle>`;
    default: return `<circle class="a-${cls}" cx="${x}" cy="${y}" r="6">${t}</circle>`;
  }
}

/** A wayside's label on the diagram: its name when it has one of its own (a control point), else its milepost. */
export function waysideLabel(w) {
  const n = String(w.name || "").trim();
  return n && !/^intermediate\b/i.test(n) ? n.slice(0, 14) : num(w.milepost, 1);
}

const sigText = (w, facing, names) => {
  const sigs = (w.signals || []).filter((s) => s.facing === facing);
  const each = sigs.map((s) => `signal ${s.n}: ${s.code == null ? "not heard" : s.aspect || `code ${s.code}`}`).join(", ");
  return `${w.name || `MP ${num(w.milepost, 1)}`} · facing ${names[facing]} · ${each}`;
};

/**
 * The line diagram as SVG. `trains`: active trains to draw (the page leaves out hidden ones);
 * `label(t)`: the text beside a bar ("XR 4417 · 47 mph"); `flip`: rising mileposts to the left.
 */
export function diagramSvg(line, trains, { label = () => "", flip = false, stationLabel = "station" } = {}) {
  const range = diagramRange(line);
  if (!range) return "";
  const { w, h, pad, track, up, down } = DIAGRAM;
  const x = (c) => xOf(range, c, flip);
  const names = { rising: line.line?.rising || "rising", falling: line.line?.falling || "falling" };
  const out = [];
  out.push(`<line class="ld-track" x1="${pad}" x2="${w - pad}" y1="${track}" y2="${track}"/>`);
  for (const c of ticks(range)) {
    out.push(`<text class="ld-mp" x="${x(c).toFixed(1)}" y="${h - 6}" text-anchor="middle">${c === ticks(range)[0] ? "MP " : ""}${num(signedMp(line, c), 0)}</text>`);
  }
  const st = line.station?.mp_cont;
  if (st != null && st >= range.from && st <= range.to) {
    const sx = x(st).toFixed(1);
    out.push(`<line class="ld-station" x1="${sx}" x2="${sx}" y1="18" y2="${h - 22}"/>`
      + `<text class="ld-st" x="${(+sx + 5).toFixed(1)}" y="${h - 24}">${esc(stationLabel)}</text>`);
  }
  const ws = (line.waysides || []).filter((v) => v.mp_cont != null && v.mp_cont >= range.from - 1e-9 && v.mp_cont <= range.to + 1e-9);
  let lastLabel = -Infinity;
  for (const v of flip ? [...ws].reverse() : ws) {
    const vx = x(v.mp_cont);
    const parts = [];
    const r = sideAspect(v, "rising"), f = sideAspect(v, "falling");
    if (r) parts.push(sym(r, vx, up, sigText(v, "rising", names)));
    if (f) parts.push(sym(f, vx, down, sigText(v, "falling", names)));
    if (!r && !f) parts.push(`<circle class="a-none" cx="${vx.toFixed(1)}" cy="${track}" r="3"><title>${esc(v.name || v.wiu)}</title></circle>`);
    // labels where there is room: a control point's name, else the milepost
    const t = waysideLabel(v);
    const half = t.length * 3 + 4; // ~6 px a character at 10.5 px
    if (vx - half >= lastLabel) {
      parts.push(`<text class="ld-ws" x="${vx.toFixed(1)}" y="30" text-anchor="middle">${esc(t)}</text>`);
      lastLabel = vx + half;
    }
    out.push(`<g class="ld-wayside" data-wiu="${esc(v.wiu)}">${parts.join("")}</g>`);
  }
  for (const t of trains || []) {
    const s = trainSpan(t);
    if (!s) continue;
    const lo = Math.max(range.from, Math.min(s.head, s.rear)), hi = Math.min(range.to, Math.max(s.head, s.rear));
    if (hi < range.from || lo > range.to || hi < lo) continue;
    const toRight = s.rising !== flip; // the head is on the right end
    const y = s.rising ? track - 19 : track + 3; // rising trains above the track, falling below
    const x1 = x(flip ? hi : lo), x2 = x(flip ? lo : hi);
    const bx = Math.min(x1, x2), bw = Math.max(Math.abs(x2 - x1), 4);
    const hx = x(Math.min(range.to, Math.max(range.from, s.head)));
    const cls = `ld-train st-${esc(t.state || "heard")}${s.stub ? " stub" : ""}`;
    const arrow = toRight ? `M${hx.toFixed(1)} ${y} l10 8 l-10 8z` : `M${hx.toFixed(1)} ${y} l-10 8 l10 8z`;
    const err = s.err > 0 ? `<line class="ld-err" x1="${x(Math.max(range.from, s.head - s.err)).toFixed(1)}" x2="${x(Math.min(range.to, s.head + s.err)).toFixed(1)}" y1="${y + 8}" y2="${y + 8}"/>` : "";
    const lbl = label(t);
    // the label beside the rear end, away from where the train is going
    const lx = toRight ? bx - 6 : bx + bw + 6;
    out.push(`<g class="${cls}" data-id="${esc(t.id)}"><title>${esc(lbl)}${s.stub ? " · length not known yet" : ""}</title>`
      + `<rect x="${bx.toFixed(1)}" y="${y + 3}" width="${bw.toFixed(1)}" height="10" rx="3"/><path d="${arrow}"/>${err}`
      + (lbl ? `<text class="ld-lbl" x="${lx.toFixed(1)}" y="${y + 12}" text-anchor="${toRight ? "end" : "start"}">${esc(lbl)}</text>` : "")
      + `</g>`);
  }
  const lr = flip ? [names.rising, names.falling] : [names.falling, names.rising];
  const aria = `Line diagram, MP ${num(signedMp(line, range.from), 0)} to ${num(signedMp(line, range.to), 0)}: ${ws.length} waysides, ${(trains || []).length} trains`;
  return `<svg class="ld" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="${esc(aria)}">`
    + `<text class="ld-dir" x="${pad}" y="12">◀ ${esc(lr[0])}</text><text class="ld-dir" x="${w - pad}" y="12" text-anchor="end">${esc(lr[1])} ▶</text>`
    + out.join("") + `</svg>`;
}

/** The header line of the diagram card: what is above and below the track. */
export function diagramSub(line, { flip = false } = {}) {
  const r = diagramRange(line);
  if (!r) return "";
  const n = line.line || {};
  const ends = flip ? [r.to, r.from] : [r.from, r.to];
  return `MP ${num(signedMp(line, ends[0]), 0)}–${num(signedMp(line, ends[1]), 0)} · signals above face ${esc(n.rising || "rising")}, below face ${esc(n.falling || "falling")}`;
}
