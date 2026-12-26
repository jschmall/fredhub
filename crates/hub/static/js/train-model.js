// Train page (#/train/{id}): sections, tiles and the time-and-position chart of one record
// (docs/technical/web-ui.md, "Train"). Pure: no DOM, no fetch; tested with node (js-tests/train.test.mjs).
//
// The hide rule on this page (the Trains list's rule, for one record): a record from the past
// keeps what was recorded (open question 1), an active one follows the live decoders strictly.
// A decoder's section (and tile) is shown while that decoder is live, or, for a past record,
// while the record has a value from it (its chip then dashed). A section that
// is shown but has no value says why ("—" with the reason, the API's `none`, A5).

import { thin } from "./fit.js";
import { esc, num, fmtTime, fmtHm, fmtDate, fmtValue, fmtMph, fmtErr, noneMark, srcChip, disagreeBadge, dur, reasonText, LEGEND, MAX_LENGTH_MI, METHODS, stationName, term, tip, withStation } from "./fmt.js";
import { RECEIVERS, SIGNALS, cap, confidence, count, powerText, signalClass, shortSite, towards, trainPhrase, wordText } from "./words.js";
import { locosInOrder, roadHtml, stateBadge, stateOf } from "./live-model.js";
import { risingMileposts } from "./trains-model.js";

export const SOURCES = ["itc", "eot", "hot", "dpu"];

/** The record has a value from this decoder. */
export function recorded(r, s) {
  const src = r?.sources || [];
  if (s === "dpu") return r?.dpu != null || src.includes("dpu");
  if (s === "hot") return src.includes("hot") || (r?.hot_frames || 0) > 0;
  if (s === "eot") return src.includes("eot") || (r?.eot != null && r.eot.kind !== "polling");
  return src.includes(s);
}

/**
 * Which decoders' sections are shown: { itc: { show, live }, ... }. `store` is the source
 * store (isLive), `active` whether the record is active now (strict rule).
 */
export function visibility(r, store, active = !!r?.active) {
  const out = {};
  for (const s of SOURCES) {
    const live = store.isLive(s);
    out[s] = { show: live || (!active && recorded(r, s)), live };
  }
  return out;
}

/** Sections left out, for the "Not shown" line. */
export const hiddenSources = (vis) => SOURCES.filter((s) => !vis[s].show);

const why = (r, k, fallback) => noneMark(r?.none?.[k] || fallback);
const words = (s) => String(s ?? "").replace(/_/g, " ");
const plainRoad = (l) => (l.number ? `${String(l.railroad || "").toUpperCase()} ${l.number}` : `Locomotive with radio ID ${l.radio_id}`);
const mile = (w) => `Mile ${num(w.milepost, 1)}`;
const siteName = (w) => { const n = String(w.name || "").trim(); return n && !/^intermediate\b/i.test(n) ? n : w.milepost != null ? mile(w) : `Signal site ${w.wiu}`; };

/** Title of a record that is not a train. */
const CLASS_TITLE = { locos_only: "Locomotives without a train", polling: "Front device only", idle: "Rear device that does not move", dpu_only: "Remote locomotives only" };

// ---------------------------------------------------------------- hero and tiles

/** ◀ / ▶ and the direction's name, from the waysides (rising mileposts = ▶). */
export function dirArrow(r) {
  const rising = risingMileposts(r);
  return rising == null ? "" : rising ? "▶" : "◀";
}

/** The page title: "Southbound train", "Train, direction unknown", or what the record is. */
export const trainTitle = (r, vis) => CLASS_TITLE[r.class] || (vis.itc.show ? trainPhrase(r.direction) : "Train");

/** The state now, or what fredhub knows of a train from the past. */
export function stateLabel(r) {
  if (r.active?.state) return stateBadge(stateOf({ ...r, ...r.active }));
  if (r.class && r.class !== "train") return "";
  return `<span class="state heard">${esc(r.at_station?.head_ms != null || r.eot?.closest?.ms != null ? `Passed ${stationName()}` : `No time at ${stationName()}`)}</span>`;
}

export function heroHtml(r, vis, store) {
  const arrow = vis.itc.show && r.direction?.value ? dirArrow(r) : "";
  const l = vis.itc.show ? locosInOrder(r) : [];
  const chips = (r.sources || []).filter((s) => vis[s]?.show).map((s) => srcChip(s, store.isLive(s))).join(" ");
  return `<section class="card hero">
    ${arrow ? `<div class="dirbig" aria-hidden="true"><span>${arrow}</span></div>` : ""}
    <div><div class="who">${esc(trainTitle(r, vis))}</div>${l.length ? `<div class="more">${l.length > 1 ? "Locomotives" : "Locomotive"}: ${l.map((x) => roadHtml(x)).join(", ")}</div>` : ""}</div>
    <div class="right">${stateLabel(r)}
      <span>${chips} <span class="muted small">Train record ${esc(r.id)} · ${esc(fmtDate(r.anchor_ms))}</span></span></div>
  </section>`;
}

const METHOD = {
  interpolated: "Estimated between two signal sites",
  extrapolated: "Estimated after the last signal site",
  learned_place: "Estimated from the place where the rear devices are nearest",
};

