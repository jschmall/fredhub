// Train page (#/train/{id}): sections, tiles and the time-and-position chart of one record
// (docs/ui-design.md, "Train"). Pure: no DOM, no fetch; tested with node (js-tests/train.test.mjs).
//
// The hide rule on this page (the Trains list's rule, for one record): a record from the past
// keeps what was recorded (open question 1), an active one follows the live decoders strictly.
// A decoder's section (and tile) is shown while that decoder is live, or, for a past record,
// while the record has a value from it (its chip then dashed: "not live now"). A section that
// is shown but has no value says why ("—" with the reason, the API's `none`, A5).

import { esc, num, fmtTime, fmtDate, fmtValue, fmtMph, noneMark, srcChip, disagreeBadge, dur, REASONS, LEGEND, withStation } from "./fmt.js";
import { NAMES } from "./sources.js";
import { locosInOrder, roadHtml } from "./live-model.js";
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

/** Sections left out, for the "Hidden now" line. */
export const hiddenSources = (vis) => SOURCES.filter((s) => !vis[s].show);

const why = (r, k, fallback) => noneMark(r?.none?.[k] || fallback);
const cap = (s) => String(s || "").charAt(0).toUpperCase() + String(s || "").slice(1);
const words = (s) => String(s ?? "").replace(/_/g, " ");
const plainRoad = (l) => (l.number ? `${String(l.railroad || "").toUpperCase()} ${l.number}` : `radio ${l.radio_id}`);

export const CLASS_LABEL = { train: "Train", locos_only: "Locomotives only", polling: "Polling", idle: "Idle EOT", dpu_only: "DPU only" };

// ---------------------------------------------------------------- hero and tiles

/** ◀ / ▶ and the direction's name, from the waysides (rising mileposts = ▶). */
export function dirArrow(r) {
  const rising = risingMileposts(r);
  return rising == null ? "" : rising ? "▶" : "◀";
}

/** The page title: road numbers (ITC shown), else the EOT unit, else the DPU train, else the class. */
export function trainTitle(r, vis) {
  const l = locosInOrder(r);
  if (vis.itc.show && l.length) return { html: roadHtml(l[0], "big"), more: l.slice(1), text: plainRoad(l[0]) };
  if ((vis.eot.show || vis.hot.show) && r.unit_addr != null) return { html: `<span class="road big"><span class="rr">EOT</span>${esc(r.unit_addr)}</span>`, more: [], text: `EOT ${r.unit_addr}` };
  if (vis.dpu.show && r.dpu) return { html: `<span class="road big"><span class="rr">DPU</span>${esc(r.dpu.train_key)}</span>`, more: [], text: `DPU ${r.dpu.train_key}` };
  return { html: `<span class="road big">${esc(CLASS_LABEL[r.class] || "Train")}</span>`, more: [], text: CLASS_LABEL[r.class] || "Train" };
}

/** "Passing · southbound", "Passed", "Locomotives only". */
export function stateLabel(r) {
  const d = r.direction?.value ? ` · ${r.direction.value}bound` : "";
  const a = r.active?.state;
  if (a) return { cls: a === "approaching" ? "approaching" : a === "heard" ? "heard" : "passing", text: `${cap(a)}${d}` };
  if (r.class && r.class !== "train") return { cls: "heard", text: CLASS_LABEL[r.class] };
  return { cls: "heard", text: `${r.at_station?.head_ms != null ? "Passed" : "Heard"}${d}` };
}

export function heroHtml(r, vis, store) {
  const t = trainTitle(r, vis);
  const arrow = vis.itc.show ? dirArrow(r) : "";
  const dirName = r.direction?.value ? cap(r.direction.value) : "";
  const tip = arrow ? `${dirName} (${arrow === "▶" ? "rising" : "falling"} mileposts)` : "direction not known";
  const more = t.more.length
    ? `<div class="more">${t.more.map((l) => roadHtml(l)).join(" · ")} <span class="muted">· in handover order</span></div>` : "";
  const st = stateLabel(r);
  const chips = (r.sources || []).filter((s) => vis[s]?.show).map((s) => srcChip(s, store.isLive(s))).join(" ");
  return `<section class="card hero">
    <div class="dirbig" title="${esc(tip)}" aria-label="${esc(tip)}">${arrow ? `<span>${arrow}</span>` : `<span class="muted">·</span>`}</div>
    <div><div>${t.html}</div>${more}</div>
    <div class="right"><span class="state ${st.cls}">${esc(st.text)}</span>
      <span>${chips} <span class="muted small">record ${esc(r.id)} · ${esc(fmtDate(r.anchor_ms))}</span></span></div>
  </section>`;
}

