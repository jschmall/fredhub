// The Playback page (#/playback) without the DOM: where each train was at a time, what the signals
// showed, and the HTML of the list, the track diagram and the time strip. `r` is a /api/playback answer.
//
// The rules for a place (docs/technical/web-ui.md, "Playback"):
// - It is measured only at a signal site, at a time that is well known.
// - Between two sites it is an estimate at constant speed, and it is marked as one.
// - There is none before the first site or after the last one, and none for the rear without rear times.

import { CONF_WORD, esc, fmtHm, fmtTime, num, stationName } from "./fmt.js";
import { bandPoints, latLonAt, headBearing, signedMp, siteName, ticks, trainsFor } from "./line-view.js";
import { RECEIVERS, SIGNALS, bound, cap, count, trainPhrase } from "./words.js";

/** The time error of a train at a signal site (ms): a site repeats its state every 4 seconds. */
export const AT_SITE_MS = 4_000;
/** A site sends its state about every 15 minutes. After two times of silence the state is not known. */
export const SILENT_MS = 30 * 60_000;
/** How many times faster than real time. */
export const SPEEDS = [1, 10, 60, 300];

// ---------------------------------------------------------------- places

/** The answer with what the page looks up often: sites by ID, and each train with the miles of its points. */
export function prepare(r) {
  const sites = new Map((r.waysides || []).map((w) => [w.wiu, w]));
  const withMiles = (list) => (list || []).map((p) => ({ ...p, c: sites.get(p.wiu)?.mp_cont ?? null }));
  const trains = (r.trains || []).map((t) => {
    const points = withMiles(t.points);
    return { ...t, points, onScale: points.length > 0 && points.every((p) => p.c != null), rear: withMiles(t.rear).filter((p) => p.c != null) };
  });
  const from = r.data_from_ms == null ? r.until_ms : Math.min(r.until_ms, Math.max(r.since_ms, r.data_from_ms));
  return { ...r, sites, trains, from, to: r.until_ms };
}

/** The two points around `t`, or null outside the list: [before, after]; at a point, that one twice. */
function around(points, t) {
  if (!points.length || t < points[0].ms || t > points.at(-1).ms) return null;
  const i = points.findIndex((p) => p.ms >= t);
  return points[i].ms === t ? [points[i], points[i]] : [points[i - 1], points[i]];
}
const between = ([a, b], t) => (b.ms === a.ms ? b.c : a.c + ((t - a.ms) / (b.ms - a.ms)) * (b.c - a.c));

/**
 * Where a train was at `t`, or null when nothing shows it: `head` (continuous mile), `sure` (measured),
 * `a` and `b` (the points before and after; the same one at a site), `rising`, and `rear` when the rear is known.
 */
export function placeAt(train, t) {
  const pair = train.onScale ? around(train.points, t) : null;
  if (!pair) return null;
  const near = pair.filter((p) => p.sure && Math.abs(p.ms - t) <= AT_SITE_MS).sort((x, y) => Math.abs(x.ms - t) - Math.abs(y.ms - t))[0];
  const [a, b] = near ? [near, near] : pair;
  const head = near ? near.c : between(pair, t);
  const rising = train.points.at(-1).c >= train.points[0].c;
  const rp = around(train.rear, t);
  let rear = rp ? between(rp, t) : null;
  if (rear != null && (head - rear) * (rising ? 1 : -1) <= 0) rear = null; // the two times do not agree
  return { head, sure: !!near, a, b, rising, rear };
}

/** The receivers that heard the train at `t` ("itc": from its first to its last signal site). */
export const heardAt = (train, t) => (train.heard || []).filter((h) => t >= h.start_ms && t <= h.end_ms).map((h) => h.source);

/** The trains at `t`: with a place (`placed`: { train, place }) and heard without one (`listed`). */
export function trainsAt(p, t) {
  const placed = [], listed = [];
  for (const train of p.trains) {
    const place = placeAt(train, t);
    if (place) placed.push({ train, place });
    else if (heardAt(train, t).length) listed.push(train);
  }
  return { placed, listed };
}

