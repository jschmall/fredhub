"use strict";
import { $view, decoders, esc, clock, dur, ago, api, num } from "./common.js";

export const isStale = (d) => Date.now() - d.received_ms > 3 * 1000 * Math.max(5, d.stats.interval_s || 60);
/** A fredd switched off in compose (FREDD_ENABLED=false): reports, but decodes nothing. */
export const isDisabled = (d) => d.stats.enabled === false;
export function decoderTable() {
  if (!decoders.size) return `<div class="empty">No decoder has reported yet (fredd sends stats to its UDP/TCP outputs every FREDD_STATS_INTERVAL seconds).</div>`;
  const rows = [...decoders.values()].map((d) => {
    const s = d.stats;
    const stale = Date.now() - d.received_ms > 3 * 1000 * Math.max(5, s.interval_s || 60);
    const rt = s.realtime;
    const rtClass = rt == null ? "" : rt > 0.98 && rt < 1.02 ? "ok" : rt > 0.9 ? "warn" : "bad";
    const keyed = s.power_peak_dbfs != null && s.power_mean_dbfs != null && s.power_peak_dbfs - s.power_mean_dbfs > 10;
    if (isDisabled(d)) return `<tr>
      <td>${esc(d.key)}</td>
      <td class="${stale ? "bad" : ""}"><span class="badge" title="FREDD_ENABLED=false: the SDR is not opened">disabled</span> · ${ago(d.received_ms)}</td>
      <td class="muted" title="${esc(s.input)}">${esc(String(s.input || "").slice(0, 48))}</td>
      <td></td><td></td><td></td><td></td><td></td><td></td><td></td>
      <td class="muted">${dur(s.uptime_s * 1000)}</td>
    </tr>`;
    return `<tr>
      <td>${esc(d.key)}</td>
      <td class="${stale ? "bad" : "ok"}">${stale ? "stale" : "ok"} · ${ago(d.received_ms)}</td>
      <td class="muted" title="${esc(s.input)}">${esc(String(s.input || "").slice(0, 48))}</td>
      <td class="${rtClass}">${rt == null ? "" : rt.toFixed(3)}</td>
      <td>${num(s.power_mean_dbfs)} / <span class="${keyed ? "warn" : ""}" title="${keyed ? "a carrier keyed up in this interval" : ""}">${num(s.power_peak_dbfs)}</span></td>
      <td>${s.syncs}</td><td>${s.frames}</td><td>${s.bch_failed}</td>
      <td class="${s.overflows ? "warn" : ""}">${s.overflows}</td>
      <td class="${s.reconnects ? "warn" : ""}">${s.reconnects ?? ""}</td>
      <td class="muted">${dur(s.uptime_s * 1000)}</td>
    </tr>`;
  });
  const silent = [...decoders.values()].filter((d) => Date.now() - d.received_ms > 3 * 1000 * Math.max(5, d.stats.interval_s || 60));
  const notice = silent.map((d) => `<div class="notice">Decoder ${esc(d.key)} has not reported for ${dur(Date.now() - d.received_ms)}: no frames are being received from it.</div>`).join("");
  return `${notice}<table><tr><th>Decoder</th><th>Status</th><th>Input</th><th title="seconds of signal per second">Realtime</th><th title="channel power over the last interval, dBFS">Power mean / peak</th><th>Syncs</th><th>Frames</th><th title="failed the BCH (EOT, HOT) or checksum (DPU) check">Check failed</th><th>Overflows</th><th title="SDR device closed and reopened after a lost stream">Reconnects</th><th>Uptime</th></tr>${rows.join("")}</table>`;
}

export function renderDecoders() {
  const el = document.getElementById("decoders");
  if (el) el.innerHTML = decoderTable();
  const dd = document.getElementById("dec-detail");
  if (dd) dd.innerHTML = decoderDetail();
  const td = document.getElementById("t-dec");
  if (td) td.innerHTML = decoderSummary();
  const silent = [...decoders.values()].filter(isStale).length;
  const dc = document.getElementById("dec-cnt");
  if (dc) dc.innerHTML = silent ? `<span class="bad">${silent} silent</span>` : "";
}

