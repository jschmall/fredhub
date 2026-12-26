// The station's line on the Live page (docs/technical/web-ui.md, "Live", A7): train bands along the
// line on the map, the line diagram (mileposts left to right, signals facing each way above and
// below the track, trains as bars from rear to head), and which of them the live decoders allow.
// Pure: no DOM, no Leaflet, no fetch. `line` is a /api/itc/line response; trains are
// /api/trains/active records (position.mp_cont, rear_position.mp_cont, position.rising_mileposts).

import { esc, num, stationName, tip } from "./fmt.js";
import { SIGNALS, cap, count, signalClass } from "./words.js";

/** A train whose length is not known yet is drawn this long behind its head, dashed. */
export const STUB_MI = 0.3;

/** Whether the response has a line to draw. */
export const hasLine = (line) => !!(line && line.line && Array.isArray(line.waysides) && line.waysides.length >= 2);

/** The lines that the station is on, the nearest first: a /api/itc/line response and its `more`. */
export const linesOf = (r) => [r, ...(r?.more || [])].filter(hasLine);

const sameLine = (a, b) => a?.railroad === b?.railroad && a?.line === b?.line;
/** The trains on this line: a mile marker of one line is another place on the next. */
export const trainsOn = (line, trains) => (trains || []).filter((t) => !t.line || sameLine(t.line, line?.line));

/** The name of a line: the subdivision of its signal sites, else its number. */
export const lineName = (line) => line?.line?.name || `Line ${line?.line?.line}`;

/** Where the station is on each of its lines, for setPlace: from /api/config and a /api/itc/line response. */
export function stationPlace(cfg, resp) {
  const near = linesOf(resp);
  const cont = (l) => near.find((n) => sameLine(n.line, l))?.station?.mp_cont;
  return {
    mp: cfg?.line?.station_milepost ?? resp?.station?.milepost,
    cont: resp?.station?.mp_cont,
    lines: (cfg?.lines || []).filter((l) => l.station_milepost != null)
      .map((l) => ({ railroad: l.railroad, line: l.line, mp: l.station_milepost, cont: cont(l) })),
  };
}

/** The direction names of the station's lines (/api/config), the nearest line first; else south and north. */
export function directionNames(cfg) {
  const near = [cfg?.line, ...(cfg?.lines || []).filter((l) => l.station_milepost != null)].filter(Boolean);
  const names = near.flatMap((l) => [l.falling, l.rising]).filter(Boolean);
  return names.length ? [...new Set(names)] : ["south", "north"];
}

/** Why there is no line, in words for the page (the Receivers page tells what to configure). */
export function noLineWhy(line) {
  return {
    no_line_data: "fredhub has no rail information for this line.",
    no_station: "The position of the receiver is not configured.",
    no_wayside_positions: "fredhub does not have the position of a signal site near the receiver.",
  }[line?.reason] || "fredhub cannot read the data of this rail line now.";
}
export const noLineText = (line) => `No map and no track diagram. ${noLineWhy(line)}`;

/** "northbound trains": the trains that signals facing `rising` or `falling` are for. */
export const trainsFor = (line, facing) => {
  const n = line?.[facing];
  return n ? `${n}bound trains` : `trains to the ${facing === "rising" ? "higher" : "lower"} mile markers`;
};

/** The key of the signal colors, with the meaning of each in a text box. `keys`: which to show, `more`: other entries. */
export const signalKey = (keys = ["clear", "approach", "diverging", "restricting", "stop", "dark", "unknown"], more = "") =>
  `<div class="sig-key">${keys.map((k) => `<span${tip(SIGNALS[k].text, { word: "signal" })}><span class="asp ${k}"></span>${SIGNALS[k].label}</span>`).join("")}${more}</div>`;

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
export const MAP_KEY = ["clear", "approach", "restricting", "stop", "dark", "unknown"].map((k) => [k, SIGNALS[k].label]);
export const MAP_KEY_BASE = "Radio tower";

// ---------------------------------------------------------------- geometry

/** Waysides with a position, in milepost order: [{ c, lat, lon }]. */
export function linePoints(line) {
  return (line?.waysides || [])
    .filter((w) => w.mp_cont != null && w.lat != null && w.lon != null)
    .map((w) => ({ c: w.mp_cont, lat: w.lat, lon: w.lon }))
    .sort((a, b) => a.c - b.c);
}

