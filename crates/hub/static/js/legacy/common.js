"use strict";
import { fmtTime, fmtDateTime } from "../fmt.js";

export const $view = document.getElementById("page");
export const decoders = new Map();
export const PER_PAGE = 20;
export const BURST_GAP_MS = 5000;       // frames closer than this belong to one radio burst
// One live section per protocol: { page, data: { page, pages, total, groups: [{ pass, last_ms, frames }] }, missed }
export const sections = { eot: { page: 1, data: null, missed: 0 }, hot: { page: 1, data: null, missed: 0 } };
export const expanded = new Set();      // "kind:passId" of unit rows whose bursts are shown
export const openBursts = new Set();    // "kind:passId:oldestFrameId" of bursts whose frames are shown
export let route = "";
/** The legacy page's argument (a DPU train id): set by the page that renders it. */
export let routeArg = "";
export function setRoute(r, arg = "") { route = r; routeArg = arg; }
/** Render the current page again (the shell sets this). */
export let rerender = () => {};
export function setRerender(f) { rerender = f; }
/** The shell passes each new /api/config here, so the old pages see the live sources. */
export function setCfg(c) { cfg = c; }
export let cfg = { speed_units: ["mph", "kmh"], map: false };

export const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
export const time = (ms) => fmtDateTime(ms);
export const clock = (ms) => fmtTime(ms);
export const dur = (ms) => {
  const s = Math.round(ms / 1000), m = Math.floor(s / 60), h = Math.floor(m / 60), d = Math.floor(h / 24);
  return s < 60 ? `${s}s` : m < 60 ? `${m}m ${s % 60}s` : h < 24 ? `${h}h ${m % 60}m` : `${d}d ${h % 24}h`;
};
export const ago = (ms) => { const s = (Date.now() - ms) / 1000; return s < 60 ? "just now" : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`; };
export const api = async (path) => { const r = await fetch(path); if (!r.ok) throw new Error(`${path}: ${r.status}`); return r.json(); };
export const yes = (b) => (b ? "yes" : "—");
export const cfgReady = api("api/config").then((c) => { cfg = c; }).catch(() => {});
// at most `d` decimals, no trailing zeros, no float noise (-79.30000305 -> -79.3)
export const num = (v, d = 3) => (v == null || Number.isNaN(+v) ? "—" : String(+(+v).toFixed(d)));
export const battClass = { ok: "ok", low: "warn", very_low: "bad", not_monitored: "muted" };
export const isHot = (f) => f.msg && f.msg.type === "hot";
export const unitOf = (f) => ((f.msg && (f.msg.eot || f.msg.hot)) || {}).unit_addr ?? f.unit_addr;
export const HOT_CMD = { status_request: "status request", emergency: "EMERGENCY brake", unknown: "unknown command" };
/** Split frames (newest first) into radio bursts: runs with gaps under BURST_GAP_MS. */
export function splitBursts(frames) {
  const out = [];
  for (const f of frames) {
    const cur = out[out.length - 1];
    if (cur && cur[cur.length - 1].ts_ms - f.ts_ms <= BURST_GAP_MS) cur.push(f);
    else out.push([f]);
  }
  return out;
}

/** Battery condition, plus the charge level when the unit reports one (many send 0 = not reported). */
export function battCell(e) {
  const cond = String(e.battery_cond ?? "").replace(/_/g, " ");
  const charge = e.battery_charge_raw ?? e.battery_charge_pct;
  const title = charge > 0 ? `charge ${e.battery_charge_raw ?? "?"}/127` : "this unit does not report a charge level";
  return `<td class="${battClass[e.battery_cond] || ""}" title="${title}">${esc(cond)}${charge > 0 ? ` · ${e.battery_charge_pct}%` : ""}</td>`;
}

export function valueCells(e) {
  return `<td>${e.pressure_psig} psi</td><td>${yes(e.motion)}</td><td>${yes(e.marker_light)}</td>
    ${battCell(e)}<td>${esc(e.arm_status)}</td>`;
}

export const fixedNote = (frames) => { const n = frames.filter((x) => x.msg.bch_corrected).length; return n ? ` · ${n} BCH-fixed` : ""; };
export const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
export const unitLink = (u) => `<a href="#/eot/${u}">${u}</a>`;
export const tog = (open) => `<span class="tog">${open ? "▾" : "▸"}</span>`;

export const IN_RANGE_MS = 5 * 60_000;
export const UNIT = { mph: [2.236936, "mph"], kmh: [3.6, "km/h"], ms: [1, "m/s"] };
export const speedText = (ms) => cfg.speed_units.map((u) => `${Math.round(ms * UNIT[u][0])} ${UNIT[u][1]}`).join(" · ");
export const NO_SPEED = {
  no_track_distance: "no track distance (set FREDHUB_LAT/LON or FREDHUB_TRACK_DISTANCE_M)",
  too_few_bursts: "too few bursts",
  no_clear_pass: "no clear pass (slow, stopped, or closest approach not heard)",
};
export function speedCell(t) {
  const s = t.speed;
  if (!s) return `<td class="muted">—</td>`;
  if (s.none) return `<td class="muted" title="${esc(NO_SPEED[s.none] || s.none)}">—</td>`;
  return `<td title="closest ${clock(s.closest_ms)}, ${s.bursts} bursts, fit ±${s.rms_hz} Hz">${speedText(s.speed_ms)}</td>`;
}
export function txCell(t) {
  const tx = t.transmitters || [];
  if (!tx.length) return `<td class="muted">—</td>`;
  const extra = tx.slice(1).filter((x) => x.frames >= 2);
  return `<td title="${esc(tx.map((x) => `${x.main ? "main" : "other"}: ${x.offset_hz} Hz, ${x.bursts} bursts, ${x.frames_per_burst} frames/burst, ${x.min_pressure ?? "?"}–${x.max_pressure ?? "?"} psi`).join("\n"))}">${extra.length ? `rear + ${extra.length} other` : "rear"}</td>`;
}
export const pct = (a, b) => (b ? `${Math.round((100 * a) / b)}%` : "—");
export const range = (t) => (t.min_pressure == null ? "—" : t.min_pressure === t.max_pressure ? `${t.min_pressure} psi` : `${t.min_pressure}–${t.max_pressure} psi`);
export const trainLink = (t, text) => `<a href="#/train/${t.unit_addr}/${t.start_ms}">${text}</a>`;
export const recordLink = (t, text) => t.id != null ? `<a href="#/train/${t.id}">${text}</a>` : text;
// joined fields (train model, 0.11.0): shown only while the decoder that supplies them is live
export const itcLive = () => !!cfg.sources?.itc?.live;
export const locoList = (t) => (t.locos || []).map((l) => esc(l.number ? `${(l.railroad || "").toUpperCase()} ${l.number}` : l.radio_id) + (l.confidence === "possible" ? "?" : "")).join(", ");
export const dirText = (t) => t.direction ? esc(t.direction.value || "") + (t.direction.disagree ? ' <span class="warn" title="the sources disagree">⚠</span>' : "") : "";
export const wsSpeed = (t) => t.speeds?.wayside ? speedText(t.speeds.wayside.mph / 2.236936) + ` <span class="muted">±${num(t.speeds.wayside.error_mph, 0)} mph</span>` : "";
export const lenText = (t) => { const l = t.length?.block || t.length?.eot; return l ? `${num(l.miles, 1)} mi <span class="muted">±${num(l.error_miles, 1)}</span>` : ""; };