export async function viewDecoders() {
  const decs = await api("api/decoders");
  decs.forEach((d) => decoders.set(d.key, d));
  $view.innerHTML = `
    <section><h2>Decoders <span class="muted">· fredd instances and channels reporting to this hub</span></h2><div id="decoders"></div></section>
    <div id="dec-detail"></div>
    <section hidden><h2>Probe channels <span class="muted">· survey of other channels · fields are shown as if the frame were EOT/HOT and may mean something else</span></h2><div id="sec-probe"></div></section>`;
  renderDecoders();
  probeRows = await api(`api/probe?limit=${PROBE_SHOW}`);
  renderProbes();
}

/** All fields of each decoder's latest stats message. */
export function decoderDetail() {
  const fmt = (k, v) => (v == null ? "—" : typeof v === "number" ? (k.endsWith("_s") && v > 120 ? `${num(v)} (${dur(v * 1000)})` : num(v)) : typeof v === "object" ? esc(JSON.stringify(v)) : esc(v));
  return [...decoders.values()].map((d) => `<section><h2>${esc(d.key)} <span class="muted">· last report ${ago(d.received_ms)}</span></h2>
    <dl class="kv">${Object.entries(d.stats).filter(([k]) => k !== "type").map(([k, v]) => `<dt>${esc(k)}</dt><dd>${fmt(k, v)}</dd>`).join("")}</dl></section>`).join("");
}

export function decoderSummary() {
  if (!decoders.size) return `<span class="muted">none</span>`;
  const byKey = new Map();
  const off = [...decoders.values()].filter((d) => isDisabled(d) && !isStale(d)).length;
  for (const d of decoders.values()) {
    if (isDisabled(d)) continue;
    const k = String(d.stats.input || d.key);
    byKey.set(k, (byKey.get(k) || true) && !isStale(d));
  }
  const ok = [...byKey.values()].filter(Boolean).length, n = byKey.size;
  const offNote = off ? ` · ${off} disabled` : "";
  return `<a href="#/decoders" class="${ok === n ? "ok" : "bad"}" style="text-decoration:none">${ok === n ? "ok" : `${n - ok} silent`}</a> <span class="muted" style="font-size:13px">${n} input${n === 1 ? "" : "s"}${offNote}</span>`;
}

// Probe channels (fredd --probe): survey of unknown traffic, shown only when used.
export let probeRows = [];
export const PROBE_SHOW = 15;
export const hasProbes = () => probeRows.length || [...decoders.values()].some((d) => String(d.stats.channel || "").startsWith("probe-"));
export function probeRow(r) {
  const k = r.probe_as, f = r[k] || {};
  const what = k === "hot" ? `HOT ${esc(f.command || "")}` : `EOT ${f.pressure_psig ?? "?"} psi${f.motion ? " · moving" : ""}`;
  return `<tr><td>${clock(r.ts_ms)}</td><td>${(r.freq_hz / 1e6).toFixed(4)} MHz</td><td>${k.toUpperCase()}${r.inverted ? " (mark/space swapped)" : ""}</td>
    <td>${esc(f.unit_addr)}</td><td>${what}</td><td>${num(r.freq_offset_hz, 1)} Hz</td><td>${num(r.level_dbfs, 1)} dBFS</td>
    <td>${r.bch_corrected ? `${r.bch_corrected} fixed` : "clean"}</td><td class="muted">${esc(r.raw)}</td></tr>`;
}
export function renderProbes() {
  const el = document.getElementById("sec-probe");
  if (!el) return;
  el.parentElement.hidden = !hasProbes();
  el.innerHTML = probeRows.length
    ? `<table><thead><tr><th>Time</th><th>Channel</th><th>Framing</th><th>Unit</th><th>Fields (as decoded)</th><th>Carrier offset</th><th>Signal</th><th>BCH</th><th>Raw</th></tr></thead>
       ${probeRows.slice(0, PROBE_SHOW).map(probeRow).join("")}</table>`
    : `<div class="empty">Nothing with EOT or HOT framing heard on the probe channels yet.</div>`;
}


/** A probe frame arrived on the live socket. */
export function onLiveProbe(m) {
  probeRows.unshift({ ...m.msg, ts_ms: m.ts_ms });
  probeRows.length = Math.min(probeRows.length, PROBE_SHOW);
}