// ---- along the OSM rail (#5): between two waysides the line follows the railway ways of
// /api/tracks, not a straight chord. Routing prefers main line over sidings, yards and spurs.

/** A wayside further than this from any OSM rail is joined to its neighbour by a straight segment. */
export const SNAP_M = 300;
const M_PER_DEG = 111_320;

function costOf(l) {
  const s = l.service || "";
  if (s === "yard" || s === "spur" || s === "crossover") return 4;
  if (s === "siding") return 2;
  return 1;
}

/** Graph of the OSM rail ways: vertices shared by ways (same coordinates) join them. */
export function railGraph(lines) {
  const key = (p) => `${p[0].toFixed(7)},${p[1].toFixed(7)}`;
  const ids = new Map(), ll = [], adj = [], segs = [];
  const id = (p) => {
    const k = key(p);
    let i = ids.get(k);
    if (i == null) { i = ll.length; ids.set(k, i); ll.push([p[0], p[1]]); adj.push([]); }
    return i;
  };
  for (const l of lines || []) {
    const c = l.coords || [], w = costOf(l);
    for (let i = 1; i < c.length; i++) {
      const a = id(c[i - 1]), b = id(c[i]);
      if (a === b) continue;
      const d = distM(ll[a], ll[b]);
      adj[a].push([b, d * w]); adj[b].push([a, d * w]);
      segs.push([a, b, w]);
    }
  }
  return { ll, adj, segs, onSeg: new Map() };
}

/** Metres between two [lat, lon] (local flat approximation: fine within a few tens of km). */
export function distM(a, b) {
  const k = Math.cos(((a[0] + b[0]) / 2) * Math.PI / 180);
  const dy = (b[0] - a[0]) * M_PER_DEG, dx = (b[1] - a[1]) * M_PER_DEG * k;
  return Math.hypot(dx, dy);
}

/** Put [lat, lon] onto the nearest segment of the graph as a new vertex; null when further than SNAP_M. */
function snap(g, p) {
  const k = Math.cos((p[0] * Math.PI) / 180);
  let best = null;
  for (let n = 0; n < g.segs.length; n++) {
    const [a, b, w] = g.segs[n];
    const A = g.ll[a], B = g.ll[b];
    const ax = (A[1] - p[1]) * k, ay = A[0] - p[0], bx = (B[1] - p[1]) * k, by = B[0] - p[0];
    const dx = bx - ax, dy = by - ay, l2 = dx * dx + dy * dy;
    const t = l2 > 0 ? Math.min(1, Math.max(0, -(ax * dx + ay * dy) / l2)) : 0;
    const d = Math.hypot(ax + t * dx, ay + t * dy) * M_PER_DEG;
    if (!best || d < best.d) best = { d, a, b, w, t, n };
  }
  if (!best || best.d > SNAP_M) return null;
  const A = g.ll[best.a], B = g.ll[best.b];
  const q = [A[0] + best.t * (B[0] - A[0]), A[1] + best.t * (B[1] - A[1])];
  const i = g.ll.length;
  g.ll.push(q); g.adj.push([]);
  // joined to the segment's ends and to other waysides snapped onto the same segment
  const on = g.onSeg.get(best.n) || [];
  for (const j of [best.a, best.b, ...on]) {
    const d = distM(q, g.ll[j]) * best.w;
    g.adj[i].push([j, d]); g.adj[j].push([i, d]);
  }
  g.onSeg.set(best.n, [...on, i]);
  return i;
}

/** Cheapest path from vertex s to t (Dijkstra, binary heap), given up past `limit`; [ids] or null. */
function route(g, s, t, limit) {
  const dist = new Map([[s, 0]]), prev = new Map(), heap = [[0, s]];
  const push = (x) => { heap.push(x); let i = heap.length - 1; while (i > 0) { const p = (i - 1) >> 1; if (heap[p][0] <= heap[i][0]) break; [heap[p], heap[i]] = [heap[i], heap[p]]; i = p; } };
  const pop = () => {
    const top = heap[0], last = heap.pop();
    if (heap.length) {
      heap[0] = last;
      let i = 0;
      for (;;) {
        const l = 2 * i + 1, r = l + 1;
        let m = i;
        if (l < heap.length && heap[l][0] < heap[m][0]) m = l;
        if (r < heap.length && heap[r][0] < heap[m][0]) m = r;
        if (m === i) break;
        [heap[m], heap[i]] = [heap[i], heap[m]]; i = m;
      }
    }
    return top;
  };
  while (heap.length) {
    const [d, u] = pop();
    if (d > (dist.get(u) ?? Infinity)) continue;
    if (d > limit) return null;
    if (u === t) {
      const path = [t];
      while (path[path.length - 1] !== s) path.push(prev.get(path[path.length - 1]));
      return path.reverse();
    }
    for (const [v, w] of g.adj[u]) {
      const nd = d + w;
      if (nd < (dist.get(v) ?? Infinity)) { dist.set(v, nd); prev.set(v, u); push([nd, v]); }
    }
  }
  return null;
}