const METHOD = {
  interpolated: (r) => `interpolated between 2 waysides`,
  extrapolated: () => `extrapolated past the end waysides`,
};

/** The tiles: head at station, speed, length (ITC), rear at station (EOT), in range. */
export function tilesHtml(r, vis, store) {
  const tiles = [];
  const chip = (s) => srcChip(s, store.isLive(s));
  const tile = (label, s, body, cfx = "") =>
    `<div class="tile" data-tile="${esc(label)}"><small>${esc(withStation(label))} ${s ? chip(s) : ""}</small><b>${body}</b>${cfx ? `<div class="cfx">${cfx}</div>` : ""}</div>`;
  if (vis.itc.show) {
    const a = r.at_station;
    tiles.push(a?.head_ms != null
      ? tile("Head at station", "itc", `${fmtTime(a.head_ms)} <span class="err">±${num(a.error_s, 0)} s</span>`, esc((METHOD[a.method] || (() => words(a.method)))(r)))
      : tile("Head at station", "itc", why(r, "at_station")));
    const w = r.speeds?.wayside;
    const dop = r.speeds?.doppler?.mph;
    const dis = vis.eot.show && r.speeds?.compare?.disagree && dop != null
      ? ` · ${disagreeBadge("", "more than 10 mph and 3σ apart")} Doppler ${num(dop, 0)} ${chip("eot")}` : "";
    tiles.push(w?.mph != null
      ? tile("Speed at station", "itc", fmtValue(fmtMph(w.mph, w.error_mph), w), `waysides, ${num(w.miles, 1)} mi${dis}`)
      : tile("Speed at station", "itc", why(r, "speed_wayside")));
    const b = r.length?.block, e = r.length?.eot;
    const second = vis.eot.show
      ? ` · EOT after head: ${e?.miles != null ? `${num(e.miles, 1)} <span class="err">±${num(e.error_miles, 1)}</span>` : why(r, "length_eot")}` : "";
    tiles.push(b?.miles != null
      ? tile("Length", "itc", `${num(b.miles, 1)} <span class="err">±${num(b.error_miles, 1)} mi</span>`, `block clearing, ${esc(b.pairs ?? "?")} pair${b.pairs === 1 ? "" : "s"}${second}`)
      : tile("Length", "itc", why(r, "length"), second.replace(/^ · /, "")));
  }
  if (vis.eot.show) {
    const c = r.eot?.closest;
    tiles.push(c?.ms != null
      ? tile("Rear at station", "eot", fmtValue(fmtTime(c.ms), c), `${c.method === "rf_peak" ? "RF peak" : words(c.method)} ±${num(c.error_s, 0)} s${r.speeds?.doppler ? "" : " (no Doppler fit)"}`)
      : tile("Rear at station", "eot", why(r, "rear")));
  }
  const s = r.span || {};
  tiles.push(tile("In range", null, s.end_ms != null && s.start_ms != null ? esc(dur(s.end_ms - s.start_ms)) : "—",
    `${fmtTime(s.start_ms, { seconds: false })} – ${fmtTime(s.end_ms, { seconds: false })} (first to last part)`));
  return `<div class="tiles">${tiles.join("")}</div>`;
}

// ---------------------------------------------------------------- time and position chart

export const CHART = { w: 900, h: 280, l: 58, r: 20, t: 16, b: 30 };

const mpOf = (w) => w.mp_cont ?? w.milepost;

/**
 * Geometry of the chart: x = time, y = continuous milepost (rising upwards). Head points are
 * the waysides' head times, rear points their block-clear times (observed only). Extrapolated
 * parts: an active train's head and rear position now (error ± mi), and a head at the station
 * extrapolated past the end waysides (error ± s). The EOT closest approach is a point on the
 * station's line with its error ± s. Returns null without a wayside track.
 */