/** No ITC message was stored at `t`. */
export const inGap = (p, t) => (p.itc_gaps || []).some(([a, b]) => t >= a && t < b);

/** What a site showed at `t`: the class of each side and of all signals. "none": not known at that time. */
export function signalsAt(p, site, t) {
  const none = { rising: null, falling: null, all: "none" };
  if (site.last_ms == null || t > site.last_ms + SILENT_MS || inGap(p, t)) return none;
  let hit = null;
  for (const s of site.states || []) { if (s[0] > t) break; hit = s; }
  return hit ? { rising: hit[1], falling: hit[2], all: hit[3] || "none" } : none;
}

// ---------------------------------------------------------------- the map

/** Whether an own map can show this line: two sites or more with miles and a position. */
export const canMap = (p) => [...p.sites.values()].filter((w) => w.mp_cont != null && w.lat != null && w.lon != null).length >= 2;

/** A place as coordinates on `pts` (the line, in mile order); null past the last site with a position. */
export function onMap(pts, place) {
  const lo = pts[0]?.c, hi = pts.at(-1)?.c;
  const inside = (c) => c >= lo && c <= hi;
  if (pts.length < 2 || !inside(place.head)) return null;
  const span = { head: place.head, rear: place.rear, rising: place.rising };
  const band = place.rear != null && inside(place.rear) ? bandPoints(pts, span) : [];
  return { at: latLonAt(pts, place.head), bearing: headBearing(pts, span), band };
}

/** Why there is no map, or null. `cfg`: /api/config. */
export function noMapWhy(p, cfg) {
  if (!p.line) return "fredhub did not hear a signal site yet, and no rail information is installed. Thus it does not know where trains were.";
  if (cfg?.map_off) return "The map is off in the settings.";
  if (!cfg?.map) return "The position of the receiver is not configured, so there is no map.";
  if (!p.line.line_data) return "fredhub has no rail information for this line. Thus it cannot show trains on a map.";
  if (!canMap(p)) return "fredhub does not know the positions of the signal sites on this line.";
  return null;
}

// ---------------------------------------------------------------- the list

/** The name of a train: its first locomotive, else its rear device, else its direction. */
export function trainLabel(t) {
  if (t.lead?.number) return `${String(t.lead.railroad || "").toUpperCase()} ${t.lead.number}`.trim();
  return t.unit_addr != null ? `Rear device ${t.unit_addr}` : t.class === "dpu_only" ? "Remote locomotives" : "Train";
}

const siteOf = (p, point) => siteName(p.sites.get(point.wiu) || { wiu: point.wiu });

/** The place in words. */
export const placeText = (p, place) => (place.a === place.b ? `At ${siteOf(p, place.a)}` : `Between ${siteOf(p, place.a)} and ${siteOf(p, place.b)}`);

/** Why a train that was heard has no place at `t`. */
export function noPlaceText(p, train, t) {
  const pts = train.points;
  if (!pts.length) return "No signal shows where this train was.";
  if (t < pts[0].ms) return `Before its first signal site, ${siteOf(p, pts[0])}.`;
  if (t > pts.at(-1).ms) return `After its last signal site, ${siteOf(p, pts.at(-1))}.`;
  const [a, b] = around(pts, t);
  return `${placeText(p, { a, b })}. fredhub does not know the mile markers of these sites.`;
}

export const MARK = {
  sure: `<span class="pb-mark sure">Measured</span>`,
  est: `<span class="pb-mark est">Estimated</span>`,
  none: `<span class="pb-mark none">No place</span>`,
};

function itemHtml(train, mark, text) {
  const c = train.lead?.number ? CONF_WORD[train.lead.confidence] : "";
  const dir = train.direction?.value ? bound(train.direction.value) : train.points.length ? trainPhrase(train.direction) : "";
  const more = [c, train.locos > 1 && train.lead?.number ? `${train.locos} locomotives` : "", dir].filter(Boolean).join(", ");
  return `<li><div class="pb-top"><a href="#/train/${encodeURIComponent(train.id)}">${esc(trainLabel(train))}</a>${more ? ` <span class="muted">${esc(more)}</span>` : ""}${mark}</div>`
    + `<div class="pb-text">${esc(text)}</div></li>`;
}