/**
 * The line's points (linePoints) with the OSM rail between neighbouring waysides: the points
 * in between get a continuous milepost by distance along the rail. A pair stays a straight
 * segment when a wayside is not near a rail or the route is far longer than the chord.
 */
export function railPoints(pts, lines) {
  if (!pts || pts.length < 2 || !lines?.length) return pts || [];
  const g = railGraph(lines);
  if (!g.segs.length) return pts;
  const at = pts.map((p) => snap(g, [p.lat, p.lon]));
  // a wayside near a rail is drawn on it (its imported position is off by its position error)
  const on = (p, j) => (j == null ? p : { c: p.c, lat: g.ll[j][0], lon: g.ll[j][1] });
  const out = [on(pts[0], at[0])];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1], b = pts[i], sa = at[i - 1], sb = at[i];
    const chord = distM([a.lat, a.lon], [b.lat, b.lon]);
    const path = sa != null && sb != null && sa !== sb ? route(g, sa, sb, 4 * (2 * chord + 1000)) : null;
    if (path) {
      const ll = path.map((j) => g.ll[j]);
      const cum = [0];
      for (let j = 1; j < ll.length; j++) cum.push(cum[j - 1] + distM(ll[j - 1], ll[j]));
      const len = cum[cum.length - 1];
      if (len > 0 && len <= 2 * chord + 1000) {
        for (let j = 1; j < ll.length - 1; j++) out.push({ c: a.c + ((b.c - a.c) * cum[j]) / len, lat: ll[j][0], lon: ll[j][1] });
      }
    }
    out.push(on(b, sb));
  }
  return out;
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
  return signalClass(sig.aspect);
}

/** The most restrictive aspect of the signals facing one way (null when none faces that way). */
export function sideAspect(w, facing) {
  const sigs = (w.signals || []).filter((s) => s.facing === facing);
  if (!sigs.length) return null;
  return sigs.map(aspectClass).reduce((a, b) => (RANK[b] > RANK[a] ? b : a));
}

/** The direction of signal `n` of a site that had no signals yet: its own one from the import, else the rule of the line. */
const importedFacing = (line, w, n) => (w.signal_directions || []).find((d) => d.n === n)?.facing
  || ((n === 1) === (line.line?.first_signal === "rising") ? "rising" : "falling");