/** The tiles: front passed, speed, length (ITC), rear passed (EOT), how long fredhub heard it. */
export function tilesHtml(r, vis, store) {
  const tiles = [];
  const at = esc(stationName());
  const tile = (key, label, body, cfx = "") =>
    `<div class="tile" data-tile="${key}"><small>${label}</small><b>${body}</b>${cfx ? `<div class="cfx">${cfx}</div>` : ""}</div>`;
  if (vis.itc.show) {
    const a = r.at_station;
    tiles.push(a?.head_ms != null
      ? tile("front", `Front passed ${at}`, fmtTime(a.head_ms), `±${num(a.error_s, 0)} seconds. ${esc(METHOD[a.method] || cap(words(a.method)))}.`)
      : tile("front", `Front passed ${at}`, why(r, "at_station")));
    const w = r.speeds?.wayside;
    const dop = r.speeds?.doppler?.mph;
    const dis = vis.eot.show && r.speeds?.compare?.disagree && dop != null
      ? ` Two methods disagree. The rear device gives ${num(dop, 0)} mph.` : "";
    tiles.push(w?.mph != null
      ? tile("speed", `Speed at ${at}`, fmtValue(fmtMph(w.mph, w.error_mph), w), `Estimated from signal times over ${num(w.miles, 1)} miles.${dis}`)
      : tile("speed", `Speed at ${at}`, why(r, "speed_wayside")));
    const b = r.length?.block, e = r.length?.eot;
    const second = vis.eot.show && e?.miles != null ? ` The rear device gives ${fmtErr(num(e.miles, 1), e.error_miles, "miles", 1)}.` : "";
    const long = b?.miles > MAX_LENGTH_MI ? " Not reliable: this is too long for a train." : "";
    tiles.push(b?.miles != null
      ? tile("length", "Length", fmtErr(num(b.miles, 1), b.error_miles, "miles", 1), `Estimated from signal times.${long}${second}`)
      : tile("length", "Length", why(r, "length"), second.trim()));
  }
  if (vis.eot.show) {
    const c = r.eot?.closest;
    tiles.push(c?.ms != null
      ? tile("rear", `Rear passed ${at}`, fmtTime(c.ms), `±${num(c.error_s, 0)} seconds. ${c.method === "rf_peak" ? "Time of the strongest signal from the rear device." : "From the frequency change of the rear device."}`)
      : tile("rear", `Rear passed ${at}`, why(r, "rear")));
  }
  const s = r.span || {};
  tiles.push(s.end_ms != null && s.start_ms != null
    ? tile("heard", "Heard for", esc(dur(s.end_ms - s.start_ms)), `${fmtHm(s.start_ms)} to ${fmtHm(s.end_ms)}`) : tile("heard", "Heard for", noneMark()));
  return `<div class="tiles">${tiles.join("")}</div>`;
}

// ---------------------------------------------------------------- time and position chart

export const CHART = { w: 900, h: 280, l: 58, r: 20, t: 16, b: 30 };

const mpOf = (w) => w.mp_cont ?? w.milepost;

/**
 * Geometry of the chart: x = time, y = continuous milepost (rising upwards). Head points are
 * the waysides' head times. A signal clears when the rear leaves the block ahead of it, so the
 * clear of a site is a rear point at the next site (observed only, see rearPoints). Extrapolated
 * parts: an active train's head and rear position now (error ± mi), and a head at the station
 * extrapolated past the end waysides (error ± s). The EOT closest approach is a point on the
 * station's line with its error ± s. Returns null without a wayside track.
 */