/** The trains at `t`, those with a place first. `now`: from trainsAt. `mapped(place)`: the map can show it. */
export function listHtml(p, now, t, { mapped = null } = {}) {
  const on = now.placed.map(({ train, place }) => itemHtml(train, place.sure ? MARK.sure : MARK.est,
    `${placeText(p, place)}.${mapped && !mapped(place) ? " The map does not have the position of this site." : ""}`));
  const off = now.listed.map((train) => {
    const by = heardAt(train, t).map((s) => RECEIVERS[s]?.one ?? s).join(", ");
    return itemHtml(train, MARK.none, `${noPlaceText(p, train, t)} Heard by: ${by}.`);
  });
  const part = (title, items) => (items.length ? `<h3>${title}</h3><ul>${items.join("")}</ul>` : "");
  if (!on.length && !off.length) return `<p class="muted">${inGap(p, t) ? "fredhub received no train-control radio (ITC) at this time." : "No train at this time."}</p>`;
  return part("On this line", on) + part("Heard, but no place at this time", off);
}

/** What the page does not show, one line for each. */
export function notes(p, { fmt = fmtHm } = {}) {
  const out = [];
  if (p.data_from_ms != null && p.data_from_ms > p.since_ms) out.push(`fredhub has data only from ${fmt(p.from)}.`);
  if (p.itc_gaps?.length) out.push("In the shaded parts of the time bar, fredhub received no train-control radio (ITC). Trains can be missing there.");
  const other = (p.other_lines || []).map((l) => `${l.label} (${count(l.trains, "train")})`);
  if (other.length) out.push(`Trains on other lines are not on this page: ${other.join(", ")}.`);
  const o = p.others || {};
  const n = Object.values(o).reduce((a, b) => a + b, 0);
  if (n) out.push(`${count(n, "record")} without a moving train ${n === 1 ? "is" : "are"} not on this page. The page Trains has them.`);
  if (p.truncated?.trains) out.push("There are too many trains for this page. The oldest trains are left out.");
  if (p.truncated?.signals) out.push("There are too many signal changes for this page. The oldest changes are left out.");
  return out;
}

// ---------------------------------------------------------------- time strip and track diagram

/** The parts of the time when a train was between its first and last signal site, joined where they touch. */
export function busy(p) {
  const all = p.trains.filter((t) => t.points.length > 1).map((t) => [Math.max(p.from, t.points[0].ms), Math.min(p.to, t.points.at(-1).ms)])
    .filter(([a, b]) => b > a).sort((x, y) => x[0] - y[0]);
  const out = [];
  for (const [a, b] of all) { if (out.length && a <= out.at(-1)[1]) out.at(-1)[1] = Math.max(out.at(-1)[1], b); else out.push([a, b]); }
  return out;
}

/** The strip under the slider: when trains were on the line, and when nothing was received. */
export function stripSvg(p) {
  const w = 1000, len = Math.max(1, p.to - p.from), x = (ms) => (((ms - p.from) / len) * w).toFixed(1);
  const bar = (cls, y, h) => ([a, b]) => `<rect class="${cls}" x="${x(a)}" y="${y}" width="${Math.max(1.5, x(b) - x(a)).toFixed(1)}" height="${h}"/>`;
  return `<svg class="pb-strip" viewBox="0 0 ${w} 14" preserveAspectRatio="none" aria-hidden="true">${(p.itc_gaps || []).map(bar("gap", 0, 14)).join("")}${busy(p).map(bar("busy", 3, 8)).join("")}</svg>`;
}

const sym = (cls, x, y) => (cls === "stop" ? `<rect class="a-stop" x="${x - 5}" y="${y - 5}" width="10" height="10" rx="1.5"/>`
  : cls === "restricting" ? `<rect class="a-restricting" x="${x - 4}" y="${y - 4}" width="8" height="8" transform="rotate(45 ${x} ${y})"/>`
    : `<circle class="a-${cls}" cx="${x}" cy="${y}" r="5"/>`);