/** Apply a `wayside` live message to the line: new codes for its signals, in device order. */
export function applyWayside(line, m) {
  const w = (line?.waysides || []).find((x) => x.wiu === m?.wiu);
  if (!w || !Array.isArray(m.devices)) return false;
  const sigs = m.devices.filter((d) => d.device === "signal");
  sigs.forEach((d, i) => {
    const s = w.signals[i] || (w.signals[i] = { n: i + 1, facing: importedFacing(line, w, i + 1) });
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
export function xOf(range, c, flip = false, w = DIAGRAM.w) {
  const { pad } = DIAGRAM;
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

/** The name of a signal site: its own name (a control point), else "Mile 246.1". */
export const siteName = (w) => { const n = String(w.name || "").trim(); return n && !/^intermediate\b/i.test(n) ? n : w.milepost != null ? `Mile ${num(w.milepost, 1)}` : `Signal site ${w.wiu}`; };
const sigText = (w, facing, line) => {
  const sigs = (w.signals || []).filter((s) => s.facing === facing);
  const each = sigs.map((s) => `Signal ${s.n}: ${SIGNALS[aspectClass(s)].label}.`).join(" ");
  return `${siteName(w)}. For ${trainsFor(line.line, facing)}. ${each}`;
};

/**
 * The line diagram as SVG. `trains`: active trains to draw (the page leaves out hidden ones);
 * `w`: the width in pixels; `label(t)`: the text beside a bar ("XR 4417 · 47 mph"); `flip`: rising mileposts to the left.
 */
export function diagramSvg(line, trains, { label = () => "", flip = false, stationLabel = "the receiver", w = DIAGRAM.w } = {}) {
  const range = diagramRange(line);
  if (!range) return "";
  const { h, pad, track, up, down } = DIAGRAM;
  const x = (c) => xOf(range, c, flip, w);
  const names = { rising: line.line?.rising || "rising", falling: line.line?.falling || "falling" };
  const out = [];
  out.push(`<line class="ld-track" x1="${pad}" x2="${w - pad}" y1="${track}" y2="${track}"/>`);
  for (const c of ticks(range)) {
    out.push(`<text class="ld-mp" x="${x(c).toFixed(1)}" y="${h - 6}" text-anchor="middle">${c === ticks(range)[0] ? "Mile " : ""}${num(signedMp(line, c), 0)}</text>`);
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
    if (r) parts.push(sym(r, vx, up, sigText(v, "rising", line)));
    if (f) parts.push(sym(f, vx, down, sigText(v, "falling", line)));
    if (!r && !f) parts.push(`<circle class="a-none" cx="${vx.toFixed(1)}" cy="${track}" r="3"><title>${esc(siteName(v))}</title></circle>`);
    // labels where there is room: a control point's name, else the milepost
    const t = waysideLabel(v);
    const half = t.length * 3.1 + 4; // ~6 px a character at 11 px
    if (vx - half >= lastLabel) {
      parts.push(`<text class="ld-ws" x="${vx.toFixed(1)}" y="30" text-anchor="middle">${esc(t)}</text>`);
      lastLabel = vx + half;
    }
    out.push(`<g class="ld-wayside" data-wiu="${esc(v.wiu)}">${parts.join("")}</g>`);
  }
  const here = trainsOn(line, trains);
  for (const t of here) {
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
    // the label beside the rear end, away from where the train is going; where it does not fit, beside the front
    const len = lbl.length * 6.6, before = bx - 6 - len >= 0, after = bx + bw + 6 + len <= w;
    const left = toRight ? before || bx + bw + 16 + len > w : !after && bx - 16 - len >= 0;
    const lx = left ? bx - (toRight ? 6 : 16) : bx + bw + (toRight ? 16 : 6);
    out.push(`<g class="${cls}" data-id="${esc(t.id)}"><title>${esc(lbl)}${s.stub ? " · Length unknown" : ""}</title>`
      + `<rect x="${bx.toFixed(1)}" y="${y + 3}" width="${bw.toFixed(1)}" height="10" rx="3"/><path d="${arrow}"/>${err}`
      + (lbl ? `<text class="ld-lbl" x="${lx.toFixed(1)}" y="${y + 12}" text-anchor="${left ? "end" : "start"}">${esc(lbl)}</text>` : "")
      + `</g>`);
  }
  const lr = flip ? [names.rising, names.falling] : [names.falling, names.rising];
  const aria = `Track diagram, mile ${num(signedMp(line, range.from), 0)} to mile ${num(signedMp(line, range.to), 0)}. ${count(ws.length, "signal site")} and ${count(here.length, "train")}.`;
  return `<svg class="ld" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="${esc(aria)}">`
    + `<text class="ld-dir" x="${pad}" y="12">◀ ${esc(cap(lr[0]))}</text><text class="ld-dir" x="${w - pad}" y="12" text-anchor="end">${esc(cap(lr[1]))} ▶</text>`
    + out.join("") + `</svg>`;
}

/** The header line of the diagram card: "Mile 232 to mile 262. The dashed line is Hilltop." */
export function diagramSub(line, { flip = false } = {}) {
  const r = diagramRange(line);
  if (!r) return "";
  const ends = flip ? [r.to, r.from] : [r.from, r.to];
  const st = line.station?.mp_cont;
  return `Mile ${num(signedMp(line, ends[0]), 0)} to mile ${num(signedMp(line, ends[1]), 0)}.${st != null && st >= r.from && st <= r.to ? ` The dashed line is ${stationName()}.` : ""}`;
}

/** Which signals are above and below the track. */
export const diagramSides = (line) => `Upper signals: for ${trainsFor(line?.line, "rising")}. Lower signals: for ${trainsFor(line?.line, "falling")}.`;