export function chartModel(r, { now = Date.now(), withEot = true, size = CHART } = {}) {
  const ws = (r.waysides || []).filter((w) => w.head_ms != null && mpOf(w) != null).sort((a, b) => a.head_ms - b.head_ms);
  if (ws.length < 1) return null;
  const head = ws.map((w) => ({ ms: w.head_ms, mp: mpOf(w), milepost: w.milepost, name: w.name, wiu: w.wiu }));
  // block clears long after the head (held by something else: a following train, a signal
  // left at stop) are not the rear: drawn apart at their own signal, left out of the rear line and the band
  const clears = ws.filter((w) => w.clear_ms != null).map((w) => ({ ms: w.clear_ms, mp: mpOf(w), milepost: w.milepost, wiu: w.wiu, after_s: (w.clear_ms - w.head_ms) / 1000, w }));
  const lateS = lateClearS(clears.map((c) => c.after_s));
  const isLate = (c) => c.after_s < 0 || c.after_s > lateS;
  const rear = rearPoints(ws, clears.filter((c) => c.w.clear_rear ?? !isLate(c)).map((c) => c.w));
  const late = clears.filter((c) => isLate(c) && !c.w.clear_rear).map(({ w, ...c }) => c);
  // in time, but the train model says that it is not the rear (clear_rear): marked too, so that no change is missing without a word
  const notRear = clears.filter((c) => !isLate(c) && c.w.clear_rear === false).map(({ w, ...c }) => c);
  const stMp = r.at_station?.station_mp_cont ?? r.at_station?.station_milepost ?? null;
  const ext = { head: null, rear: null, station: null };
  const a = r.active;
  if (a?.position?.mp_cont != null && a.position.method === "extrapolated") {
    const ms = a.position.ms ?? now;
    ext.head = { from: head.at(-1), ms, mp: a.position.mp_cont, err_mi: a.position.error_mi ?? 0 };
  }
  if (a?.rear_position?.mp_cont != null && rear.length) {
    const ms = a.position?.ms ?? now;
    if (ms > rear.at(-1).ms) ext.rear = { from: rear.at(-1), ms, mp: a.rear_position.mp_cont, err_mi: a.rear_position.error_mi ?? 0 };
  }
  if (r.at_station?.method === "extrapolated" && r.at_station.head_ms != null && stMp != null) {
    const t = r.at_station.head_ms;
    const from = t < head[0].ms ? head[0] : head.at(-1);
    ext.station = { from, ms: t, mp: stMp, err_s: r.at_station.error_s ?? 0 };
  }
  const c = r.eot?.closest;
  const eot = withEot && c?.ms != null && stMp != null ? { ms: c.ms, mp: stMp, err_s: c.error_s ?? 0, method: c.method, unit: r.unit_addr } : null;

  const times = [...head, ...rear, ...notRear].map((p) => p.ms);
  const mps = [...head, ...rear, ...late, ...notRear].map((p) => p.mp);
  for (const e of [ext.head, ext.rear]) if (e) { times.push(e.ms); mps.push(e.mp - e.err_mi, e.mp + e.err_mi); }
  if (ext.station) times.push(ext.station.ms - ext.station.err_s * 1000, ext.station.ms + ext.station.err_s * 1000);
  if (eot) times.push(eot.ms - eot.err_s * 1000, eot.ms + eot.err_s * 1000);
  if (stMp != null) mps.push(stMp);
  if (a) times.push(now);
  let x0 = Math.min(...times), x1 = Math.max(...times);
  let y0 = Math.min(...mps), y1 = Math.max(...mps);
  const padX = Math.max(60_000, (x1 - x0) * 0.04), padY = Math.max(0.5, (y1 - y0) * 0.06);
  x0 -= padX; x1 += padX; y0 -= padY; y1 += padY;
  const { w, h, l, r: R, t: T, b: B } = size;
  const sx = (ms) => l + ((ms - x0) / (x1 - x0)) * (w - l - R);
  const sy = (mp) => T + (1 - (mp - y0) / (y1 - y0)) * (h - T - B);
  const pt = (p) => ({ ...p, x: +sx(p.ms).toFixed(1), y: +sy(p.mp).toFixed(1) });
  const m = {
    size, x0, x1, y0, y1, sx, sy,
    head: head.map(pt), rear: rear.map(pt), late: late.map(pt).map((p) => ({ ...p, x: Math.max(l, Math.min(p.x, w - R)) })), late_s: lateS,
    notRear: notRear.map(pt),
    station: stMp != null ? { mp: stMp, milepost: r.at_station?.station_milepost ?? stMp, y: +sy(stMp).toFixed(1) } : null,
    eot: eot && { ...pt(eot), xa: +sx(eot.ms - eot.err_s * 1000).toFixed(1), xb: +sx(eot.ms + eot.err_s * 1000).toFixed(1) },
    now: a ? { ms: now, x: +sx(now).toFixed(1) } : null,
    ext: {},
  };
  if (ext.head) m.ext.head = { from: pt(ext.head.from), to: pt(ext.head), ya: +sy(ext.head.mp + ext.head.err_mi).toFixed(1), yb: +sy(ext.head.mp - ext.head.err_mi).toFixed(1), err_mi: ext.head.err_mi };
  if (ext.rear) m.ext.rear = { from: pt(ext.rear.from), to: pt(ext.rear), ya: +sy(ext.rear.mp + ext.rear.err_mi).toFixed(1), yb: +sy(ext.rear.mp - ext.rear.err_mi).toFixed(1), err_mi: ext.rear.err_mi };
  if (ext.station) m.ext.station = { from: pt(ext.station.from), to: pt(ext.station), xa: +sx(ext.station.ms - ext.station.err_s * 1000).toFixed(1), xb: +sx(ext.station.ms + ext.station.err_s * 1000).toFixed(1), err_s: ext.station.err_s };
  m.xticks = timeTicks(x0, x1);
  m.yticks = mpTicks(y0, y1);
  return m;
}

/**
 * The rear points from the sites whose clear is the rear (`sites`, a part of `ws`; `ws` in the
 * order the front passed them): the clear of a site is the rear at the next site. No point when
 * the next site is not known: the last site, or one missing from the record (the group numbers
 * are not neighbours). No point when the rear would be at the next site before the front,
 * or after it was at a site further on (another train or route held that signal).
 */
export function rearPoints(ws, sites) {
  const pts = sites.flatMap((w) => {
    const next = ws[ws.indexOf(w) + 1];
    if (!next || Math.abs(next.group - w.group) !== 1 || w.clear_ms < next.head_ms) return [];
    return [{ ms: w.clear_ms, mp: mpOf(next), milepost: next.milepost, wiu: next.wiu, signal: { wiu: w.wiu, milepost: w.milepost } }];
  });
  let min = Infinity;
  return pts.reverse().filter((p) => p.ms <= min && ((min = p.ms), true)).reverse();
}

/** A block clear later than this after the head (s) is not the rear passing: 3 times the median
 *  delay, at least 10 minutes. */
export function lateClearS(delays) {
  const d = delays.filter((x) => x >= 0).sort((a, b) => a - b);
  const med = d.length ? d[Math.floor(d.length / 2)] : 0;
  return Math.max(600, 3 * med);
}

/** Round time ticks (5, 10, 15, 30 min, 1, 2, 3, 6 h) with 3 to 8 in the range. */
export function timeTicks(x0, x1) {
  const steps = [5, 10, 15, 30, 60, 120, 180, 360].map((m) => m * 60_000);
  const step = steps.find((s) => (x1 - x0) / s <= 8) || steps.at(-1);
  const out = [];
  for (let t = Math.ceil(x0 / step) * step; t <= x1; t += step) out.push(t);
  return out;
}