export function chartModel(r, { now = Date.now(), withEot = true, size = CHART } = {}) {
  const ws = (r.waysides || []).filter((w) => w.head_ms != null && mpOf(w) != null).sort((a, b) => a.head_ms - b.head_ms);
  if (ws.length < 1) return null;
  const head = ws.map((w) => ({ ms: w.head_ms, mp: mpOf(w), milepost: w.milepost, name: w.name, wiu: w.wiu }));
  // block clears long after the head (held by something else: a following train, a signal
  // left at stop) are not the rear: drawn apart, left out of the rear line and the band
  const clears = ws.filter((w) => w.clear_ms != null).map((w) => ({ ms: w.clear_ms, mp: mpOf(w), milepost: w.milepost, wiu: w.wiu, after_s: (w.clear_ms - w.head_ms) / 1000 }));
  const lateS = lateClearS(clears.map((c) => c.after_s));
  const rear = clears.filter((c) => c.after_s >= 0 && c.after_s <= lateS);
  const late = clears.filter((c) => !rear.includes(c));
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

  const times = [...head, ...rear].map((p) => p.ms);
  const mps = [...head, ...rear, ...late].map((p) => p.mp);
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

/** The chart as SVG; each point carries data-ms / data-mp (tests, tooltips). `stationLabel` from /api/config. */
export function chartSvg(m, { stationLabel = "station", label = "Time and position" } = {}) {
  const { w, h, l, r: R, t: T, b: B } = m.size;
  const grid = m.yticks.map((v) => `<line x1="${l}" x2="${w - R}" y1="${m.sy(v).toFixed(1)}" y2="${m.sy(v).toFixed(1)}"/>`).join("");
  const ylab = m.yticks.map((v, i) => `<text x="${l - 6}" y="${(m.sy(v) + 4).toFixed(1)}" text-anchor="end">${i === 0 ? "MP " : ""}${num(v, 1)}</text>`).join("");
  const xlab = m.xticks.map((t) => `<text x="${m.sx(t).toFixed(1)}" y="${h - 8}" text-anchor="middle">${esc(fmtTime(t, { seconds: false }))}</text>`).join("");
  let body = "";
  if (m.station) {
    body += `<line class="tp-station" x1="${l}" x2="${w - R}" y1="${m.station.y}" y2="${m.station.y}"/>`
      + `<text class="tp-station-lbl" x="${w - R - 4}" y="${m.station.y - 5}" text-anchor="end">${esc(stationLabel)} MP ${esc(num(m.station.milepost, 2))}</text>`;
  }
  if (m.now) body += `<line class="tp-now" x1="${m.now.x}" x2="${m.now.x}" y1="${T}" y2="${h - B}"/><text class="tp-now-lbl" x="${m.now.x + 4}" y="${T + 9}">now ${esc(fmtTime(m.now.ms, { seconds: false }))}</text>`;
  if (m.head.length > 1 && m.rear.length > 0) {
    body += `<polygon class="tp-band" points="${poly(m.head)} ${poly([...m.rear].reverse())}"/>`;
  }
  if (m.head.length > 1) body += `<polyline class="tp-head" points="${poly(m.head)}"/>`;
  if (m.rear.length > 1) body += `<polyline class="tp-rear" points="${poly(m.rear)}"/>`;
  for (const [k, e] of Object.entries(m.ext)) {
    body += `<polyline class="tp-ext tp-ext-${k}" data-ext="${k}" points="${e.from.x},${e.from.y} ${e.to.x},${e.to.y}"/>`;
    if (e.ya != null) body += `<line class="tp-errbar" data-ext="${k}" x1="${e.to.x}" x2="${e.to.x}" y1="${e.ya}" y2="${e.yb}"/>`;
    if (e.xa != null) body += `<line class="tp-errbar" data-ext="${k}" x1="${e.xa}" x2="${e.xb}" y1="${e.to.y}" y2="${e.to.y}"/>`;
    body += `<circle class="tp-extpt" data-ext="${k}" cx="${e.to.x}" cy="${e.to.y}" r="3.5" data-ms="${e.to.ms}" data-mp="${e.to.mp}"><title>${esc(k === "station" ? "head at the station, extrapolated" : `${k} now, extrapolated`)} ${esc(fmtTime(e.to.ms))}${e.err_mi != null ? ` ±${num(e.err_mi, 2)} mi` : ""}${e.err_s != null ? ` ±${num(e.err_s, 0)} s` : ""}</title></circle>`;
  }
  body += m.head.map((p) => `<circle class="tp-hd" cx="${p.x}" cy="${p.y}" r="4" data-ms="${p.ms}" data-mp="${p.mp}"><title>${esc(p.name || p.wiu || "")} MP ${esc(num(p.milepost, 2))}: head ${esc(fmtTime(p.ms))}</title></circle>`).join("");
  body += m.late.map((p) => `<circle class="tp-late" cx="${p.x}" cy="${p.y}" r="3" data-ms="${p.ms}" data-mp="${p.mp}"><title>MP ${esc(num(p.milepost, 2))}: block clear ${esc(fmtTime(p.ms))}, ${esc(dur(p.after_s * 1000))} after the head: held by something else?</title></circle>`).join("");
  body += m.rear.map((p) => `<circle class="tp-rr" cx="${p.x}" cy="${p.y}" r="3.5" data-ms="${p.ms}" data-mp="${p.mp}"><title>MP ${esc(num(p.milepost, 2))}: block clear ${esc(fmtTime(p.ms))}</title></circle>`).join("");
  if (m.eot) {
    body += `<line class="tp-eot-err" x1="${m.eot.xa}" x2="${m.eot.xb}" y1="${m.eot.y}" y2="${m.eot.y}"/>`
      + `<rect class="tp-eot" x="${m.eot.x - 5}" y="${m.eot.y - 5}" width="10" height="10" transform="rotate(45 ${m.eot.x} ${m.eot.y})" data-ms="${m.eot.ms}" data-mp="${m.eot.mp}"><title>EOT ${esc(m.eot.unit ?? "")} closest approach ${esc(fmtTime(m.eot.ms))} ±${num(m.eot.err_s, 0)} s</title></rect>`
      + `<text class="tp-eot-lbl" x="${m.eot.xb + 4}" y="${m.eot.y + 13}">EOT ${esc(m.eot.unit ?? "")} closest ±${num(m.eot.err_s, 0)} s</text>`;
  }
  return `<svg class="chart tp" viewBox="0 0 ${w} ${h}" width="100%" role="img" aria-label="${esc(label)}">`
    + `<g class="grid">${grid}</g>${ylab}${xlab}${body}</svg>`;
}

/** The chart's legend line; the EOT and extrapolated keys only when they are drawn. */
export function chartLegend(m, store) {
  const items = [
    `<span><b class="k-hd">●</b> head passes (the signal behind drops) ${srcChip("itc", store.isLive("itc"))}</span>`,
    `<span><b class="k-rr">○</b> block clear behind the rear</span>`,
    `<span>shaded = the train (length × time)</span>`,
  ];
  if (m.late.length) items.push(`<span><b class="k-late">◌</b> ${m.late.length} block clear${m.late.length > 1 ? "s" : ""} more than ${Math.round(m.late_s / 60)} min after the head (at the right edge if later): not the rear</span>`);
  if (Object.keys(m.ext).length) items.push(`<span><b class="k-ext">╌</b> extrapolated, with its error bar</span>`);
  if (m.eot) items.push(`<span><b class="k-eot">◆</b> EOT closest approach ${srcChip("eot", store.isLive("eot"))}</span>`);
  return `<div class="legend">${items.join("")}</div>`;
}

// ---------------------------------------------------------------- sections

const ASP_CLASS = (a) => {
  const s = String(a || "");
  if (s === "approach" || s === "middle") return "approach";
  if (s.startsWith("diverging")) return "diverging";
  return ["clear", "restricting", "stop", "dark"].includes(s) ? s : "unknown";
};

/** "● clear → ■ stop", code numbers when the table has no name. */
export function aspectChange(w) {
  const one = (name, code) => (name ? `<i class="asp ${ASP_CLASS(name)}"></i> ${esc(words(name))}` : `<i class="asp unknown"></i> <span class="unknown">code ${esc(code ?? "?")}</span>`);
  const mark = w.aspect_status === "inferred" ? "◇ " : "";
  return `${mark}${one(w.from_aspect, w.from)} → ${one(w.to_aspect, w.to)}`;
}

export function locosHtml(r) {
  const l = locosInOrder(r);
  if (!l.length) return `<div class="body">${why(r, "locos")} <span class="muted">${esc(withStation(REASONS[r.none?.locos] || ""))}</span></div>`;
  const other = new Set((r.direction?.sources || []).filter((s) => s.radio_id && r.direction?.value && s.value !== r.direction.value).map((s) => s.radio_id));
  const rows = l.map((x) => {
    const h = x.handover;
    const ho = h ? `${esc(h.from)} → ${esc(h.to)} · ${esc(fmtTime(h.ms, { seconds: false }))} <span class="muted">${h.offset_s >= 0 ? "+" : ""}${esc(h.offset_s)} s</span>` : `<span class="muted">no handover</span>`;
    const conf = x.confidence ? `<span class="cf ${esc(x.confidence)}">${esc(x.confidence)}</span>` : "";
    const dis = other.has(x.radio_id) ? ` ${disagreeBadge("dir", "its visit as a whole runs the other way")}` : "";
    return `<tr class="row"><td class="c1">${roadHtml(x)}</td><td class="mono" data-l="radio">${esc(x.radio_id)}</td><td data-l="handover">${ho}</td><td data-l="joined">${conf}${dis}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>Road number</th><th>Radio</th><th>${esc(withStation("Handover near the station"))}</th><th>Joined</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

const EVIDENCE = {
  wayside_sequence: (s) => `Wayside sequence (${s.waysides ?? "?"} waysides)`,
  handover: (s, name) => `Handover, ${name(s.radio_id)}`,
  base_order: (s, name) => `Base order, ${name(s.radio_id)}`,
};

/** The direction's evidence table and "N of M sources agree". */
export function directionHtml(r) {
  const d = r.direction;
  if (!d?.value) return { head: "", body: `<div class="body">${why(r, "direction")} <span class="muted">${esc(withStation(REASONS[r.none?.direction] || ""))}</span></div>` };
  const byRadio = new Map((r.locos || []).map((l) => [l.radio_id, plainRoad(l)]));
  const name = (radio) => esc(byRadio.get(radio) || `radio ${radio}`);
  const arrow = dirArrow(r);
  const opposite = arrow === "▶" ? "◀" : arrow === "◀" ? "▶" : "";
  const src = d.sources || [];
  const agree = src.filter((s) => s.value === d.value).length;
  const rows = src.map((s) => {
    const f = EVIDENCE[s.method];
    const label = f ? f(s, name) : esc(words(s.method));
    const a = s.value === d.value ? arrow : opposite;
    return `<tr class="row"><td class="c1">${label} ${srcChip(s.source || "itc")}</td><td data-l="says">${a ? `${a} ` : ""}${esc(cap(s.value))}</td><td data-l="confidence"><span class="cf ${esc(s.confidence || "")}">${esc(s.confidence || "")}</span></td></tr>`;
  }).join("");
  return {
    head: `<span class="muted" style="font-weight:400">· ${esc(cap(d.value))}</span><span class="right">${agree} of ${src.length} source${src.length === 1 ? "" : "s"} agree${d.disagree ? ` ${disagreeBadge("", "the direction sources disagree")}` : ""}</span>`,
    body: `<div class="scroll"><table class="cards"><thead><tr><th>Evidence</th><th>Says</th><th>Confidence</th></tr></thead><tbody>${rows}</tbody></table></div>`,
  };
}

export function waysidesHtml(r) {
  const ws = [...(r.waysides || [])].sort((a, b) => (a.head_ms ?? 0) - (b.head_ms ?? 0));
  if (!ws.length) return `<div class="body">${why(r, "waysides")} <span class="muted">${esc(withStation(REASONS[r.none?.waysides] || ""))}</span></div>`;
  const rows = ws.map((w) => {
    const clear = w.clear_ms != null ? esc(fmtTime(w.clear_ms)) : noneMark(w.none?.clear || "no_block_clear_heard");
    const leg = w.leg?.mph != null ? `${num(w.leg.mph, 0)} <span class="err">±${num(w.leg.error_mph, 0)}</span>` : noneMark(w.none?.leg);
    return `<tr class="row" data-wiu="${esc(w.wiu)}"><td class="c1"><a href="#/wayside/${esc(w.wiu)}">${esc(w.name || w.wiu)}</a></td><td class="num" data-l="MP">${esc(num(w.milepost, 2))}</td>`
      + `<td data-l="head">${esc(fmtTime(w.head_ms))}</td><td data-l="clear">${clear}</td><td data-l="signal">${aspectChange(w)}</td><td class="num" data-l="leg">${leg}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>Wayside</th><th class="num">Milepost</th><th>Head passed</th><th>Block clear</th><th>Signal behind the head</th><th class="num">Leg speed (mph)</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** Brake pipe over the passage from the main transmitter's bursts (psi), or null. */
export function brakeSvg(bursts) {
  const pts = (bursts || []).filter((b) => b.pressure != null && (b.transmitter ?? 0) === 0).sort((a, b) => a.ts_ms - b.ts_ms);
  if (pts.length < 2) return null;
  const W = 420, H = 120, L = 34, R = 6, T = 10, B = 20;
  const x0 = pts[0].ts_ms, x1 = pts.at(-1).ts_ms;
  let y0 = Math.min(...pts.map((p) => p.pressure)), y1 = Math.max(...pts.map((p) => p.pressure));
  if (y1 - y0 < 10) { const c = (y0 + y1) / 2; y0 = c - 5; y1 = c + 5; }
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const grid = [y0, (y0 + y1) / 2, y1].map((v) => `<line x1="${L}" x2="${W - R}" y1="${sy(v).toFixed(1)}" y2="${sy(v).toFixed(1)}"/><text x="${L - 4}" y="${(sy(v) + 4).toFixed(1)}" text-anchor="end">${Math.round(v)}</text>`).join("");
  return `<svg class="chart" viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Brake pipe pressure over the passage, psi">
    <g class="grid">${grid}</g><polyline class="tp-bp" points="${pts.map((p) => `${sx(p.ts_ms).toFixed(1)},${sy(p.pressure).toFixed(1)}`).join(" ")}"/>
    <text x="${L}" y="${H - 4}">${esc(fmtTime(x0, { seconds: false }))}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${esc(fmtTime(x1, { seconds: false }))}</text>
    <text x="${(L + W) / 2}" y="${H - 4}" text-anchor="middle">psi</text></svg>`;
}

export function eotHtml(r) {
  if (!r.eot) return { head: "", body: `<div class="body">${why(r, "eot")} <span class="muted">${esc(withStation(REASONS[r.none?.eot] || ""))}</span></div>` };
  const tx = r.transmitters || [];
  const settled = tx.reduce((n, t) => n + (t.settled_bursts || 0), 0);
  const keyup = tx.filter((t) => t.keyup_only).reduce((n, t) => n + (t.bursts || 0), 0);
  const bp = r.min_pressure != null || r.max_pressure != null
    ? `${r.min_pressure === r.max_pressure ? esc(r.min_pressure) : `${esc(r.min_pressure)}–${esc(r.max_pressure)}`} psi${r.last_pressure != null ? `, last ${esc(r.last_pressure)}` : ""}`
    : why(r, "brake_pipe");
  const motion = r.eot_frames > 0 || r.moving_frames != null
    ? (r.moving_frames > 0 ? `moving (${esc(r.moving_frames)} of ${esc(r.eot_frames ?? "?")} frames)` : "not moving") : why(r, "motion");
  const d = r.speeds?.doppler;
  const dop = d?.mph != null ? fmtValue(fmtMph(d.mph), d) : why(r, "doppler", r.speed?.none);
  const txText = tx.length ? `<span class="muted">settled bursts ${settled}, key-up only ${keyup}</span>` : why(r, "transmitters");
  const join = r.eot.join === "presence_overlap"
    ? `<span class="cf possible">possible</span> <span class="muted">joined while the train approached</span>`
    : r.eot.confidence ? `<span class="cf ${esc(r.eot.confidence)}">${esc(r.eot.confidence)}</span> <span class="muted">${r.eot.join === "closest_approach" ? "by its closest approach after the head" : esc(words(r.eot.join || ""))}</span>` : "";
  const chart = brakeSvg(r.bursts);
  return {
    head: `<span class="right">unit <a href="#/eot/${esc(r.unit_addr)}">${esc(r.unit_addr)}</a> · ${esc(r.eot_frames ?? 0)} frames</span>`,
    body: `<div class="body">${chart || ""}<dl class="kv"${chart ? ` style="margin-top:6px"` : ""}>
      <dt>Joined</dt><dd>${join || "—"}</dd>
      <dt>Heard</dt><dd>${esc(fmtTime(r.eot.start_ms, { seconds: false }))} – ${esc(fmtTime(r.eot.end_ms, { seconds: false }))}</dd>
      <dt>Brake pipe</dt><dd>${bp}</dd><dt>Motion</dt><dd>${motion}</dd>
      <dt>Doppler speed</dt><dd>${dop}</dd><dt>Transmitters</dt><dd>${txText}</dd></dl>
      ${(r.bursts || []).length ? `<button class="btn" data-act="doppler" style="margin-top:8px">Show Doppler data</button><div id="tp-doppler"></div>` : ""}</div>`,
  };
}

export function hotHtml(r, store) {
  const live = store ? store.isLive("hot") : true;
  const frames = (r.hot || []).filter((f) => f.ts_ms != null);
  if (!(r.hot_frames > 0)) return `<dt>HOT commands ${srcChip("hot", live)}</dt><dd>${why(r, "hot")}</dd>`;
  const first = frames.length ? Math.min(...frames.map((f) => f.ts_ms)) : null;
  const last = frames.length ? Math.max(...frames.map((f) => f.ts_ms)) : null;
  return `<dt>HOT commands ${srcChip("hot", live)}</dt><dd>${esc(r.hot_frames)} to ${esc(r.unit_addr)}${first != null ? ` · first ${esc(fmtTime(first, { seconds: false }))}, last ${esc(fmtTime(last, { seconds: false }))}` : ""}</dd>`;
}

/** DPU band of a record: "452" / "457". */
export const dpuBandOf = (d) => (d?.freq_hz ? String(Math.floor(d.freq_hz / 1e6)) : null);

export function dpuHtml(r, store) {
  const d = r.dpu;
  const live = store.isLive("dpu");
  if (!d) return `<dt>DPU train ${srcChip("dpu", live)}</dt><dd>${why(r, "dpu")}</dd>`;
  const band = dpuBandOf(d);
  const bandNote = band && store.band && !store.band(band).live ? ` <span class="muted">· ${esc(band)} band not live</span>` : "";
  let html = `<dt>DPU train ${srcChip("dpu", live)}</dt><dd>key ${esc(d.train_key)} on ${esc(num(d.freq_hz / 1e6, 4))} MHz · joined <span class="cf ${esc(d.confidence || "")}">${esc(d.confidence || "")}</span>${bandNote}</dd>`;
  let n = 0;
  for (const u of d.units || []) {
    const s = u.state;
    if (u.role === "lead") {
      html += `<dt>Lead <span class="mono muted">${esc(u.addr)}</span></dt><dd>${s ? `throttle <b>${esc(s.throttle ?? "?")}</b> · ${esc(s.lead_mode ?? "")} · auto brake ${esc(num(s.auto_brake_psi, 1))} psi` : noneMark("no_dpu_state")}</dd>`;
    } else {
      n += 1;
      html += `<dt>Remote ${n} <span class="mono muted">${esc(u.addr)}</span></dt><dd>${s ? `brake pipe ${esc(num(s.brake_pipe_psi, 1))} psi · main reservoir ${esc(num(s.main_reservoir_psi, 0))} psi · brake cylinder ${esc(num(s.brake_cylinder_psi, 0))}${s.throttle ? ` · ${esc(s.throttle)}` : ""}` : noneMark("no_dpu_state")}</dd>`;
    }
  }
  return html;
}

// ---------------------------------------------------------------- notes and reasons

/** One join note in words. */
export function noteText(n, r) {
  const loco = (radio) => {
    const l = (r.locos || []).find((x) => x.radio_id === radio);
    return l ? plainRoad(l) : `Locomotive radio ${radio}`;
  };
  switch (n.kind) {
    case "loco_ambiguous": return `${loco(n.radio_id)} fits ${n.fits ?? "more than one"} trains: not joined.`;
    case "eot_ambiguous": return `EOT ${n.unit} fits ${n.fits ?? "more than one"} trains: not joined.`;
    case "eot_also_fits": return `EOT ${n.unit} also fits, less well: not joined.`;
    case "eot_approach_ambiguous": return `EOT ${n.unit} was heard while ${n.fits ?? "several"} trains approached: not joined.`;
    case "eot_possible": return `EOT ${n.unit} joined while the train approached (heard ${fmtTime(n.start_ms, { seconds: false })}–${fmtTime(n.end_ms, { seconds: false })}): possible until its closest approach confirms it.`;
    case "direction_disagree": return "The direction sources disagree (see Direction).";
    case "speed_disagree": return "The Doppler speed disagrees with the wayside speed.";
    default: return n.text || words(n.kind);
  }
}

/** Labels of the values with a reason, by the decoder they need (A5 keys of `none`). */
export const REASON_LABELS = {
  at_station: ["Head at station", "itc"], speed_wayside: ["Speed at station", "itc"], length: ["Length (block clearing)", "itc"],
  length_eot: ["Length (EOT after head)", "eot"], rear: ["Rear at station", "eot"], doppler: ["Doppler speed", "eot"],
  direction: ["Direction", "itc"], locos: ["Locomotives", "itc"], waysides: ["Waysides passed", "itc"], legs: ["Leg speeds", "itc"],
  eot: ["EOT", "eot"], brake_pipe: ["Brake pipe", "eot"], transmitters: ["Transmitters", "eot"], motion: ["Motion", "eot"],
  hot: ["HOT commands", "hot"], dpu: ["Distributed power", "dpu"],
};

/** "Speed at station: no wayside speed: …" for each missing value whose section is shown. */
export function reasonsList(r, vis) {
  const out = [];
  const seen = new Set();
  for (const [k, [label, s]] of Object.entries(REASON_LABELS)) {
    const code = r.none?.[k];
    if (!code || !vis[s]?.show) continue;
    // the EOT's own reason covers its values with the same reason
    if (s === "eot" && k !== "eot" && r.none.eot === code && seen.has("eot")) continue;
    if (k === "eot") seen.add("eot");
    out.push({ key: k, label: withStation(label), code, text: withStation(REASONS[code] || words(code)) });
  }
  return out;
}

export function notesHtml(r, vis) {
  const notes = (r.join_notes || []).map((n) => `<li>${esc(noteText(n, r))}</li>`).join("");
  const reasons = reasonsList(r, vis).map((x) => `<li><b>${esc(x.label)}</b>: ${esc(x.text)}</li>`).join("");
  const links = `<a href="#/train/${esc(r.id)}?view=old">Old train page</a>${r.unit_addr != null ? ` · <a href="#/raw/eot">Raw EOT frames</a>` : ""}`;
  return `<div class="body notes">${notes ? `<ul class="tp-notes">${notes}</ul>` : `<p class="muted">No ambiguous joins.</p>`}
    ${reasons ? `<h4>Why some values are missing</h4><ul class="tp-reasons">${reasons}</ul>` : ""}
    <p class="muted small">${links}</p></div>`;
}

// ---------------------------------------------------------------- the page

const card = (title, chips, body, { id = "", head = "" } = {}) =>
  `<section class="card"${id ? ` id="${id}"` : ""}><header>${title}${head || `<span class="right">${chips}</span>`}</header>${body}</section>`;

/** The whole page for a record (/api/trains/{id}) and the source store. */
export function pageHtml(r, src, { now = Date.now(), stationLabel = "station" } = {}) {
  const vis = visibility(r, src);
  const chip = (s) => srcChip(s, src.isLive(s));
  const parts = [heroHtml(r, vis, src), tilesHtml(r, vis, src)];
  if (vis.itc.show) {
    const m = chartModel(r, { now, withEot: vis.eot.show });
    parts.push(card(`Time and position <span class="muted hide-n" style="font-weight:400">· head (filled) and block clear behind the rear (hollow) at each wayside</span>`, chip("itc"),
      m ? `<div class="body scroll"><div class="tp-wrap">${chartSvg(m, { stationLabel, label: `Time and position of ${trainTitle(r, vis).text}: head and rear at each wayside` })}</div>${chartLegend(m, src)}</div>`
        : waysidesHtml(r),
      { id: "tp-chart" }));
    const d = directionHtml(r);
    parts.push(`<div class="two">${card("Locomotives", chip("itc"), locosHtml(r))}${card("Direction", "", d.body, { head: d.head })}</div>`);
  }
  const right = [];
  if (vis.eot.show) {
    const e = eotHtml(r);
    right.push(card(`Rear of train ${chip("eot")}`, "", e.body, { head: e.head, id: "tp-eot" }));
  }
  if (vis.hot.show || vis.dpu.show) {
    const kv = `${vis.hot.show ? hotHtml(r, src) : ""}${vis.dpu.show ? dpuHtml(r, src) : ""}`;
    const chips = [vis.hot.show ? chip("hot") : "", vis.dpu.show ? chip("dpu") : ""].join(" ");
    right.push(card("Head end and power", chips, `<div class="body"><dl class="kv">${kv}</dl></div>`, { id: "tp-power" }));
  }
  if (right.length) parts.push(right.length === 2 ? `<div class="two">${right.join("")}</div>` : right[0]);
  if (vis.itc.show && (r.waysides || []).length) {
    parts.push(card("Waysides passed", `${chip("itc")} · aspects are the railroad's codes, <span class="cf inferred">◇ inferred</span>`, waysidesHtml(r)));
  }
  parts.push(card("Notes from the join", "", notesHtml(r, vis)));
  const hidden = hiddenSources(vis);
  if (hidden.length) {
    parts.push(`<p class="trains-hidden muted">Hidden now: ${hidden.map((k) => NAMES[k]).join(", ")} (decoder not live${r.active ? "" : ", nothing recorded for this train"}). <a href="#/decoders">Decoders →</a></p>`);
  }
  parts.push(`<div>${LEGEND}</div>`);
  return `<div class="stack train-page">${parts.join("")}</div>`;
}