/** The line as a straight line in mile order, with the signals and the trains at `t`. "" without two sites with miles. */
export function diagramSvg(p, now, t, w = 1200) {
  const ws = [...p.sites.values()].filter((v) => v.mp_cont != null).sort((a, b) => a.mp_cont - b.mp_cont);
  if (ws.length < 2 || ws.at(-1).mp_cont <= ws[0].mp_cont) return "";
  const pad = 40, mid = 74, from = ws[0].mp_cont, to = ws.at(-1).mp_cont;
  const x = (c) => +(pad + ((c - from) / (to - from)) * (w - 2 * pad)).toFixed(1);
  const out = [`<line class="ld-track" x1="${pad}" x2="${w - pad}" y1="${mid}" y2="${mid}"/>`];
  ticks({ from, to }).forEach((c, i) => out.push(`<text x="${x(c)}" y="142" text-anchor="middle">${i ? "" : "Mile "}${num(signedMp(p, c), 0)}</text>`));
  const st = p.line.station_mp_cont;
  if (st != null && st >= from && st <= to) out.push(`<line class="ld-station" x1="${x(st)}" x2="${x(st)}" y1="18" y2="126"/><text class="ld-st" x="${x(st) + 5}" y="126">${esc(stationName())}</text>`);
  for (const v of ws) {
    const s = signalsAt(p, v, t), vx = x(v.mp_cont);
    const side = (k) => (s[k] ? `For ${trainsFor(p.line, k)}: ${SIGNALS[s[k]].label}. ` : "");
    const shapes = s.rising || s.falling ? (s.rising ? sym(s.rising, vx, 38) : "") + (s.falling ? sym(s.falling, vx, 110) : "") : `<circle class="a-none" cx="${vx}" cy="${mid}" r="3"/>`;
    out.push(`<g><title>${esc(`${siteName(v)}. ${side("rising")}${side("falling")}`.trim())}</title>${shapes}</g>`);
  }
  for (const { train, place } of now.placed) {
    const hx = x(place.head), y = place.rising ? mid - 12 : mid + 12, d = place.rising ? 1 : -1;
    const tail = place.rear != null ? `<line class="pb-tail" x1="${x(place.rear)}" x2="${hx}" y1="${y}" y2="${y}"/>` : "";
    // the name is behind the train, or ahead of it where the end of the diagram would cut it off
    const name = `${trainLabel(train)}${place.sure ? "" : " (estimated)"}`;
    const end = place.rising ? hx > name.length * 7 : hx > w - name.length * 7;
    out.push(`<g class="pb-train ${place.sure ? "sure" : "est"}">${tail}<path d="M${hx} ${y - 7} l${10 * d} 7 l${-10 * d} 7z"/>`
      + `<text class="ld-lbl" x="${end ? hx - 8 : hx + 8}" y="${place.rising ? y - 9 : y + 18}" text-anchor="${end ? "end" : "start"}">${esc(name)}</text></g>`);
  }
  const names = [p.line.falling, p.line.rising].map((n) => esc(cap(n || "")));
  const aria = `Track diagram at ${fmtTime(t)}. ${count(ws.length, "signal site")} and ${count(now.placed.length, "train")}. The list has the same trains.`;
  return `<svg class="ld" viewBox="0 0 ${w} 148" width="100%" role="img" aria-label="${esc(aria)}"><text class="ld-dir" x="${pad}" y="12">◀ ${names[0]}</text>`
    + `<text class="ld-dir" x="${w - pad}" y="12" text-anchor="end">${names[1]} ▶</text>${out.join("")}</svg>`;
}

// ---------------------------------------------------------------- time

export const clampTime = (p, t) => Math.min(p.to, Math.max(p.from, Number.isFinite(t) ? t : p.from));
/** The time after `ms` of real time at a speed. A long pause of the browser counts as one second. */
export const step = (p, t, ms, speed) => clampTime(p, t + Math.min(1000, Math.max(0, ms)) * speed);
export const speedLabel = (s) => (s === 1 ? "Real time" : `${s}×`);