/** Round milepost ticks (1, 2, 5, 10, 20, 50) with at most 6 in the range. */
export function mpTicks(y0, y1) {
  const steps = [0.5, 1, 2, 5, 10, 20, 50, 100];
  const step = steps.find((s) => (y1 - y0) / s <= 6) || 100;
  const out = [];
  for (let v = Math.ceil(y0 / step) * step; v <= y1; v += step) out.push(+v.toFixed(3));
  return out;
}

const poly = (pts) => pts.map((p) => `${p.x},${p.y}`).join(" ");

/** The part of the front line while the rear is known: from the first to the last rear point (or to the last front point). */
function bandHead(head, rear) {
  const [t0, t1] = [rear[0].ms, rear.at(-1).ms];
  const at = (t) => head.flatMap((b, i) => {
    const a = head[i - 1];
    if (!a || t < a.ms || t > b.ms || a.ms === b.ms) return [];
    const f = (t - a.ms) / (b.ms - a.ms);
    return [{ x: +(a.x + f * (b.x - a.x)).toFixed(1), y: +(a.y + f * (b.y - a.y)).toFixed(1) }];
  }).slice(0, 1);
  return [...at(t0), ...head.filter((p) => p.ms > t0 && p.ms < t1), ...at(t1)];
}

/** The chart as SVG; each point carries data-ms / data-mp (tests, tooltips). `stationLabel` from /api/config. */
export function chartSvg(m, { stationLabel = "the receiver", label = "Movement of the train" } = {}) {
  const { w, h, l, r: R, t: T, b: B } = m.size;
  const grid = m.yticks.map((v) => `<line x1="${l}" x2="${w - R}" y1="${m.sy(v).toFixed(1)}" y2="${m.sy(v).toFixed(1)}"/>`).join("");
  const ylab = m.yticks.map((v, i) => `<text x="${l - 6}" y="${(m.sy(v) + 4).toFixed(1)}" text-anchor="end">${i === 0 ? "Mile " : ""}${num(v, 1)}</text>`).join("");
  const xlab = thin(m.xticks.map((t) => ({ t, x: m.sx(t) })), 58).map((k) => `<text x="${k.x.toFixed(1)}" y="${h - 8}" text-anchor="middle">${esc(fmtHm(k.t))}</text>`).join("");
  let body = "";
  if (m.station) {
    body += `<line class="tp-station" x1="${l}" x2="${w - R}" y1="${m.station.y}" y2="${m.station.y}"/>`
      + `<text class="tp-station-lbl" x="${w - R - 4}" y="${m.station.y - 5}" text-anchor="end">${esc(cap(stationLabel))}</text>`;
  }
  if (m.now) body += `<line class="tp-now" x1="${m.now.x}" x2="${m.now.x}" y1="${T}" y2="${h - B}"/><text class="tp-now-lbl" x="${m.now.x + 4}" y="${T + 9}">Now, ${esc(fmtHm(m.now.ms))}</text>`;
  if (m.head.length > 1 && m.rear.length > 1) {
    body += `<polygon class="tp-band" points="${poly(bandHead(m.head, m.rear))} ${poly([...m.rear].reverse())}"/>`;
  }
  if (m.head.length > 1) body += `<polyline class="tp-head" points="${poly(m.head)}"/>`;
  if (m.rear.length > 1) body += `<polyline class="tp-rear" points="${poly(m.rear)}"/>`;
  for (const [k, e] of Object.entries(m.ext)) {
    body += `<polyline class="tp-ext tp-ext-${k}" data-ext="${k}" points="${e.from.x},${e.from.y} ${e.to.x},${e.to.y}"/>`;
    if (e.ya != null) body += `<line class="tp-errbar" data-ext="${k}" x1="${e.to.x}" x2="${e.to.x}" y1="${e.ya}" y2="${e.yb}"/>`;
    if (e.xa != null) body += `<line class="tp-errbar" data-ext="${k}" x1="${e.xa}" x2="${e.xb}" y1="${e.to.y}" y2="${e.to.y}"/>`;
    body += `<circle class="tp-extpt" data-ext="${k}" cx="${e.to.x}" cy="${e.to.y}" r="3.5" data-ms="${e.to.ms}" data-mp="${e.to.mp}"><title>${esc(k === "station" ? `The front at ${stationLabel}` : `The ${k === "head" ? "front" : "rear"} now`)}, estimated: ${esc(fmtTime(e.to.ms))}${e.err_mi != null ? ` (±${num(e.err_mi, 2)} miles)` : ""}${e.err_s != null ? ` (±${num(e.err_s, 0)} seconds)` : ""}</title></circle>`;
  }
  body += m.head.map((p) => `<circle class="tp-hd" cx="${p.x}" cy="${p.y}" r="4" data-ms="${p.ms}" data-mp="${p.mp}"><title>${esc(siteName(p))}: the front passed at ${esc(fmtTime(p.ms))}</title></circle>`).join("");
  body += m.late.map((p) => `<circle class="tp-late" cx="${p.x}" cy="${p.y}" r="3" data-ms="${p.ms}" data-mp="${p.mp}"><title>${esc(mile(p))}: the signal changed ${esc(dur(p.after_s * 1000))} after the front passed. This is too late for the rear of this train.</title></circle>`).join("");
  body += m.notRear.map((p) => `<path class="tp-notrear" d="M${p.x - 4} ${p.y - 4}l8 8m0 -8l-8 8" data-ms="${p.ms}" data-mp="${p.mp}"><title>${esc(mile(p))}: the signal changed back at ${esc(fmtTime(p.ms))}. This is not the rear of this train.</title></path>`).join("");
  body += m.rear.map((p) => `<circle class="tp-rr" cx="${p.x}" cy="${p.y}" r="3.5" data-ms="${p.ms}" data-mp="${p.mp}"><title>${esc(mile(p))}: the rear passed at ${esc(fmtTime(p.ms))}. The signal behind the train, at mile ${esc(num(p.signal.milepost, 1))}, changed back at this time.</title></circle>`).join("");
  if (m.eot) {
    body += `<line class="tp-eot-err" x1="${m.eot.xa}" x2="${m.eot.xb}" y1="${m.eot.y}" y2="${m.eot.y}"/>`
      + `<rect class="tp-eot" x="${m.eot.x - 5}" y="${m.eot.y - 5}" width="10" height="10" transform="rotate(45 ${m.eot.x} ${m.eot.y})" data-ms="${m.eot.ms}" data-mp="${m.eot.mp}"><title>Rear device ${esc(m.eot.unit ?? "")} was nearest at ${esc(fmtTime(m.eot.ms))} (±${num(m.eot.err_s, 0)} seconds)</title></rect>`;
  }
  return `<svg class="chart tp" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="${esc(label)}">`
    + `<g class="grid">${grid}</g>${ylab}${xlab}${body}</svg>`;
}

/** The chart's legend line; the EOT and extrapolated keys only when they are drawn. */
export function chartLegend(m) {
  const items = [`<span><b class="k-hd">●</b> The front passed</span>`, `<span><b class="k-rr">○</b> The rear passed</span>`, `<span>Shaded area: the train</span>`];
  if (m.late.length) items.push(`<span class="term"${tip("The signal changed too late for the rear of this train.", { word: "late-change" })}><b class="k-late">◌</b> ${count(m.late.length, "late signal change")}, not used</span>`);
  if (m.notRear.length) items.push(`<span class="term"${tip(wordText("not-rear"), { word: "not-rear" })}><b class="k-notrear">✕</b> ${count(m.notRear.length, "signal change")}, not the rear of the train, not used</span>`);
  if (Object.keys(m.ext).length) items.push(`<span><b class="k-ext">╌</b> Estimated, with the possible error</span>`);
  if (m.eot) items.push(`<span><b class="k-eot">◆</b> The rear device was nearest to ${esc(stationName())}</span>`);
  return `<div class="legend">${items.join("")}</div>`;
}

// ---------------------------------------------------------------- sections

/** "● Clear, then ■ Stop"; the code when its meaning is unknown. */
export function aspectChange(w) {
  const one = (name, code) => { const c = signalClass(name); return `<i class="asp ${c}"></i> ${SIGNALS[c].label}${name ? "" : ` <span class="muted">(code ${esc(code ?? "?")})</span>`}`; };
  return `${one(w.from_aspect, w.from)}, then ${one(w.to_aspect, w.to)}`;
}

const reasonBody = (r, k, fallback) => `<div class="body muted">${esc(reasonText(r.none?.[k] || fallback))}</div>`;

export function locosHtml(r) {
  const l = locosInOrder(r);
  if (!l.length) return reasonBody(r, "locos", "not_heard");
  const other = new Set((r.direction?.sources || []).filter((s) => s.radio_id && r.direction?.value && s.value !== r.direction.value).map((s) => s.radio_id));
  const rows = l.map((x) => {
    const h = x.handover;
    const ho = h ? `${esc(h.from)} to ${esc(h.to)}, ${esc(fmtHm(h.ms))}` : `<span class="muted">None</span>`;
    const conf = x.confidence ? esc(confidence(x.confidence)) : "";
    const dis = other.has(x.radio_id) ? ` ${`<span class="dis"${tip("The radio of this locomotive shows the opposite direction.", { word: "disagree" })}>Opposite direction</span>`}` : "";
    return `<tr class="row"><td class="c1">${roadHtml(x)}</td><td data-l="Match">${conf}${dis}</td><td class="mono" data-l="Radio ID">${esc(x.radio_id)}</td><td data-l="Tower change">${ho}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>Number</th><th>Match</th><th>Radio ID</th><th>Tower change near ${esc(stationName())}</th></tr></thead><tbody>${rows}</tbody></table></div>`
    + (l.length > 1 ? `<p class="body muted small">The order does not show which locomotive is first.</p>` : "");
}

const EVIDENCE = {
  wayside_sequence: (s) => `Order of ${count(s.waysides ?? 0, "signal site")}`,
  handover: (s, name) => `Tower change of ${name(s.radio_id)}`,
  base_order: (s, name) => `Order of towers of ${name(s.radio_id)}`,
};

/** How fredhub knows the direction: the evidence table and "N of M results agree". */
export function directionHtml(r) {
  const d = r.direction;
  if (towards(d)) {
    const n = count((r.waysides || []).length, "signal site");
    return { head: "", body: `<p class="body">The train passed ${n} towards <a href="#/wayside/${esc(d.towards.wiu)}">${esc(shortSite(d.towards))}</a>, the last site in this direction. `
      + `fredhub learned the order of the sites from the trains, so this direction is estimated. ${reasonText("no_compass")} <a href="#/waysides?info=1">See the rail information →</a></p>` };
  }
  if (!d?.value) return { head: "", body: reasonBody(r, "direction", "not_measured") };
  const byRadio = new Map((r.locos || []).map((l) => [l.radio_id, plainRoad(l)]));
  const name = (radio) => esc(byRadio.get(radio) || `radio ID ${radio}`);
  const src = d.sources || [];
  const agree = src.filter((s) => s.value === d.value).length;
  const rows = src.map((s) => {
    const f = EVIDENCE[s.method];
    const label = f ? f(s, name) : esc(cap(METHODS[s.method] || words(s.method)));
    return `<tr class="row"><td class="c1">${label}</td><td data-l="Result">${esc(cap(s.value))}</td><td data-l="Confidence">${esc(confidence(s.confidence || "unknown"))}</td></tr>`;
  }).join("");
  return {
    head: `<span class="right">${agree} of ${count(src.length, "result")} ${agree === 1 ? "agrees" : "agree"}</span>`,
    body: `<div class="scroll"><table class="cards"><thead><tr><th>Method</th><th>Result</th><th>Confidence</th></tr></thead><tbody>${rows}</tbody></table></div>`,
  };
}

export function waysidesHtml(r) {
  const ws = [...(r.waysides || [])].sort((a, b) => (a.head_ms ?? 0) - (b.head_ms ?? 0));
  if (!ws.length) return reasonBody(r, "waysides", "no_wayside_track");
  const rows = ws.map((w) => {
    const notRear = w.clear_rear === false ? ` <span class="muted">Not the rear of this train</span>` : "";
    const clear = w.clear_ms != null ? esc(fmtTime(w.clear_ms)) + notRear : noneMark(w.none?.clear || "no_block_clear_heard");
    const leg = w.leg?.mph != null ? fmtErr(num(w.leg.mph, 0), w.leg.error_mph, "mph") : noneMark(w.none?.leg);
    return `<tr class="row" data-wiu="${esc(w.wiu)}"><td class="c1"><a href="#/wayside/${esc(w.wiu)}">${esc(siteName(w))}</a></td><td data-l="Mile marker">${esc(num(w.milepost, 2))}</td>`
      + `<td data-l="Front passed">${esc(fmtTime(w.head_ms))}</td><td data-l="Signal changed back">${clear}</td><td data-l="Signal change">${aspectChange(w)}</td><td data-l="Speed from the last site">${leg}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>Signal site</th><th>Mile marker</th><th>Front passed</th><th><span class="term"${tip("The signal behind the train changed back at this time. The rear of the train was then at the next signal site, unless the table says that it is not the rear.")}>Signal changed back</span></th><th>Signal change</th><th>Speed from the last site</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** Brake air pressure over the time (psi), or null. A repeater copy has the same data as the message of the train. */
export function brakeSvg(bursts) {
  const pts = (bursts || []).filter((b) => b.pressure != null).sort((a, b) => a.ts_ms - b.ts_ms);
  if (pts.length < 2) return null;
  const W = 320, H = 120, L = 34, R = 6, T = 10, B = 20;
  const x0 = pts[0].ts_ms, x1 = pts.at(-1).ts_ms;
  let y0 = Math.min(...pts.map((p) => p.pressure)), y1 = Math.max(...pts.map((p) => p.pressure));
  if (y1 - y0 < 10) { const c = (y0 + y1) / 2; y0 = c - 5; y1 = c + 5; }
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const grid = [y0, (y0 + y1) / 2, y1].map((v) => `<line x1="${L}" x2="${W - R}" y1="${sy(v).toFixed(1)}" y2="${sy(v).toFixed(1)}"/><text x="${L - 4}" y="${(sy(v) + 4).toFixed(1)}" text-anchor="end">${Math.round(v)}</text>`).join("");
  return `<svg class="chart" viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Brake air pressure at the rear of the train, in psi">
    <g class="grid">${grid}</g><polyline class="tp-bp" points="${pts.map((p) => `${sx(p.ts_ms).toFixed(1)},${sy(p.pressure).toFixed(1)}`).join(" ")}"/>
    <text x="${L}" y="${H - 4}">${esc(fmtHm(x0))}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${esc(fmtHm(x1))}</text>
    <text x="${(L + W) / 2}" y="${H - 4}" text-anchor="middle">Brake air pressure, psi</text></svg>`;
}

/** Who sent a message of the rear device (`via` of a transmitter or a burst). */
const SENDER = { direct: "from the train", repeater: `from a ${term("repeater", "repeater")}`, unknown: "from an unknown sender" };

export function eotHtml(r) {
  if (!r.eot) return { head: "", body: reasonBody(r, "eot", "not_heard") };
  const tx = r.transmitters || [];
  const bp = r.min_pressure != null || r.max_pressure != null
    ? `${r.min_pressure === r.max_pressure ? esc(r.min_pressure) : `${esc(r.min_pressure)} to ${esc(r.max_pressure)}`} psi.${r.last_pressure != null ? ` Last value: ${esc(r.last_pressure)} psi.` : ""}`
    : why(r, "brake_pipe");
  const motion = r.eot_frames > 0 || r.moving_frames != null
    ? (r.moving_frames > 0 ? `The rear moved in ${esc(r.moving_frames)} of ${esc(r.eot_frames ?? "?")} messages.` : "The rear did not move.") : why(r, "motion");
  const d = r.speeds?.doppler;
  const dop = d?.mph != null ? fmtValue(fmtMph(d.mph), d) : why(r, "doppler", r.speed?.none);
  const txText = tx.length ? tx.map((t) => `${esc(t.frames ?? 0)} ${SENDER[t.via] || SENDER.unknown}`).join(", ") : why(r, "transmitters");
  const join = `${confidence(r.eot.confidence || "unknown")}.${r.eot.join === "presence_overlap" ? " fredhub heard the device while the train came nearer."
    : r.eot.join === "closest_approach" ? ` The device was nearest to ${esc(stationName())} after the front passed.` : ""}`;
  const chart = brakeSvg(r.bursts);
  return {
    head: `<span class="right">${count(r.eot_frames ?? 0, "message")}</span>`,
    body: `<div class="body">${chart || ""}<dl class="kv"${chart ? ` style="margin-top:6px"` : ""}>
      <dt>Number</dt><dd><a href="#/eot/${esc(r.unit_addr)}">${esc(r.unit_addr)}</a></dd>
      <dt>Match</dt><dd>${join}</dd>
      <dt>Heard</dt><dd>${esc(fmtHm(r.eot.start_ms))} to ${esc(fmtHm(r.eot.end_ms))}</dd>
      <dt>Brake air pressure</dt><dd>${bp}</dd><dt>Motion</dt><dd>${motion}</dd>
      <dt>Speed from the rear device</dt><dd>${dop}</dd><dt>Messages</dt><dd>${txText}</dd></dl>
      ${(r.bursts || []).length ? `<button class="btn" data-act="doppler" style="margin-top:8px">Show the radio frequency data</button><div id="tp-doppler"></div>` : ""}</div>`,
  };
}

export function hotHtml(r, store) {
  const label = `<dt>Front device ${srcChip("hot", store ? store.isLive("hot") : true)}</dt>`;
  if (!(r.hot_frames > 0)) return `${label}<dd>${why(r, "hot", "no_hot_command")}</dd>`;
  const t = (r.hot || []).map((f) => f.ts_ms).filter((x) => x != null);
  const span = t.length ? `, from ${esc(fmtHm(Math.min(...t)))} to ${esc(fmtHm(Math.max(...t)))}` : "";
  return `${label}<dd>${count(r.hot_frames, "message")} to rear device ${esc(r.unit_addr)}${span}</dd>`;
}

/** DPU band of a record: "452" / "457". */
export const dpuBandOf = (d) => (d?.freq_hz ? String(Math.floor(d.freq_hz / 1e6)) : null);

export function dpuHtml(r, store) {
  const d = r.dpu;
  const live = store.isLive("dpu");
  const label = `<dt>Remote locomotives ${srcChip("dpu", live)}</dt>`;
  if (!d) return `${label}<dd>${why(r, "dpu", "no_dpu")}</dd>`;
  const band = dpuBandOf(d);
  const bandNote = band && store.band && !store.band(band).live ? ` <span class="muted">The ${esc(band)} MHz receiver does not report.</span>` : "";
  let html = `${label}<dd>Radio group ${esc(d.train_key)} on ${esc(num(d.freq_hz / 1e6, 4))} MHz. Match: ${esc(confidence(d.confidence || "unknown"))}.${bandNote}</dd>`;
  const psi = (v, k) => (v != null ? `${k} ${esc(num(v, 1))} psi` : "");
  const brake = (v) => (v == null ? "" : v > 0 ? `Train brake: ${esc(num(v, 1))} psi reduction.` : "Train brake: released.");
  let n = 0;
  for (const u of d.units || []) {
    const s = u.state, name = u.role === "lead" ? "Lead locomotive" : `Remote locomotive ${++n}`;
    const text = !s ? "" : u.role === "lead"
      ? [s.throttle ? `${cap(powerText(s.throttle))}.` : "", s.lead_mode ? `State: ${esc(powerText(s.lead_mode))}.` : "", brake(s.auto_brake_psi)].filter(Boolean).join(" ")
      : cap([psi(s.brake_pipe_psi, "brake air pressure"), psi(s.main_reservoir_psi, "air tank"), psi(s.brake_cylinder_psi, "locomotive brake"), s.throttle ? esc(powerText(s.throttle)) : ""].filter(Boolean).join(", "));
    html += `<dt><span class="term"${tip(`Radio address: ${u.addr}.`)}>${name}</span></dt><dd>${text || noneMark("no_dpu_state")}</dd>`;
  }
  return html;
}

// ---------------------------------------------------------------- notes and reasons

/** One note about the match in words. */
export function noteText(n, r) {
  const loco = (radio) => {
    const l = (r.locos || []).find((x) => x.radio_id === radio);
    return l ? plainRoad(l) : `Locomotive with radio ID ${radio}`;
  };
  const fits = (x) => (x.fits != null ? count(x.fits, "train") : "more than one train");
  switch (n.kind) {
    case "loco_ambiguous": return `${loco(n.radio_id)} is possible on ${fits(n)}. fredhub did not match it.`;
    case "eot_ambiguous": return `Rear device ${n.unit} is possible on ${fits(n)}. fredhub did not match it.`;
    case "eot_also_fits": return `Rear device ${n.unit} is a weaker match. fredhub did not use it.`;
    case "eot_approach_ambiguous": return `fredhub heard rear device ${n.unit} while ${n.fits ?? "some"} trains came nearer. fredhub did not match it.`;
    case "eot_possible": return `fredhub heard rear device ${n.unit} from ${fmtHm(n.start_ms)} to ${fmtHm(n.end_ms)}, while the train came nearer. This match is possible, but not certain.`;
    case "direction_disagree": return "The methods for the direction disagree. See the table of methods.";
    case "speed_disagree": return "The rear device and the signal times give different speeds.";
    default: return n.text || words(n.kind);
  }
}

/** Labels of the values with a reason, by the decoder they need (A5 keys of `none`). */
export const REASON_LABELS = {
  at_station: ["Front passed the station", "itc"], speed_wayside: ["Speed at the station", "itc"], length: ["Length", "itc"],
  length_eot: ["Length from the rear device", "eot"], rear: ["Rear passed the station", "eot"], doppler: ["Speed from the rear device", "eot"],
  direction: ["Direction", "itc"], locos: ["Locomotives", "itc"], waysides: ["Signal sites passed", "itc"], legs: ["Speed between signal sites", "itc"],
  eot: ["Rear device", "eot"], brake_pipe: ["Brake air pressure", "eot"], transmitters: ["Messages", "eot"], motion: ["Motion", "eot"],
  hot: ["Front device", "hot"], dpu: ["Remote locomotives", "dpu"],
};

/** Each missing value of a shown section, with its reason; the same reason only one time ("Length, Direction: ..."). */
export function reasonsList(r, vis) {
  const by = new Map();
  for (const [k, [label, s]] of Object.entries(REASON_LABELS)) {
    const code = r.none?.[k];
    if (!code || !vis[s]?.show) continue;
    const x = by.get(code) || { keys: [], labels: [], code, text: reasonText(code) };
    x.keys.push(k); x.labels.push(withStation(label));
    by.set(code, x);
  }
  return [...by.values()].map((x) => ({ ...x, label: x.labels.join(", ") }));
}

export function notesHtml(r, vis) {
  const notes = (r.join_notes || []).map((n) => `<li>${esc(noteText(n, r))}</li>`).join("");
  const reasons = reasonsList(r, vis).map((x) => `<li><b>${esc(x.label)}</b>: ${esc(x.text)}</li>`).join("");
  return `<div class="body notes">${notes ? `<ul class="tp-notes">${notes}</ul>` : `<p class="muted">No uncertain matches.</p>`}
    ${reasons ? `<h4>Why some values have no data</h4><ul class="tp-reasons">${reasons}</ul>` : ""}
    ${r.unit_addr != null ? `<p class="small"><a href="#/raw/eot?unit=${esc(r.unit_addr)}">Rear device messages →</a></p>` : ""}</div>`;
}

// ---------------------------------------------------------------- the page

const card = (title, body, { id = "", head = "" } = {}) => `<section class="card"${id ? ` id="${id}"` : ""}><header>${title}${head}</header>${body}</section>`;
/** A section that opens with its title: technical data. The page keeps the open ones open (`data-fold`). */
const fold = (key, title, body, { head = "" } = {}) => `<details class="card fold" data-fold="${key}" id="tp-${key}"><summary>${title}${head}</summary>${body}</details>`;

/** The whole page for a record (/api/trains/{id}) and the source store. */
export function pageHtml(r, src, { now = Date.now(), stationLabel = stationName(), chartWidth = CHART.w } = {}) {
  const vis = visibility(r, src);
  const chip = (s) => srcChip(s, src.isLive(s));
  const parts = [heroHtml(r, vis, src), tilesHtml(r, vis)];
  if (vis.itc.show) {
    const m = chartModel(r, { now, withEot: vis.eot.show, size: { ...CHART, w: chartWidth } });
    parts.push(card("Movement of the train", m
      ? `<p class="card-intro">Each point shows when the train passed a signal site.</p><div class="body"><div class="scroll"><div class="tp-wrap">${chartSvg(m, { stationLabel, label: "Movement of the train: the front and the rear at each signal site" })}</div></div>${chartLegend(m)}</div>`
      : waysidesHtml(r), { id: "tp-chart" }), card("Locomotives", locosHtml(r)));
    const d = directionHtml(r);
    parts.push(fold("direction", "How fredhub knows the direction", d.body, { head: d.head }));
  }
  if (vis.eot.show) {
    const e = eotHtml(r);
    parts.push(fold("eot", `Rear device ${chip("eot")}`, e.body, { head: e.head }));
  }
  if (vis.hot.show || vis.dpu.show) {
    parts.push(fold("power", "Front device and locomotive power", `<div class="body"><dl class="kv">${vis.hot.show ? hotHtml(r, src) : ""}${vis.dpu.show ? dpuHtml(r, src) : ""}</dl></div>`));
  }
  if (vis.itc.show && (r.waysides || []).length) {
    parts.push(fold("sites", `Signal sites passed`, waysidesHtml(r), { head: `<span class="right">${count(r.waysides.length, "signal site")}</span>` }));
  }
  parts.push(fold("notes", "How fredhub matched this train", notesHtml(r, vis)));
  const hidden = hiddenSources(vis);
  if (hidden.length) {
    parts.push(`<p class="trains-hidden muted">Not shown: ${hidden.map((k) => RECEIVERS[k].name.toLowerCase()).join(", ")}. ${hidden.length > 1 ? "These receivers do" : "This receiver does"} not report. <a href="#/decoders">See Receivers →</a></p>`);
  }
  parts.push(`<div>${LEGEND}</div>`);
  return `<div class="stack train-page">${parts.join("")}</div>`;
}
