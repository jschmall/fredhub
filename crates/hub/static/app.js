"use strict";
const $view = document.getElementById("view");
const $conn = document.getElementById("conn");
const decoders = new Map();
const PER_PAGE = 20;
const BURST_GAP_MS = 5000;       // frames closer than this belong to one radio burst
// One live section per protocol: { page, data: { page, pages, total, groups: [{ pass, last_ms, frames }] }, missed }
const sections = { eot: { page: 1, data: null, missed: 0 }, hot: { page: 1, data: null, missed: 0 } };
const expanded = new Set();      // "kind:passId" of unit rows whose bursts are shown
const openBursts = new Set();    // "kind:passId:oldestFrameId" of bursts whose frames are shown
let route = "";
let cfg = { speed_units: ["mph", "kmh"], map: false };
let trainHours = 24;

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const time = (ms) => new Date(ms).toLocaleString();
const clock = (ms) => new Date(ms).toLocaleTimeString();
const dur = (ms) => {
  const s = Math.round(ms / 1000), m = Math.floor(s / 60), h = Math.floor(m / 60), d = Math.floor(h / 24);
  return s < 60 ? `${s}s` : m < 60 ? `${m}m ${s % 60}s` : h < 24 ? `${h}h ${m % 60}m` : `${d}d ${h % 24}h`;
};
const ago = (ms) => { const s = (Date.now() - ms) / 1000; return s < 60 ? "just now" : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`; };
const api = async (path) => { const r = await fetch(path); if (!r.ok) throw new Error(`${path}: ${r.status}`); return r.json(); };
const yes = (b) => (b ? "yes" : "—");
const cfgReady = api("api/config").then((c) => { cfg = c; }).catch(() => {});
// at most `d` decimals, no trailing zeros, no float noise (-79.30000305 -> -79.3)
const num = (v, d = 3) => (v == null || Number.isNaN(+v) ? "—" : String(+(+v).toFixed(d)));
const battClass = { ok: "ok", low: "warn", very_low: "bad", not_monitored: "muted" };
const isHot = (f) => f.msg && f.msg.type === "hot";
const unitOf = (f) => ((f.msg && (f.msg.eot || f.msg.hot)) || {}).unit_addr ?? f.unit_addr;
const HOT_CMD = { status_request: "status request", emergency: "EMERGENCY brake", unknown: "unknown command" };
/** HOT command shown across the five EOT value columns. */
function hotCells(f) {
  const h = f.msg.hot || {};
  const em = h.command === "emergency";
  const code = h.command === "unknown" ? ` 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")}` : "";
  return `<td colspan="5"><span class="tag hot">HOT</span> <span class="${em ? "bad" : ""}">${esc(HOT_CMD[h.command] || h.command)}${code}</span>${h.parity_ok === false ? ' <span class="muted" title="trailing parity bit did not match">· parity</span>' : ""}</td>`;
}

function frameRow(f, isNew, sub = false) {
  const e = f.msg.eot || {};
  return `<tr class="${isNew ? "new" : ""}${sub ? " sub" : ""}">${sub ? "<td></td>" : ""}
    <td>${clock(f.ts_ms)}</td>
    <td><a href="#/unit/${unitOf(f)}">${unitOf(f)}</a></td>
    ${isHot(f) ? hotCells(f) : valueCells(e)}
    <td class="muted">${num(f.msg.level_dbfs, 1)} dB${!sub && f.msg.bch_corrected ? " · fixed " + f.msg.bch_corrected : ""}</td>
    ${sub
      ? `<td class="muted">${f.msg.bch_corrected ? "BCH fixed " + f.msg.bch_corrected : ""}</td><td class="muted">${esc(f.msg.station || "")}</td>`
      : `<td class="muted">${esc(f.msg.station || "")}</td><td><a href="#/pass/${f.pass_id}">#${f.pass_id}</a></td>`}
  </tr>`;
}
const frameHead = `<tr><th>Time</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Station</th><th>Pass</th></tr>`;

function passTable(passes, showUnit = true) {
  if (!passes.length) return `<div class="empty">No passes yet.</div>`;
  return `<table><tr><th>Pass</th>${showUnit ? "<th>Unit</th>" : ""}<th>Start</th><th>Duration</th><th>Frames</th><th>HOT</th><th>Pressure (min–max)</th><th>Moving</th><th>Station</th></tr>
  ${passes.map((p) => `<tr><td><a href="#/pass/${p.id}">#${p.id}</a></td>
    ${showUnit ? `<td><a href="#/unit/${p.unit_addr}">${p.unit_addr}</a></td>` : ""}
    <td>${time(p.start_ms)}</td><td>${dur(p.end_ms - p.start_ms)}</td><td>${p.frames}</td><td>${p.hot_frames || ""}</td>
    <td>${p.min_pressure == null ? "—" : `${p.min_pressure}–${p.max_pressure} psi`}</td><td>${p.moving_frames}/${p.frames}</td><td class="muted">${esc(p.station || "")}</td></tr>`).join("")}</table>`;
}

const isStale = (d) => Date.now() - d.received_ms > 3 * 1000 * Math.max(5, d.stats.interval_s || 60);
/** A fredd switched off in compose (FREDD_ENABLED=false): reports, but decodes nothing. */
const isDisabled = (d) => d.stats.enabled === false;
function decoderTable() {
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

function renderDecoders() {
  const el = document.getElementById("decoders");
  if (el) el.innerHTML = decoderTable();
  const dd = document.getElementById("dec-detail");
  if (dd) dd.innerHTML = decoderDetail();
  const td = document.getElementById("t-dec");
  if (td) td.innerHTML = decoderSummary();
  const silent = [...decoders.values()].filter(isStale).length;
  document.getElementById("dec-cnt").innerHTML = silent ? `<span class="bad">${silent} silent</span>` : "";
}

/** Split frames (newest first) into radio bursts: runs with gaps under BURST_GAP_MS. */
function splitBursts(frames) {
  const out = [];
  for (const f of frames) {
    const cur = out[out.length - 1];
    if (cur && cur[cur.length - 1].ts_ms - f.ts_ms <= BURST_GAP_MS) cur.push(f);
    else out.push([f]);
  }
  return out;
}

/** Battery condition, plus the charge level when the unit reports one (many send 0 = not reported). */
function battCell(e) {
  const cond = String(e.battery_cond ?? "").replace(/_/g, " ");
  const charge = e.battery_charge_raw ?? e.battery_charge_pct;
  const title = charge > 0 ? `charge ${e.battery_charge_raw ?? "?"}/127` : "this unit does not report a charge level";
  return `<td class="${battClass[e.battery_cond] || ""}" title="${title}">${esc(cond)}${charge > 0 ? ` · ${e.battery_charge_pct}%` : ""}</td>`;
}

function valueCells(e) {
  return `<td>${e.pressure_psig} psi</td><td>${yes(e.motion)}</td><td>${yes(e.marker_light)}</td>
    ${battCell(e)}<td>${esc(e.arm_status)}</td>`;
}

const fixedNote = (frames) => { const n = frames.filter((x) => x.msg.bch_corrected).length; return n ? ` · ${n} BCH-fixed` : ""; };
const plural = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;
const unitLink = (u) => `<a href="#/unit/${u}">${u}</a>`;
const tog = (open) => `<span class="tog">${open ? "▾" : "▸"}</span>`;

// ---- EOT section: unit pass -> bursts -> frames ----
const EOT_HEAD = `<thead><tr><th></th><th>Last heard</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Frames</th><th>Pass</th></tr></thead>`;

/** Signal details of one frame: audio level, RF level, carrier offset; raw bits as a tooltip. */
function sigCell(f) {
  const m = f.msg;
  const parts = [`${num(m.level_dbfs, 1)} dB`];
  if (m.rf_dbfs != null) parts.push(`RF ${num(m.rf_dbfs, 1)} dBFS`);
  if (m.freq_offset_hz != null) parts.push(`${m.freq_offset_hz > 0 ? "+" : ""}${num(m.freq_offset_hz, 0)} Hz`);
  return `<td class="muted" title="${esc(m.raw ? `raw ${m.raw}` : "")}">${parts.join(" · ")}</td>`;
}

function eotFrameRow(f) {
  return `<tr class="sub"><td></td><td>${clock(f.ts_ms)}</td><td>${unitLink(unitOf(f))}</td>${valueCells(f.msg.eot || {})}
    ${sigCell(f)}<td class="muted">${f.msg.bch_corrected ? "BCH fixed " + f.msg.bch_corrected : ""}</td><td></td></tr>`;
}

function eotGroup(g, flash) {
  const p = g.pass, f = g.frames[0], key = `eot:${p.id}`, open = expanded.has(key);
  const bursts = splitBursts(g.frames), more = p.frames > g.frames.length;
  const rows = !open ? "" : bursts.map((bf) => {
    const bk = `${key}:${bf[bf.length - 1].id}`, bo = openBursts.has(bk), h = bf[0];
    return `<tr class="sub burst2" data-burst="${bk}"><td></td><td>${tog(bo)} ${clock(h.ts_ms)}</td><td class="muted">burst</td>
        ${valueCells(h.msg.eot || {})}<td class="muted">${num(h.msg.level_dbfs, 1)} dB</td>
        <td>${bf.length} <span class="muted">frame${bf.length === 1 ? "" : "s"}${fixedNote(bf)}</span></td><td></td></tr>
      ${bo ? bf.map(eotFrameRow).join("") : ""}`;
  }).join("") + (more ? `<tr class="sub"><td></td><td colspan="10" class="muted">… ${p.frames - g.frames.length} older frames on the <a href="#/pass/${p.id}">pass page</a></td></tr>` : "");
  return `<tbody class="${flash ? "new" : ""}">
    <tr class="burst" data-toggle="${key}">
      <td class="tog">${open ? "▾" : "▸"}</td><td>${clock(g.last_ms ?? f.ts_ms)}</td><td>${unitLink(p.unit_addr)}</td>
      ${valueCells(f.msg.eot || {})}
      <td class="muted">${num(f.msg.level_dbfs, 1)} dB</td>
      <td><b>${p.frames}</b> <span class="muted">frames · ${bursts.length}${more ? "+" : ""} burst${bursts.length === 1 ? "" : "s"}${p.end_ms > p.start_ms ? " · " + dur((g.last_ms ?? p.end_ms) - p.start_ms) : ""}</span></td>
      <td><a href="#/pass/${p.id}">#${p.id}</a></td>
    </tr>${rows}
  </tbody>`;
}

// ---- HOT section: unit -> transmissions -> frames ----
const HOT_HEAD = `<thead><tr><th></th><th>Last heard</th><th>Unit addressed</th><th>Command</th><th>Frames</th><th title="trailing odd-parity bit">Parity</th><th>Signal</th><th>Pass</th></tr></thead>`;

function cmdCell(frames) {
  const em = frames.some((x) => (x.msg.hot || {}).command === "emergency");
  if (em) return `<td><span class="bad"><b>EMERGENCY brake</b></span></td>`;
  const h = frames[0].msg.hot || {};
  const code = h.command === "unknown" ? ` 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")}` : "";
  return `<td>${esc(HOT_CMD[h.command] || h.command)}${code}</td>`;
}
function parityCell(frames) {
  const bad = frames.filter((x) => (x.msg.hot || {}).parity_ok === false).length;
  return bad ? `<td class="warn">${bad} failed</td>` : `<td class="ok">ok</td>`;
}

function hotFrameRow(f) {
  const h = f.msg.hot || {};
  return `<tr class="sub"><td></td><td>${clock(f.ts_ms)}</td><td>${unitLink(unitOf(f))}</td>${cmdCell([f])}
    <td class="muted">code 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")} · header ${h.header ?? "?"}${f.msg.bch_corrected ? " · BCH fixed " + f.msg.bch_corrected : ""}</td>
    ${parityCell([f])}${sigCell(f)}<td></td></tr>`;
}

function hotGroup(g, flash) {
  const p = g.pass, f = g.frames[0], key = `hot:${p.id}`, open = expanded.has(key);
  const tx = splitBursts(g.frames), n = p.hot_frames || g.frames.length, more = n > g.frames.length;
  const rows = !open ? "" : tx.map((bf) => {
    const bk = `${key}:${bf[bf.length - 1].id}`, bo = openBursts.has(bk), h = bf[0];
    return `<tr class="sub burst2" data-burst="${bk}"><td></td><td>${tog(bo)} ${clock(h.ts_ms)}</td><td class="muted">transmission</td>
        ${cmdCell(bf)}<td>${bf.length} <span class="muted">frame${bf.length === 1 ? "" : "s"}${fixedNote(bf)}</span></td>
        ${parityCell(bf)}<td class="muted">${num(h.msg.level_dbfs, 1)} dB</td><td></td></tr>
      ${bo ? bf.map(hotFrameRow).join("") : ""}`;
  }).join("") + (more ? `<tr class="sub"><td></td><td colspan="7" class="muted">… ${n - g.frames.length} older frames on the <a href="#/pass/${p.id}">pass page</a></td></tr>` : "");
  return `<tbody class="${flash ? "new" : ""}">
    <tr class="burst" data-toggle="${key}">
      <td class="tog">${open ? "▾" : "▸"}</td><td>${clock(g.last_ms ?? f.ts_ms)}</td><td>${unitLink(p.unit_addr)} <span class="muted" title="whether the EOT unit with this address was heard in the same pass">${p.frames ? `· EOT heard (${p.frames})` : "· EOT not heard"}</span></td>
      ${cmdCell(g.frames)}
      <td><b>${n}</b> <span class="muted">frame${n === 1 ? "" : "s"} · ${plural(tx.length, "transmission")}${more ? "+" : ""}</span></td>
      ${parityCell(g.frames)}<td class="muted">${num(f.msg.level_dbfs, 1)} dB</td>
      <td><a href="#/pass/${p.id}">#${p.id}</a></td>
    </tr>${rows}
  </tbody>`;
}

// ---- shared section plumbing ----
const KIND = {
  eot: { head: EOT_HEAD, group: eotGroup, empty: "No EOT frames yet." },
  hot: { head: HOT_HEAD, group: hotGroup, empty: "No HOT commands yet (fredd needs FREDD_PROTOCOLS=eot,hot or hot)." },
};

function pager(kind, d) {
  if (!d || d.pages <= 1) return "";
  const btn = (n, label = n, dis = false) => `<button data-page="${n}" ${dis ? "disabled" : ""} class="${n === d.page && label === n ? "cur" : ""}">${label}</button>`;
  const nums = [];
  for (let n = 1; n <= d.pages; n++) {
    if (n === 1 || n === d.pages || Math.abs(n - d.page) <= 2) nums.push(btn(n));
    else if (nums[nums.length - 1] !== "…") nums.push("…");
  }
  return `<div class="pager">${btn(d.page - 1, "‹ Prev", d.page <= 1)}${nums.join("")}${btn(d.page + 1, "Next ›", d.page >= d.pages)}
    <span class="muted">${`${d.total} unit pass${d.total === 1 ? "" : "es"}`}</span></div>`;
}

function renderSection(kind, flashId) {
  const el = document.getElementById(`sec-${kind}`), sec = sections[kind], d = sec.data, K = KIND[kind];
  if (!el || !d) return;
  const note = sec.missed && sec.page !== 1 ? `<div class="notice">${plural(sec.missed, "new frame")} since you left page 1 · <button data-page="1">Back to page 1</button></div>` : "";
  el.innerHTML = d.groups.length
    ? `${note}<table class="bursts">${K.head}${d.groups.map((g) => K.group(g, g.pass.id === flashId)).join("")}</table>${pager(kind, d)}`
    : `<div class="empty">${K.empty}</div>`;
}

async function loadSection(kind, page) {
  const sec = sections[kind];
  sec.page = page;
  if (page === 1) sec.missed = 0;
  sec.data = await api(`api/bursts?kind=${kind}&page=${page}&per_page=${PER_PAGE}`);
  renderSection(kind);
}

function wireSection(kind) {
  const el = document.getElementById(`sec-${kind}`);
  el.addEventListener("click", (ev) => {
    const pg = ev.target.closest("[data-page]");
    if (pg && !pg.disabled) { loadSection(kind, +pg.dataset.page).then(() => el.parentElement.scrollIntoView({ block: "start" })); return; }
    if (ev.target.closest("a")) return;
    const br = ev.target.closest("[data-burst]");
    if (br) { const k = br.dataset.burst; openBursts.has(k) ? openBursts.delete(k) : openBursts.add(k); renderSection(kind); return; }
    const row = ev.target.closest("[data-toggle]");
    if (!row) return;
    const k = row.dataset.toggle;
    expanded.has(k) ? expanded.delete(k) : expanded.add(k);
    renderSection(kind);
  });
}

const SECTION_NOTE = {
  eot: "end-of-train, rear → head · click a unit for its bursts, a burst for its frames · hover a frame's signal for its raw bits",
  hot: "head-of-train, head → rear · click a unit for its transmissions, a transmission for its frames",
};
async function viewDecodes(kind) {
  const t = (await api("api/stats")).totals;
  $view.innerHTML = kind === "eot"
    ? `<div class="tiles">
        <div class="tile"><small>EOT frames</small><b id="t-frames">${t.frames}</b></div>
        <div class="tile"><small>Train passes</small><b id="t-passes">${t.passes}</b></div>
        <div class="tile"><small>EOT units</small><b>${t.units}</b></div>
        <div class="tile"><small>Last frame</small><b id="t-last" style="font-size:16px">${t.last_frame_ms ? ago(t.last_frame_ms) : "never"}</b></div></div>
      <section><h2>EOT decodes <span class="muted">· ${SECTION_NOTE.eot}</span></h2><div id="sec-eot"></div></section>`
    : `<div class="tiles">
        <div class="tile"><small>HOT commands</small><b id="t-hot">${t.hot_frames ?? 0}</b></div>
        <div class="tile"><small>Last frame</small><b id="t-last" style="font-size:16px">${t.last_frame_ms ? ago(t.last_frame_ms) : "never"}</b></div></div>
      <section><h2>HOT decodes <span class="muted">· ${SECTION_NOTE.hot}</span></h2><div id="sec-hot"></div></section>`;
  wireSection(kind);
  await loadSection(kind, sections[kind].page);
}

async function viewDecoders() {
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
function decoderDetail() {
  const fmt = (k, v) => (v == null ? "—" : typeof v === "number" ? (k.endsWith("_s") && v > 120 ? `${num(v)} (${dur(v * 1000)})` : num(v)) : typeof v === "object" ? esc(JSON.stringify(v)) : esc(v));
  return [...decoders.values()].map((d) => `<section><h2>${esc(d.key)} <span class="muted">· last report ${ago(d.received_ms)}</span></h2>
    <dl class="kv">${Object.entries(d.stats).filter(([k]) => k !== "type").map(([k, v]) => `<dt>${esc(k)}</dt><dd>${fmt(k, v)}</dd>`).join("")}</dl></section>`).join("");
}

// ---- dashboard ----
const IN_RANGE_MS = 5 * 60_000;
async function viewDashboard() {
  const [stats, decs, tr, dpu] = await Promise.all([api("api/stats"), api("api/decoders"), api("api/trains?hours=24"), api("api/dpu?hours=1"), cfgReady]);
  decs.forEach((d) => decoders.set(d.key, d));
  const t = stats.totals, now = Date.now();
  tr.trains = tr.trains.filter((x) => x.unit_addr != null); // EOT/HOT presences (the joined records' EOT part)
  const near = tr.trains.filter((x) => now - x.end_ms < IN_RANGE_MS);
  const last = tr.trains.find((x) => x.kind === "train");
  const kindName = { train: "train", polling: "loco polling", idle: "idle unit" };
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Decoders</small><b id="t-dec">${decoderSummary()}</b></div>
      <div class="tile"><small>In range now</small><b>${near.length ? near.map((x) => trainLink(x, x.unit_addr)).join(" ") : "—"}</b></div>
      <div class="tile"><small>DPU in range</small><b id="t-dpu" style="font-size:16px" title="distributed power channels in use, MHz">${dpuTile(dpu.trains)}</b></div>
      <div class="tile"><small>Last train</small><b style="font-size:16px">${last ? `${trainLink(last, last.unit_addr)} · ${ago(last.end_ms)}${last.speed && last.speed.speed_ms ? ` · ${speedText(last.speed.speed_ms)}` : ""}` : "—"}</b></div>
      <div class="tile"><small>EOT frames</small><b id="t-frames">${t.frames}</b></div>
      <div class="tile"><small>HOT commands</small><b id="t-hot">${t.hot_frames ?? 0}</b></div>
      <div class="tile"><small>Units heard</small><b>${t.units}</b></div>
      <div class="tile"><small>Last frame</small><b id="t-last" style="font-size:16px">${t.last_frame_ms ? ago(t.last_frame_ms) : "never"}</b></div>
    </div>
    <div id="mapslot"></div>
    <section><h2>Last 24 hours <span class="muted">· <a href="#/trains">all trains</a></span></h2>
    ${tr.trains.length ? `<table><tr><th>Unit</th><th>Kind</th><th>Last heard</th><th>In range</th><th>EOT</th><th>HOT</th><th>Brake pipe</th><th>Speed</th></tr>
      ${tr.trains.slice(0, 10).map((x) => `<tr><td>${trainLink(x, x.unit_addr)}</td><td>${kindName[x.kind]}${now - x.end_ms < IN_RANGE_MS ? ' <span class="ok">● in range</span>' : ""}</td><td>${ago(x.end_ms)}</td><td>${dur(x.end_ms - x.start_ms)}</td><td>${x.eot_frames || ""}</td><td>${x.hot_frames || ""}</td><td>${range(x)}</td>${speedCell(x)}</tr>`).join("")}</table>`
      : `<div class="empty">Nothing heard in the last 24 hours.</div>`}</section>`;
  showMap(document.getElementById("mapslot"));
}

function decoderSummary() {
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

// ---- map (dashboard) ----
const TILES = {
  carto: {
    name: "CARTO", maxNativeZoom: 20,
    light: ["https://basemaps.cartocdn.com/rastertiles/light_all/{z}/{x}/{y}{r}.png?key={key}"],
    dark: ["https://basemaps.cartocdn.com/rastertiles/dark_all/{z}/{x}/{y}{r}.png?key={key}"],
    needsKey: true,
    attribution: '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors &copy; <a href="https://carto.com/attributions">CARTO</a>',
  },
  osm: {
    name: "OpenStreetMap", maxNativeZoom: 19,
    light: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"],
    dark: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"], darkFilter: true,
    attribution: '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors',
  },
  esri: {
    name: "Esri gray", maxNativeZoom: 16,
    light: ["https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Base/MapServer/tile/{z}/{y}/{x}",
            "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Reference/MapServer/tile/{z}/{y}/{x}"],
    dark: ["https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer/tile/{z}/{y}/{x}",
           "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}"],
    attribution: 'Tiles &copy; <a href="https://www.esri.com/">Esri</a> &mdash; Esri, HERE, Garmin, &copy; OpenStreetMap contributors, and the GIS User Community',
  },
};
const M = { map: null, groups: {}, kind: null, note: "" };
const baseKinds = () => Object.keys(TILES).filter((k) => !TILES[k].needsKey || cfg.carto_key);
const isDark = () => document.documentElement.dataset.dark === "1";
const $mapbox = document.getElementById("mapbox");

function fillBase(kind) {
  const T = TILES[kind], g = M.groups[kind], dark = isDark();
  g.clearLayers();
  (dark ? T.dark : T.light).forEach((url) => g.addLayer(L.tileLayer(url, {
    maxZoom: 19, maxNativeZoom: T.maxNativeZoom, attribution: T.attribution, key: encodeURIComponent(cfg.carto_key || ""),
    className: dark && T.darkFilter ? "tiles-dark" : "",
  })));
}

async function initMap() {
  const map = L.map($mapbox, { zoomControl: true }).setView([cfg.lat, cfg.lon], 12);
  M.map = map;
  const bases = {};
  // CARTO tiles need a key (FREDHUB_CARTO_KEY); without one they are watermarked, so not offered
  for (const k of baseKinds()) { M.groups[k] = L.layerGroup(); fillBase(k); bases[TILES[k].name] = M.groups[k]; }
  const saved = localStorage.getItem("fredhub-tiles");
  M.kind = baseKinds().includes(saved) ? saved : baseKinds().includes(cfg.map_tiles) ? cfg.map_tiles : "osm";
  M.groups[M.kind].addTo(map);
  const orm = L.tileLayer("https://{s}.tiles.openrailwaymap.org/standard/{z}/{x}/{y}.png", {
    maxZoom: 19, subdomains: "abc", className: "orm-overlay",
    attribution: '<a href="https://www.openrailwaymap.org/">OpenRailwayMap</a> (CC-BY-SA)',
  }).addTo(map);
  const lines = L.layerGroup().addTo(map);
  M.beacons = L.layerGroup().addTo(map);
  M.waysides = L.layerGroup().addTo(map);
  L.control.layers(bases, { OpenRailwayMap: orm, "Nearby lines (OSM data)": lines, "ITC beacons": M.beacons, "ITC waysides": M.waysides }).addTo(map);
  map.on("baselayerchange", (e) => {
    const k = baseKinds().find((x) => M.groups[x] === e.layer);
    if (k) { M.kind = k; localStorage.setItem("fredhub-tiles", k); }
  });
  L.circleMarker([cfg.lat, cfg.lon], { radius: 7, color: "#c2410c", weight: 2, fillOpacity: 0.9 }).addTo(map).bindTooltip("Station");
  loadBeacons();
  loadWaysides();
  setInterval(loadWaysides, 30000);
  let t;
  try { t = await api("api/tracks"); } catch (_) { M.note = "Railway lines not fetched yet (the hub retries after a few minutes, then hourly)."; return; }
  for (const l of t.lines) {
    const main = l.usage === "main" && !l.service;
    L.polyline(l.coords, { color: main ? "#2563eb" : "#64748b", weight: main ? 4 : 2, opacity: main ? 0.55 : 0.45 })
      .bindTooltip(esc([l.name, l.usage, l.service].filter(Boolean).join(" · ") || "railway")).addTo(lines);
  }
  const km = (m) => `${m >= 1000 ? `${(m / 1000).toFixed(2)} km` : `${Math.round(m)} m`} (${(m / 1609.344).toFixed(2)} mi)`;
  const parts = [];
  for (const [n, label] of [[t.nearest_main, "nearest main line"], [t.nearest, "nearest track"]]) {
    if (!n || (label === "nearest track" && t.nearest_main && n.line_id === t.nearest_main.line_id)) continue;
    L.polyline([[cfg.lat, cfg.lon], n.point], { color: "#c2410c", dashArray: "6 6", weight: 2 }).addTo(map);
    parts.push(`${label} ${km(n.distance_m)}${n.name ? ` · ${esc(n.name)}` : ""}`);
  }
  const src = (cfg.track_distance_source || "").replace(/_/g, " ");
  M.note = `${parts.join(" · ") || "no railway line within the search radius"} · speed estimate uses ${cfg.track_distance_m == null ? "no distance" : `${km(cfg.track_distance_m)} (${esc(src)})`} · ${t.lines.length} lines within ${t.radius_m / 1000} km`;
}

// ITC beacons: a fixed symbol per base station; each captured beacon sends out one ring.
const BEACON_STALE_MS = 5 * 60000;
const beacons = new Map();       // base id -> { marker, data }
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
const BEACON_SVG = '<svg viewBox="0 0 20 20" aria-hidden="true"><circle class="disc" cx="10" cy="10" r="9"/><circle class="dot" cx="10" cy="10" r="2"/><path d="M6.8 6.8a4.5 4.5 0 0 0 0 6.4M13.2 6.8a4.5 4.5 0 0 1 0 6.4"/></svg>';

function beaconPopup(b) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  return `<b>ITC base <span class="mono">${esc(b.base_id)}</span></b><dl class="kv beacon-kv">
    ${row("Last heard", `${ago(b.last_ms)} (${clock(b.last_ms)})`)}${row("Beacons", esc(b.beacons))}
    ${row("Own channel", esc(b.local_channel ?? "—"))}${row("Heard on", esc(b.channel ?? "—"))}${row("Utilisation (raw)", esc(b.util_raw ?? "—"))}
    ${row("Position", `${num(b.lat, 5)}, ${num(b.lon, 5)}`)}</dl>`;
}
function dimStale(x) {
  const el = x.marker.getElement();
  if (el) el.classList.toggle("stale", Date.now() - x.data.last_ms > BEACON_STALE_MS);
}
function putBeacon(b) {
  let x = beacons.get(b.base_id);
  if (!x) {
    const icon = L.divIcon({ className: "beacon", html: BEACON_SVG, iconSize: [20, 20] });
    x = { data: b, marker: L.marker([b.lat, b.lon], { icon, title: `ITC base ${b.base_id}`, alt: `ITC base ${b.base_id}` }) };
    x.marker.bindPopup(() => beaconPopup(x.data)).on("add", () => dimStale(x)).addTo(M.beacons);
    beacons.set(b.base_id, x);
    if (beacons.size === 1) addBeaconButton();
  } else if (b.last_ms >= x.data.last_ms) {
    if (b.lat !== x.data.lat || b.lon !== x.data.lon) x.marker.setLatLng([b.lat, b.lon]);
    x.data = b;
    if (x.marker.isPopupOpen()) x.marker.getPopup().update();
  }
  dimStale(x);
  return x;
}
function ping(x) {
  const el = x.marker.getElement();
  // not drawn: no ring (animations would pile up and all play when the map comes back)
  if (!el || !el.offsetParent || document.hidden) return;
  const ring = document.createElement("i");
  ring.className = reducedMotion.matches ? "ring still" : "ring";
  el.appendChild(ring);
  setTimeout(() => ring.remove(), 2600);
}
function addBeaconButton() {
  const c = L.control({ position: "topleft" });
  c.onAdd = () => {
    const div = L.DomUtil.create("div", "leaflet-bar"), a = L.DomUtil.create("a", "beacon-fit", div);
    a.href = "#"; a.title = "Show all ITC beacons"; a.setAttribute("role", "button"); a.setAttribute("aria-label", a.title);
    a.innerHTML = BEACON_SVG;
    L.DomEvent.disableClickPropagation(div);
    L.DomEvent.on(a, "click", (e) => {
      L.DomEvent.preventDefault(e);
      M.beacons.addTo(M.map);
      M.map.fitBounds([[cfg.lat, cfg.lon], ...[...beacons.values()].map((x) => x.marker.getLatLng())], { padding: [40, 40] });
    });
    return div;
  };
  c.addTo(M.map);
}
async function loadBeacons() {
  try { (await api("api/itc")).bases.forEach(putBeacon); } catch (_) {}
}
/** A beacon arrived (m.ping: it was sent just now). Before the map exists there is nothing to draw: it loads the list itself. */
function onLiveBeacon(m) {
  if (!M.map) return;
  const x = putBeacon(m.base);
  if (m.ping) ping(x);
}
setInterval(() => beacons.forEach(dimStale), 30000);

// ITC waysides: a point per wayside with an imported position, coloured by its current state.
// Hidden while no ITC decoder is live (the state would be old).
const WS_STATES = {
  proceed: ["#16a34a", "a signal shows a proceed aspect"],
  restricting: ["#d97706", "a signal at restricting"],
  stop: ["#dc2626", "signals at stop"],
  dark: ["#64748b", "signals dark"],
  unknown: ["#a855f7", "codes without a name, or layout unknown"],
  none: ["#94a3b8", "not heard yet"],
};
function wsState(w) {
  if (!w.status) return "none";
  const a = (w.devices || []).filter((d) => d.device === "signal").map((d) => d.aspect || "");
  if (!a.length) return "unknown";
  if (a.some((x) => ["clear", "approach", "middle", "diverging"].includes(x))) return "proceed";
  if (a.includes("restricting")) return "restricting";
  if (a.includes("stop")) return "stop";
  if (a.every((x) => x === "dark")) return "dark";
  return "unknown";
}
function wsDevice(d) {
  if (d.device === "switch") return `Switch: ${esc((d.state || String(d.bits)).replace("_", " "))}`;
  return `Signal: ${d.aspect ? `${esc(d.aspect)} <span class="muted">(${d.code}, ${esc(d.c || "")})</span>` : `code ${d.code} <span class="muted">(unknown)</span>`}`;
}
function wsPopup(w) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  const sw = (w.devices || []).filter((d) => d.device === "switch"), sig = (w.devices || []).filter((d) => d.device === "signal");
  const devs = [...sw.map((d, i) => `${i + 1}. ${wsDevice(d)}`), ...sig.map((d, i) => `${i + 1}. ${wsDevice(d)}`)];
  const layout = w.layout ? `${w.layout.switches} switch${w.layout.switches === 1 ? "" : "es"}, ${w.layout.signals} signals (${esc(w.layout_c || "")})` : esc(w.layout_c || "—");
  return `<b>${esc(w.name || "Wayside")}</b> <span class="mono muted">${esc(w.wiu)}</span><dl class="kv beacon-kv">
    ${row("Milepost", w.milepost != null ? `${esc(w.milepost)}${w.subdivision ? ` · ${esc(w.subdivision)}` : ""}` : "—")}
    ${row("Position", `±${w.position_error_m != null ? Math.round(w.position_error_m) : "?"} m${w.position_confidence ? ` · ${esc(w.position_confidence)}` : ""}`)}
    ${row("Layout", layout)}
    ${row("Devices", devs.join("<br>") || esc(w.status || "—"))}
    ${row("Last change", w.since_ms ? `${ago(w.since_ms)} (${clock(w.since_ms)})` : "—")}
    ${row("Last heard", w.last_ms ? `${ago(w.last_ms)} (${clock(w.last_ms)})` : "never")}</dl>`;
}
async function loadWaysides() {
  if (!M.map) return;
  let c, w;
  try { [c, w] = await Promise.all([api("api/config"), api("api/itc/waysides")]); } catch (_) { return; }
  M.waysides.clearLayers();
  if (!c.sources?.itc?.live) return;
  for (const x of w.waysides) {
    if (x.lat == null || x.lon == null) continue;
    const st = wsState(x), [color, what] = WS_STATES[st];
    L.circleMarker([x.lat, x.lon], { radius: 6, color: "#111827", weight: 1, fillColor: color, fillOpacity: st === "none" ? 0.3 : 0.95 })
      .bindTooltip(`${esc(x.name || x.wiu)} · ${what}`).bindPopup(() => wsPopup(x)).addTo(M.waysides);
  }
}

/** Put the (single, long-lived) map into `slot` on the dashboard. */
async function showMap(slot) {
  if (!slot) return;
  if (!cfg.map) {
    slot.innerHTML = `<section><div class="empty">No map: set <code>FREDHUB_LAT</code> and <code>FREDHUB_LON</code> (and leave <code>FREDHUB_MAP</code> on) to show the railway lines around the station.</div></section>`;
    return;
  }
  slot.appendChild($mapbox);
  $mapbox.classList.remove("hidden");
  const note = document.createElement("div");
  note.className = "mapnote";
  slot.appendChild(note);
  if (!M.map) await initMap();
  M.map.invalidateSize();
  note.innerHTML = M.note;
}
function parkMap() {
  if ($mapbox.parentElement !== document.body) { document.body.appendChild($mapbox); $mapbox.classList.add("hidden"); }
}

// Probe channels (fredd --probe): survey of unknown traffic, shown only when used.
let probeRows = [];
const PROBE_SHOW = 15;
const hasProbes = () => probeRows.length || [...decoders.values()].some((d) => String(d.stats.channel || "").startsWith("probe-"));
function probeRow(r) {
  const k = r.probe_as, f = r[k] || {};
  const what = k === "hot" ? `HOT ${esc(f.command || "")}` : `EOT ${f.pressure_psig ?? "?"} psi${f.motion ? " · moving" : ""}`;
  return `<tr><td>${clock(r.ts_ms)}</td><td>${(r.freq_hz / 1e6).toFixed(4)} MHz</td><td>${k.toUpperCase()}${r.inverted ? " (mark/space swapped)" : ""}</td>
    <td>${esc(f.unit_addr)}</td><td>${what}</td><td>${num(r.freq_offset_hz, 1)} Hz</td><td>${num(r.level_dbfs, 1)} dBFS</td>
    <td>${r.bch_corrected ? `${r.bch_corrected} fixed` : "clean"}</td><td class="muted">${esc(r.raw)}</td></tr>`;
}
function renderProbes() {
  const el = document.getElementById("sec-probe");
  if (!el) return;
  el.parentElement.hidden = !hasProbes();
  el.innerHTML = probeRows.length
    ? `<table><thead><tr><th>Time</th><th>Channel</th><th>Framing</th><th>Unit</th><th>Fields (as decoded)</th><th>Carrier offset</th><th>Signal</th><th>BCH</th><th>Raw</th></tr></thead>
       ${probeRows.slice(0, PROBE_SHOW).map(probeRow).join("")}</table>`
    : `<div class="empty">Nothing with EOT or HOT framing heard on the probe channels yet.</div>`;
}

function onLiveFrame(f) {
  const kind = isHot(f) ? "hot" : "eot";
  if (route !== "dashboard" && route !== kind) return;
  const n = document.getElementById(kind === "hot" ? "t-hot" : "t-frames"); if (n) n.textContent = +n.textContent + 1;
  if (f.new_pass) { const p = document.getElementById("t-passes"); if (p) p.textContent = +p.textContent + 1; }
  const l = document.getElementById("t-last"); if (l) l.textContent = "just now";
  const sec = sections[kind], d = sec.data;
  if (route !== kind || !d) return;
  if (sec.page !== 1) { sec.missed++; renderSection(kind); return; }
  const e = f.msg.eot || {};
  const i = d.groups.findIndex((g) => g.pass.id === f.pass_id);
  let g;
  if (i >= 0) {
    g = d.groups.splice(i, 1)[0];
    const p = g.pass;
    p.end_ms = Math.max(p.end_ms, f.ts_ms);
    if (kind === "hot") p.hot_frames = (p.hot_frames || 0) + 1;
    else {
      p.frames += 1;
      p.last_pressure = e.pressure_psig;
      p.min_pressure = Math.min(p.min_pressure ?? e.pressure_psig, e.pressure_psig);
      p.max_pressure = Math.max(p.max_pressure ?? e.pressure_psig, e.pressure_psig);
    }
    g.frames.unshift(f);
  } else {
    // first frame of this kind in the pass (the pass itself may be older): new row
    const pr = kind === "hot" ? null : e.pressure_psig;
    g = { pass: { id: f.pass_id, unit_addr: f.unit_addr, station: f.msg.station, start_ms: f.ts_ms, end_ms: f.ts_ms,
                  frames: kind === "hot" ? 0 : 1, hot_frames: kind === "hot" ? 1 : 0, min_pressure: pr, max_pressure: pr,
                  last_pressure: pr, moving_frames: e.motion ? 1 : 0 },
          frames: [f] };
    d.total += 1;
    d.pages = Math.max(1, Math.ceil(d.total / PER_PAGE));
  }
  g.last_ms = f.ts_ms;
  d.groups.unshift(g);
  d.groups.length = Math.min(d.groups.length, PER_PAGE);
  renderSection(kind, g.pass.id);
}

const UNIT = { mph: [2.236936, "mph"], kmh: [3.6, "km/h"], ms: [1, "m/s"] };
const speedText = (ms) => cfg.speed_units.map((u) => `${Math.round(ms * UNIT[u][0])} ${UNIT[u][1]}`).join(" · ");
const NO_SPEED = {
  no_track_distance: "no track distance (set FREDHUB_LAT/LON or FREDHUB_TRACK_DISTANCE_M)",
  too_few_bursts: "too few bursts",
  no_clear_pass: "no clear pass (slow, stopped, or closest approach not heard)",
};
function speedCell(t) {
  const s = t.speed;
  if (!s) return `<td class="muted">—</td>`;
  if (s.none) return `<td class="muted" title="${esc(NO_SPEED[s.none] || s.none)}">—</td>`;
  return `<td title="closest ${clock(s.closest_ms)}, ${s.bursts} bursts, fit ±${s.rms_hz} Hz">${speedText(s.speed_ms)}</td>`;
}
function txCell(t) {
  const tx = t.transmitters || [];
  if (!tx.length) return `<td class="muted">—</td>`;
  const extra = tx.slice(1).filter((x) => x.frames >= 2);
  return `<td title="${esc(tx.map((x) => `${x.main ? "main" : "other"}: ${x.offset_hz} Hz, ${x.bursts} bursts, ${x.frames_per_burst} frames/burst, ${x.min_pressure ?? "?"}–${x.max_pressure ?? "?"} psi`).join("\n"))}">${extra.length ? `rear + ${extra.length} other` : "rear"}</td>`;
}
const pct = (a, b) => (b ? `${Math.round((100 * a) / b)}%` : "—");
const range = (t) => (t.min_pressure == null ? "—" : t.min_pressure === t.max_pressure ? `${t.min_pressure} psi` : `${t.min_pressure}–${t.max_pressure} psi`);
const trainLink = (t, text) => `<a href="#/train/${t.unit_addr}/${t.start_ms}">${text}</a>`;
const recordLink = (t, text) => t.id != null ? `<a href="#/record/${t.id}">${text}</a>` : text;
// joined fields (train model, 0.11.0): shown only while the decoder that supplies them is live
const itcLive = () => !!cfg.sources?.itc?.live;
const locoList = (t) => (t.locos || []).map((l) => esc(l.number ? `${(l.railroad || "").toUpperCase()} ${l.number}` : l.radio_id) + (l.confidence === "possible" ? "?" : "")).join(", ");
const dirText = (t) => t.direction ? esc(t.direction.value || "") + (t.direction.disagree ? ' <span class="warn" title="the sources disagree">⚠</span>' : "") : "";
const wsSpeed = (t) => t.speeds?.wayside ? speedText(t.speeds.wayside.mph / 2.236936) + ` <span class="muted">±${num(t.speeds.wayside.error_mph, 0)} mph</span>` : "";
const lenText = (t) => { const l = t.length?.block || t.length?.eot; return l ? `${num(l.miles, 1)} mi <span class="muted">±${num(l.error_miles, 1)}</span>` : ""; };

async function viewTrains() {
  await cfgReady;
  const d = await api(`api/trains?hours=${trainHours}`);
  const itc = itcLive() && d.model_ready;
  const by = (k) => d.trains.filter((t) => t.kind === k);
  const seg = `<span class="seg">${[24, 72, 168].map((h) => `<button data-h="${h}" class="${h === trainHours ? "cur" : ""}">${h < 48 ? `${h} h` : `${h / 24} d`}</button>`).join(" ")}</span>`;
  const trains = by("train"), polling = by("polling"), idle = by("idle");
  $view.innerHTML = `
    <section><h2>Trains <span class="muted">· EOT units heard moving, last ${trainHours < 48 ? `${trainHours} h` : `${trainHours / 24} days`}</span>${seg}</h2>
    ${trains.length ? `<table><tr><th>Unit</th><th>First heard</th><th>In range</th><th>EOT</th><th>HOT</th><th>Moving</th><th>Brake pipe</th><th title="transmitters heard under this address">Transmitters</th><th title="Doppler estimate at closest approach">Speed</th>${itc ? `<th title="ITC: locomotives joined by base handover">Locomotives</th><th>Direction</th><th title="from wayside times">Wayside speed</th><th></th>` : ""}</tr>
      ${trains.map((t) => `<tr><td>${trainLink(t, t.unit_addr)}</td><td>${time(t.start_ms)}</td><td>${dur(t.end_ms - t.start_ms)}</td><td>${t.eot_frames}</td><td>${t.hot_frames || ""}</td><td>${pct(t.moving_frames, t.eot_frames)}</td><td>${range(t)}</td>${txCell(t)}${speedCell(t)}${itc ? `<td>${locoList(t)}</td><td>${dirText(t)}</td><td>${wsSpeed(t)}</td><td>${recordLink(t, "joined")}</td>` : ""}</tr>`).join("")}</table>`
      : `<div class="empty">No trains in this period.</div>`}</section>
    ${itc ? `<section><h2>ITC trains <span class="muted">· heard on the PTC radio only (waysides, locomotives), no EOT joined</span></h2>
    ${by("itc").length ? `<table><tr><th>Head at station</th><th>Direction</th><th>Locomotives</th><th>Waysides</th><th>Wayside speed</th><th>Length</th><th>Heard</th></tr>
      ${by("itc").map((t) => `<tr><td>${recordLink(t, t.at_station ? time(t.at_station.head_ms) : `<span class="muted">not at the station</span>`)}</td><td>${dirText(t)}</td><td>${locoList(t)}</td><td>${(t.waysides || []).length || ""}</td><td>${wsSpeed(t)}</td><td>${lenText(t)}</td><td>${time(t.start_ms)} · ${dur(t.end_ms - t.start_ms)}</td></tr>`).join("")}</table>`
      : `<div class="empty">None.</div>`}</section>` : ""}
    <section><h2>Locomotives polling <span class="muted">· HOT commands to an EOT that was not heard</span></h2>
    ${polling.length ? `<table><tr><th>Unit addressed</th><th>First</th><th>Last</th><th>Span</th><th>HOT commands</th></tr>
      ${polling.map((t) => `<tr><td>${trainLink(t, t.unit_addr)}</td><td>${time(t.start_ms)}</td><td>${ago(t.end_ms)}</td><td>${dur(t.end_ms - t.start_ms)}</td><td>${t.hot_frames}</td></tr>`).join("")}</table>`
      : `<div class="empty">None.</div>`}</section>
    <section><h2>Idle units <span class="muted">· EOT heard, (almost) never moving: parked trains, units off a train</span></h2>
    ${idle.length ? `<table><tr><th>Unit</th><th>First heard</th><th>In range</th><th>EOT</th><th>HOT</th><th>Brake pipe</th></tr>
      ${idle.map((t) => `<tr><td>${trainLink(t, t.unit_addr)}</td><td>${time(t.start_ms)}</td><td>${dur(t.end_ms - t.start_ms)}</td><td>${t.eot_frames}</td><td>${t.hot_frames || ""}</td><td>${range(t)}</td></tr>`).join("")}</table>`
      : `<div class="empty">None.</div>`}</section>`;
  $view.querySelectorAll(".seg button").forEach((b) => b.addEventListener("click", () => { trainHours = +b.dataset.h; render(); }));
}

const TX_COLORS = ["var(--chart)", "var(--accent)", "var(--ok)", "var(--warn)"];
/** Scatter of bursts over time: y = field, colour = transmitter. */
function burstChart(bursts, field, label, fit) {
  const pts = bursts.filter((b) => b[field] != null);
  if (pts.length < 2) return `<div class="empty">Not enough data for a graph.</div>`;
  const W = 900, H = 220, L = 52, R = 10, T = 10, B = 28;
  const xs = pts.map((b) => b.ts_ms), ys = pts.map((b) => b[field]);
  const x0 = Math.min(...xs), x1 = Math.max(...xs);
  let y0 = Math.min(...ys), y1 = Math.max(...ys);
  if (y1 - y0 < 20) { const m = (y0 + y1) / 2; y0 = m - 10; y1 = m + 10; }
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const grid = [0, 0.5, 1].map((k) => { const v = y0 + k * (y1 - y0); return `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${Math.round(v)}</text>`; }).join("");
  const mark = fit && fit.closest_ms >= x0 && fit.closest_ms <= x1 ? `<line x1="${sx(fit.closest_ms)}" x2="${sx(fit.closest_ms)}" y1="${T}" y2="${H - B}" stroke="var(--muted)" stroke-dasharray="4 4"/>` : "";
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="${esc(label)}">${grid}${mark}
    ${pts.map((b) => `<circle cx="${sx(b.ts_ms)}" cy="${sy(b[field])}" r="3" fill="${TX_COLORS[b.transmitter % TX_COLORS.length]}"><title>${clock(b.ts_ms)}: ${num(b[field], 1)} · ${b.frames} frames${b.motion ? " · moving" : ""}</title></circle>`).join("")}
    <text x="${L}" y="${H - 4}">${clock(x0)}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${clock(x1)}</text>
    <text x="${W / 2}" y="${H - 4}" text-anchor="middle">${esc(label)}</text></svg>`;
}

/** One joined train (train model): what each decoder added, with source and confidence. */
async function viewRecord(id) {
  await cfgReady;
  const t = await api(`api/trains/${encodeURIComponent(id)}`);
  const c = (x) => x ? `<span class="muted">${esc(x.source || "")} · ${esc(x.confidence || "")}</span>` : "";
  const row = (k, v, x) => v ? `<tr><th>${k}</th><td>${v}</td><td>${c(x)}</td></tr>` : "";
  const sp = t.speeds || {}, ln = t.length || {};
  $view.innerHTML = `
    <section><h2>Train <span class="muted">· ${esc((t.sources || []).join(" + ").toUpperCase())}</span></h2>
    <table>
      ${row("EOT unit", t.unit_addr != null ? `${trainLink(t, t.unit_addr)} (${esc(t.kind)})` : "", t.eot)}
      ${row("Closest approach", t.eot?.closest ? `${time(t.eot.closest.ms)} (${esc(t.eot.closest.method)}, ±${t.eot.closest.error_s} s)` : "", t.eot?.closest)}
      ${row("Head at station", t.at_station ? `${time(t.at_station.head_ms)} (±${t.at_station.error_s} s, ${esc(t.at_station.method)})` : "", t.at_station)}
      ${row("Direction", dirText(t), t.direction?.sources?.[0])}
      ${row("Wayside speed", sp.wayside ? `${wsSpeed(t)} over ${num(sp.wayside.miles, 2)} mi` : "", sp.wayside)}
      ${row("Doppler speed", sp.doppler ? `${num(sp.doppler.mph, 1)} mph${sp.compare?.disagree ? ' <span class="warn">disagrees</span>' : ""}` : "", sp.doppler)}
      ${row("Length (block clearing)", ln.block ? `${num(ln.block.miles, 2)} ± ${num(ln.block.error_miles, 2)} mi` : "", ln.block)}
      ${row("Length (EOT after head)", ln.eot ? `${num(ln.eot.miles, 2)} ± ${num(ln.eot.error_miles, 2)} mi` : "", ln.eot)}
      ${row("Distributed power", t.dpu ? `<a href="#/dpu/${t.dpu.id}">${esc(t.dpu.train_key)}</a> (${(t.dpu.units || []).length} units)` : "", t.dpu)}
    </table></section>
    ${(t.locos || []).length ? `<section><h2>Locomotives</h2><table><tr><th>Locomotive</th><th>Radio</th><th>Handover</th><th></th><th></th></tr>
      ${t.locos.map((l) => `<tr><td>${l.number ? `${esc((l.railroad || "").toUpperCase())} ${esc(l.number)}` : "—"}</td><td>${esc(l.radio_id)}</td><td>${l.handover ? `${esc(l.handover.from)} → ${esc(l.handover.to)} ${clock(l.handover.ms)}` : ""}</td><td>${c(l)}</td><td class="muted">${esc(l.note || "")}</td></tr>`).join("")}</table></section>` : ""}
    ${(t.waysides || []).length ? `<section><h2>Waysides passed <span class="muted">· signal behind the head drops to stop or restricting</span></h2><table><tr><th>Wayside</th><th>Milepost</th><th>Head</th><th>Block clear</th><th>Signal</th></tr>
      ${t.waysides.map((w) => `<tr><td>${esc(w.name || w.wiu)}</td><td>${w.milepost ?? ""}</td><td>${clock(w.head_ms)}</td><td>${w.clear_ms ? clock(w.clear_ms) : ""}</td><td>${w.signal}: ${w.from} → ${w.to}</td></tr>`).join("")}</table></section>` : ""}
    ${(t.notes || []).length ? `<section><h2>Notes</h2><ul>${t.notes.map((n) => `<li>${esc(n)}</li>`).join("")}</ul></section>` : ""}`;
}

async function viewTrain(unit, start) {
  const t = await api(`api/trains/${encodeURIComponent(unit)}/${encodeURIComponent(start)}`);
  const s = t.speed;
  const speedTile = !s ? "—" : s.none ? `<span class="muted" style="font-size:13px">${esc(NO_SPEED[s.none] || s.none)}</span>` : speedText(s.speed_ms);
  const legend = (t.transmitters || []).map((x, i) => `<span class="legend"><i style="background:${TX_COLORS[i % TX_COLORS.length]}"></i>${x.main ? "rear unit" : x.keyup_only ? "key-up frames only" : "other transmitter"}: ${x.offset_hz} Hz, ${x.bursts} bursts × ${x.frames_per_burst} frames, ${x.min_pressure ?? "?"}–${x.max_pressure ?? "?"} psi${x.rf_dbfs != null ? `, ${x.rf_dbfs} dBFS` : ""}</span>`).join("<br>");
  const hasRf = t.bursts.some((b) => b.rf_dbfs != null);
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Unit</small><b><a href="#/unit/${t.unit_addr}">${t.unit_addr}</a></b></div>
      <div class="tile"><small>${t.kind === "polling" ? "Polled (HOT only)" : t.kind === "idle" ? "Idle unit" : "Train"}</small><b style="font-size:16px">${time(t.start_ms)}</b></div>
      <div class="tile"><small>In range</small><b>${dur(t.end_ms - t.start_ms)}</b></div>
      <div class="tile"><small>Frames</small><b>${t.eot_frames}${t.hot_frames ? ` <span class="tag hot">${t.hot_frames} HOT</span>` : ""}</b></div>
      <div class="tile"><small>Speed</small><b>${speedTile}</b></div>
    </div>
    ${t.bursts.length ? `<section><h2>Carrier offset per burst <span class="muted">· Doppler: a train passing at speed steps down by about 3 Hz per mph at closest approach</span></h2>
      <div class="chart">${burstChart(t.bursts, "offset_hz", "Hz from channel centre", s && !s.none ? s : null)}<div class="muted" style="font-size:12px">${legend}</div></div></section>` : ""}
    ${hasRf ? `<section><h2>RF level per burst</h2><div class="chart">${burstChart(t.bursts, "rf_dbfs", "dBFS (strongest frame)", s && !s.none ? s : null)}</div></section>` : ""}
    ${t.bursts.length ? `<section><h2>Brake-pipe pressure</h2><div class="chart">${burstChart(t.bursts, "pressure", "psi", null)}</div></section>` : ""}
    <section><h2>Passes</h2><div class="empty">${t.pass_ids.map((id) => `<a href="#/pass/${id}">#${id}</a>`).join(" ")}</div></section>`;
}

async function viewPasses() {
  const passes = await api("api/passes?limit=200");
  $view.innerHTML = `<section><h2>Recent train passes</h2>${passTable(passes)}</section>`;
}

async function viewUnits() {
  const units = await api("api/units?limit=500");
  $view.innerHTML = `<section><h2>EOT units</h2>${units.length ? `<table><tr><th>Unit</th><th>First seen</th><th>Last seen</th><th>Passes</th><th>Frames</th><th>Last pressure</th></tr>
    ${units.map((u) => `<tr><td><a href="#/unit/${u.unit_addr}">${u.unit_addr}</a></td><td>${time(u.first_ms)}</td><td>${ago(u.last_ms)}</td><td>${u.passes}</td><td>${u.frames}</td><td>${u.last_pressure ?? ""} psi</td></tr>`).join("")}</table>` : `<div class="empty">No units yet.</div>`}</section>`;
}

// ITC tables (plain for now: the train views are being redesigned)
async function viewLocos() {
  const [{ locos }, { visits }] = await Promise.all([api("api/itc/locos"), api("api/itc/visits?limit=50")]);
  const name = (l) => l ? `${esc(l.railroad.toUpperCase())} ${esc(l.number)}` : "";
  const hand = (v) => v.bases.map((b) => `${esc(b.base_id)} <span class="muted">${clock(b.start_ms)}</span>`).join(" → ");
  $view.innerHTML = `<section><h2>Locomotives (ITC) · ${locos.length}</h2>${locos.length ? `<table><tr><th>Road number</th><th>Radio</th><th>First seen</th><th>Last seen</th><th>Visits</th><th>Sightings</th><th>Source</th></tr>
    ${locos.map((l) => `<tr><td>${name(l)}</td><td>${esc(l.radio_id)}</td><td>${time(l.first_ms)}</td><td>${ago(Math.max(l.last_ms, l.last_sighting_ms || 0))}</td><td>${l.visits}</td><td>${l.sightings}</td><td>${esc(l.source)}</td></tr>`).join("")}</table>` : `<div class="empty">No locomotive heard yet.</div>`}</section>
    <section><h2>Latest visits</h2>${visits.length ? `<table><tr><th>Locomotive</th><th>Radio</th><th>From</th><th>To</th><th>Sightings</th><th>Bases (handover)</th></tr>
    ${visits.map((v) => `<tr><td>${name(v.loco)}</td><td>${esc(v.radio_id)}</td><td>${time(v.start_ms)}</td><td>${clock(v.end_ms)}</td><td>${v.sightings}</td><td>${hand(v)}</td></tr>`).join("")}</table>` : `<div class="empty">No visits yet.</div>`}</section>`;
}

async function viewWaysides() {
  const { waysides } = await api("api/itc/waysides");
  const dev = (d) => d.device === "switch" ? `SW ${esc(d.state ?? d.bits)}` : `S ${d.code}${d.aspect ? ` <span class="muted">${esc(d.aspect)}?</span>` : ""}`;
  $view.innerHTML = `<section><h2>Waysides (ITC) · ${waysides.length}</h2>${waysides.length ? `<table><tr><th>WIU address</th><th>Name</th><th>Milepost</th><th>Line</th><th>Group</th><th>Layout</th><th>Devices now</th><th>Since</th><th>Last heard</th><th>Changes</th><th>Messages</th></tr>
    ${waysides.map((w) => `<tr><td>${esc(w.wiu)}</td><td>${esc(w.name || "")}</td><td>${w.milepost ?? ""}</td><td>${w.line ?? ""}</td><td>${w.group ?? ""}</td><td>${w.layout ? `${w.layout.switches}+${w.layout.signals} <span class="muted">${esc(w.layout_c || "")}</span>` : esc(w.layout_c || "")}</td><td>${(w.devices || []).map(dev).join(" · ") || esc(w.status || "")}</td><td>${w.since_ms ? time(w.since_ms) : ""}</td><td>${w.last_ms ? ago(w.last_ms) : ""}</td><td>${w.changes}</td><td>${w.messages}</td></tr>`).join("")}</table>
    <p class="muted">Signal names marked ? are inferred (per-railroad code tables); codes without a name are unknown. Layout: switches+signals, confirmed (import file), inferred (detected) or mismatch (a status does not fit the imported layout).</p>` : `<div class="empty">No wayside heard yet.</div>`}</section>`;
}

async function viewUnit(addr) {
  const u = await api(`api/units/${encodeURIComponent(addr)}`);
  $view.innerHTML = `<section><h2>Unit ${esc(addr)} · ${u.passes.length} passes</h2>${passTable(u.passes, false)}</section>`;
}

function chart(frames) {
  if (frames.length < 2) return `<div class="empty">Not enough frames for a graph.</div>`;
  const W = 900, H = 220, L = 44, R = 10, T = 10, B = 28;
  const xs = frames.map((f) => f.ts_ms), ys = frames.map((f) => f.msg.eot.pressure_psig);
  const x0 = Math.min(...xs), x1 = Math.max(...xs) || x0 + 1;
  const y0 = 0, y1 = Math.max(100, Math.ceil(Math.max(...ys) / 10) * 10);
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const pts = frames.map((f) => `${sx(f.ts_ms).toFixed(1)},${sy(f.msg.eot.pressure_psig).toFixed(1)}`).join(" ");
  const grid = [0, 0.25, 0.5, 0.75, 1].map((k) => { const v = y0 + k * (y1 - y0); return `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${v}</text>`; }).join("");
  const moving = frames.filter((f) => f.msg.eot.motion).map((f) => `<rect x="${sx(f.ts_ms) - 1}" y="${H - B + 4}" width="3" height="6" fill="var(--accent)"/>`).join("");
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Brake pipe pressure over the pass">
    ${grid}
    <polyline points="${pts}" fill="none" stroke="var(--chart)" stroke-width="2"/>
    ${frames.map((f) => `<circle cx="${sx(f.ts_ms)}" cy="${sy(f.msg.eot.pressure_psig)}" r="2.5" fill="var(--chart)"><title>${clock(f.ts_ms)}: ${f.msg.eot.pressure_psig} psi</title></circle>`).join("")}
    ${moving}
    <text x="${L}" y="${H - 4}">${clock(x0)}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${clock(x1)}</text>
    <text x="${W / 2}" y="${H - 4}" text-anchor="middle">psi · orange ticks = moving</text>
  </svg>`;
}

async function viewPass(id) {
  const d = await api(`api/passes/${encodeURIComponent(id)}`);
  const p = d.pass;
  const eotFrames = d.frames.filter((f) => !isHot(f));
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Unit</small><b><a href="#/unit/${p.unit_addr}">${p.unit_addr}</a></b></div>
      <div class="tile"><small>Start</small><b style="font-size:16px">${time(p.start_ms)}</b></div>
      <div class="tile"><small>Duration</small><b>${dur(p.end_ms - p.start_ms)}</b></div>
      <div class="tile"><small>Frames</small><b>${p.frames}${p.hot_frames ? ` <span class="tag hot">${p.hot_frames} HOT</span>` : ""}</b></div>
    </div>
    <section><h2>Brake-pipe pressure</h2><div class="chart">${chart(eotFrames)}</div></section>
    <section><h2>Frames</h2><table>${frameHead}${d.frames.slice().reverse().map((f) => frameRow(f)).join("")}</table></section>`;
}

// ---- distributed power (DPU) ----
let dpuHours = 24;
let dpuAll = false;              // the open train's message list shows everything
const DPU_SHOWN = 100;
const ADDR_NOTE = "radio address, not a road number";
const dpuWord = (v, raw) => v ? esc(String(v).replace("dynamic_setup", "dynamic set-up")) : raw == null ? "—" : `<span class="muted" title="code not known">0x${raw.toString(16).padStart(2, "0")}</span>`;
const mhz = (hz) => (hz / 1e6).toFixed(3);
const dpuUnits = (t, role) => t.units.filter((u) => u.role === role);
const dpuInRange = (t) => Date.now() - t.end_ms < IN_RANGE_MS;
const dpuLink = (t, text) => `<a href="#/dpu/${t.id}">${text}</a>`;
const addrs = (units) => units.length ? units.map((u) => `<span class="mono" title="${ADDR_NOTE}">${esc(u.addr)}</span>`).join(", ") : `<span class="muted">not heard</span>`;
/** The lead's newest command. */
const dpuCommand = (t) => dpuUnits(t, "lead").filter((u) => u.state).sort((a, b) => b.state_ms - a.state_ms)[0]?.state;

/** One line per remote (or one saying that none was heard). */
const perRemote = (t, f) => { const r = dpuUnits(t, "remote"); return r.length ? r.map((u) => `<div>${f(u.state)}</div>`).join("") : `<span class="muted">not heard</span>`; };

function dpuTable(list) {
  if (!list.length) return `<div class="empty">No distributed power trains in this period (fredd needs <code>FREDD_DPU</code>).</div>`;
  return `<table><tr><th>Last heard</th><th>In range</th><th>Channel</th><th title="${ADDR_NOTE}">Lead → remote (radio address)</th><th>Remote throttle</th><th>Remote brake pipe</th><th>Messages (lead / remote)</th></tr>
    ${list.map((t) => {
      const c = dpuCommand(t), count = (role) => dpuUnits(t, role).reduce((n, u) => n + u.messages, 0);
      return `<tr><td>${dpuLink(t, ago(t.end_ms))}${dpuInRange(t) ? ' <span class="ok">● in range</span>' : ""}</td><td>${dur(t.end_ms - t.start_ms)}</td><td>${mhz(t.freq_hz)} MHz</td>
        <td>${addrs(dpuUnits(t, "lead"))} → ${addrs(dpuUnits(t, "remote"))}</td>
        <td>${perRemote(t, (s) => s ? dpuWord(s.throttle, s.throttle_raw) : "—")}${c ? ` <span class="muted">(commanded ${dpuWord(c.throttle, c.throttle_raw)})</span>` : ""}</td>
        <td>${perRemote(t, (s) => s ? `${num(s.brake_pipe_psi, 1)} psi` : "—")}</td><td>${count("lead")} / ${count("remote")}</td></tr>`;
    }).join("")}</table>`;
}

async function viewDpu() {
  const d = await api(`api/dpu?hours=${dpuHours}`);
  if (route !== "dpu" || currentArg()) return;
  const seg = `<span class="seg">${[24, 72, 168].map((h) => `<button data-h="${h}" class="${h === dpuHours ? "cur" : ""}">${h < 48 ? `${h} h` : `${h / 24} d`}</button>`).join(" ")}</span>`;
  $view.innerHTML = `<section><h2>Distributed power <span class="muted">· trains with remote-controlled locomotives · lead and remote share one channel</span>${seg}</h2>${dpuTable(d.trains)}</section>`;
  $view.querySelectorAll(".seg button").forEach((b) => b.addEventListener("click", () => { dpuHours = +b.dataset.h; render(); }));
}

/** Lines over time. series: [{ name, color, step, under, points: [[ms, value]] }] (`under`: a wide line behind, as another
 *  often has the same value); opts: { x0, x1, y0, y1, ticks, fmt, value, gap_ms, label }. */
function tsChart(el, series, opts) {
  series = series.filter((s) => s.points.length);
  const all = series.flatMap((s) => s.points.map((p) => p[0])).sort((a, b) => a - b);
  const { x0, x1 } = opts;
  if (all.length < 2 || x0 >= x1) { el.innerHTML = `<div class="empty">Not enough messages for a graph.</div>`; return; }
  const W = Math.max(300, el.clientWidth), H = 240, L = 64, R = 12, T = 10, B = 26;
  const sx = (x) => L + ((x - x0) / (x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - opts.y0) / (opts.y1 - opts.y0)) * (H - T - B);
  const grid = opts.ticks.map((v) => `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${esc(opts.fmt(v))}</text>`).join("");
  const path = (s) => s.points.map((p, i) => {
    const prev = s.points[i - 1], x = sx(p[0]).toFixed(1), y = sy(p[1]).toFixed(1);
    if (!prev || p[0] - prev[0] > opts.gap_ms) return `M${x} ${y}h0`;
    return s.step ? `H${x}V${y}` : `L${x} ${y}`;
  }).join("");
  el.className = "ts";
  el.innerHTML = `<div style="margin-bottom:6px">${series.map((s) => `<span class="key"><i style="background:${s.color}"></i>${esc(s.name)}</span>`).join("")}</div>
    <svg viewBox="0 0 ${W} ${H}" width="100%" role="img" tabindex="0" aria-label="${esc(opts.label)}; arrow keys move the readout">${grid}
      <line class="cross" y1="${T}" y2="${H - B}" stroke="var(--muted)" visibility="hidden"/>
      ${[...series].sort((a, b) => !!b.under - !!a.under).map((s) => `<path d="${path(s)}" fill="none" stroke="${s.color}" stroke-width="${s.under ? 7 : 2}" opacity="${s.under ? 0.4 : 1}" stroke-linecap="round" stroke-linejoin="round"/>`).join("")}
      <text x="${L}" y="${H - 6}">${clock(x0)}</text><text x="${W - R}" y="${H - 6}" text-anchor="end">${clock(x1)}</text></svg><div class="tip" hidden></div>`;
  const svg = el.querySelector("svg"), cross = el.querySelector(".cross"), tip = el.querySelector(".tip");
  const times = [...new Set(all)];
  let cur = -1;
  const show = (i) => {
    cur = Math.max(0, Math.min(times.length - 1, i));
    const t = times[cur], px = sx(t);
    cross.setAttribute("x1", px); cross.setAttribute("x2", px); cross.setAttribute("visibility", "visible");
    tip.innerHTML = `<div class="muted">${clock(t)}</div>` + series.map((s) => {
      // newest value up to this time, if recent enough
      const p = s.points.filter((q) => q[0] <= t).pop();
      return `<div><i style="background:${s.color}"></i><b>${p && t - p[0] <= opts.gap_ms ? esc(opts.value ? opts.value(p[1]) : opts.fmt(p[1])) : "—"}</b> <span class="muted">${esc(s.name)}</span></div>`;
    }).join("");
    tip.hidden = false;
    const x = (px / W) * el.clientWidth;
    if (px < W / 2) { tip.style.left = `${x + 12}px`; tip.style.right = "auto"; } else { tip.style.left = "auto"; tip.style.right = `${el.clientWidth - x + 12}px`; }
  };
  const hide = () => { cur = -1; tip.hidden = true; cross.setAttribute("visibility", "hidden"); };
  svg.addEventListener("pointermove", (e) => {
    const box = svg.getBoundingClientRect(), t = x0 + (((e.clientX - box.left) / box.width) * W - L) / (W - L - R) * (x1 - x0);
    let best = 0;
    times.forEach((v, i) => { if (Math.abs(v - t) < Math.abs(times[best] - t)) best = i; });
    show(best);
  });
  svg.addEventListener("pointerleave", hide);
  svg.addEventListener("focus", () => { if (cur < 0 && svg.matches(":focus-visible")) show(times.length - 1); });
  svg.addEventListener("blur", hide);
  svg.addEventListener("keydown", (e) => {
    const d = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (d) { e.preventDefault(); show(cur < 0 ? times.length - 1 : cur + d); }
  });
}

/** Throttle as a chart level: 1-8 power, 0 idle, -1 dynamic brake, -2 off. */
const LEVELS = { off: -2, dynamic: -1, idle: 0 };
const level = (t) => t == null ? null : t in LEVELS ? LEVELS[t] : /^N[1-8]$/.test(t) ? +t[1] : null;
const levelName = (v) => ({ "-2": "off", "-1": "dynamic", 0: "idle" }[v] ?? `N${v}`);

function dpuMessageRow(m) {
  const d = m.msg.dpu || {}, hx = (v) => (v == null ? "—" : `0x${v.toString(16).padStart(2, "0")}`);
  let text = "", raw = "";
  if (d.command) {
    const c = d.command;
    text = `throttle ${dpuWord(c.throttle, c.throttle_raw)} · lead mode ${dpuWord(c.lead_mode, c.lead_mode_raw)} · automatic brake ${c.auto_brake_psi ? `${num(c.auto_brake_psi, 1)} psi reduction` : "released"}`;
    raw = `throttle ${hx(c.throttle_raw)} · lead dynamic ${hx(c.lead_dynamic_raw)} · independent ${hx(c.independent_raw)}`;
  } else if (d.status) {
    const s = d.status;
    text = `throttle ${dpuWord(s.throttle, s.throttle_raw)} · ${dpuWord(s.mode, s.mode_raw)} · brake pipe ${num(s.brake_pipe_psi, 1)} · equalizing ${num(s.equalizing_psi, 1)} · cylinder ${num(s.brake_cylinder_psi, 1)} · main reservoir ${num(s.main_reservoir_psi, 0)} psi`;
    raw = `throttle ${hx(s.throttle_raw)} · flow ${num(s.flow_raw)} · tractive ${num(s.tractive_raw)}`;
  }
  return `<tr><td>${clock(m.ts_ms)}</td><td>${esc(m.role)} <span class="mono" title="${ADDR_NOTE}">${esc(m.addr)}</span></td><td>${esc(m.kind)}${m.msg.corrected ? ` <span class="muted">· ${m.msg.corrected} repaired</span>` : ""}</td>
    <td class="wrap">${text}</td><td class="muted wrap">${raw}</td><td class="muted">${m.msg.rf_dbfs == null ? "" : `${num(m.msg.rf_dbfs, 1)} dBFS`}${m.msg.freq_offset_hz == null ? "" : ` · ${num(m.msg.freq_offset_hz, 0)} Hz`}</td><td class="mono muted">${esc(m.msg.raw)}</td></tr>`;
}

async function viewDpuTrain(id) {
  const d = await api(`api/dpu/${encodeURIComponent(id)}`);
  if (route !== "dpu" || currentArg() !== id) return;
  const t = d.train, c = dpuCommand(t), leads = dpuUnits(t, "lead"), remotes = dpuUnits(t, "remote");
  const list = d.messages.slice().reverse(), shown = dpuAll ? list : list.slice(0, DPU_SHOWN);
  const tile = (name, v, small) => `<div class="tile"><small>${name}</small><b${small ? ' style="font-size:16px"' : ""}>${v}</b></div>`;
  $view.innerHTML = `
    <div class="tiles">
      ${tile(dpuInRange(t) ? 'Last heard <span class="ok">● in range</span>' : "Last heard", ago(t.end_ms), true)}
      ${tile("First heard", time(t.start_ms), true)}${tile("In range", dur(t.end_ms - t.start_ms), true)}${tile("Channel", `${mhz(t.freq_hz)} MHz`, true)}
      ${tile("Lead mode", c ? dpuWord(c.lead_mode, c.lead_mode_raw) : "—", true)}
      ${tile("Commanded throttle", c ? dpuWord(c.throttle, c.throttle_raw) : "—", true)}
      ${tile("Automatic brake", !c ? "—" : c.auto_brake_psi ? `${num(c.auto_brake_psi, 1)} psi reduction` : "released", true)}
    </div>
    <section><h2>Locomotives <span class="muted">· ${ADDR_NOTE}${remotes.length > 1 ? " · more than one remote: decoding of this is untested" : ""}</span></h2>
      <table><tr><th>Role</th><th>Radio address</th><th>Last heard</th><th>Messages</th><th>Throttle</th><th>Mode</th><th>Brake pipe</th><th>Equalizing reservoir</th><th>Brake cylinder</th><th>Main reservoir</th></tr>
      ${t.units.map((u) => {
        const s = u.role === "remote" ? u.state : null;
        const psi = (v, n = 1) => `<td>${s ? `${num(v, n)} psi` : "—"}</td>`;
        return `<tr><td>${esc(u.role)}</td><td class="mono">${esc(u.addr)}</td><td>${ago(u.last_ms)}</td><td>${u.messages}</td><td>${s ? dpuWord(s.throttle, s.throttle_raw) : "—"}</td><td>${s ? dpuWord(s.mode, s.mode_raw) : u.role === "lead" && u.state ? dpuWord(u.state.lead_mode, u.state.lead_mode_raw) : "—"}</td>
          ${psi(s?.brake_pipe_psi)}${psi(s?.equalizing_psi)}${psi(s?.brake_cylinder_psi)}${psi(s?.main_reservoir_psi, 0)}</tr>`;
      }).join("")}
      ${leads.length ? "" : `<tr><td>lead</td><td colspan="9" class="muted">not heard</td></tr>`}${remotes.length ? "" : `<tr><td>remote</td><td colspan="9" class="muted">not heard</td></tr>`}</table></section>
    <section><h2>Remote throttle <span class="muted">· commanded by the lead, and in effect on the remote</span></h2><div class="chart"><div id="dpu-throttle"></div></div></section>
    ${remotes.map((u, i) => `<section><h2>Pressures, remote <span class="mono">${esc(u.addr)}</span> <span class="muted">· psi</span></h2><div class="chart"><div id="dpu-psi-${i}"></div></div></section>`).join("")}
    <section><h2>Messages <span class="muted">· newest first · raw values have no verified meaning or unit</span></h2>
      <table><tr><th>Time</th><th>From</th><th>Kind</th><th>Content</th><th>Raw values</th><th>Signal</th><th>Message</th></tr>${shown.map(dpuMessageRow).join("")}</table>
      ${shown.length < list.length ? `<div class="pager"><button id="dpu-all">Show all ${list.length} messages</button></div>` : ""}</section>`;
  document.getElementById("dpu-all")?.addEventListener("click", () => { dpuAll = true; render(); });
  const x0 = t.start_ms, x1 = t.end_ms, gap_ms = 5 * 60_000;     // longer silence breaks a line
  const points = (pick) => d.messages.map((m) => [m.ts_ms, pick(m)]).filter((p) => p[1] != null);
  const of = (u, f) => points((m) => m.role === "remote" && m.addr === u.addr && m.msg.dpu.status ? f(m.msg.dpu.status) : null);
  // at most four lines: the command and three remotes
  const thr = [{ name: "commanded", color: "var(--s1)", step: true, under: true, points: points((m) => m.msg.dpu.command ? level(m.msg.dpu.command.throttle) : null) },
    ...remotes.slice(0, 3).map((u, i) => ({ name: `remote ${u.addr}`, color: `var(--s${i + 2})`, step: true, points: of(u, (s) => level(s.throttle)) }))];
  tsChart(document.getElementById("dpu-throttle"), thr, { y0: -2, y1: 8, ticks: [-2, -1, 0, 2, 4, 6, 8], fmt: levelName, gap_ms, x0, x1, label: "Remote throttle over time" });
  remotes.forEach((u, i) => tsChart(document.getElementById(`dpu-psi-${i}`), [
    { name: "brake pipe", color: "var(--s1)", points: of(u, (s) => s.brake_pipe_psi) },
    { name: "equalizing reservoir", color: "var(--s2)", under: true, points: of(u, (s) => s.equalizing_psi) },
    { name: "brake cylinder", color: "var(--s3)", points: of(u, (s) => s.brake_cylinder_psi) },
    { name: "main reservoir", color: "var(--s4)", points: of(u, (s) => s.main_reservoir_psi) },
  ], { y0: 0, y1: 150, ticks: [0, 50, 100, 150], fmt: (v) => num(v, 1), value: (v) => `${num(v, 1)} psi`, gap_ms, x0, x1, label: `Pressures of remote ${u.addr} over time` }));
}

const dpuTile = (trains) => { const near = trains.filter(dpuInRange); return near.length ? near.map((t) => dpuLink(t, mhz(t.freq_hz))).join(" ") : "—"; };
let dpuTimer = null;
/** A DPU message arrived: refresh what shows it, at most every 2 s. */
function onLiveDpu() {
  if (dpuTimer || (route !== "dpu" && route !== "dashboard")) return;
  dpuTimer = setTimeout(async () => {
    dpuTimer = null;
    try {
      // not while someone is reading a graph
      if (route === "dpu" && !document.querySelector(".ts .tip:not([hidden])")) await (currentArg() ? viewDpuTrain(currentArg()) : viewDpu());
      else if (route === "dashboard") { const d = await api("api/dpu?hours=1"), el = document.getElementById("t-dpu"); if (el) el.innerHTML = dpuTile(d.trains); }
    } catch (_) {}
  }, 2000);
}

const currentArg = () => location.hash.split("/")[2] || "";

const NAV_OF = { unit: "units", pass: "passes", train: "trains", record: "trains" };
async function render() {
  const h = location.hash.replace(/^#\/?/, "");
  const [name, arg, arg2] = h.split("/");
  route = name || "dashboard";
  if (route === "live") route = "dashboard";
  const navView = NAV_OF[route] || route;
  document.querySelectorAll("nav a").forEach((a) => a.classList.toggle("active", a.dataset.view === navView));
  document.getElementById("side").classList.remove("open");
  parkMap();
  try {
    if (route === "passes") await viewPasses();
    else if (route === "trains") await viewTrains();
    else if (route === "train") await viewTrain(arg, arg2);
    else if (route === "record") await viewRecord(arg);
    else if (route === "eot" || route === "hot") await viewDecodes(route);
    else if (route === "decoders") await viewDecoders();
    else if (route === "dpu") await (arg ? viewDpuTrain(arg) : viewDpu());
    else if (route === "units") await viewUnits();
    else if (route === "locos") await viewLocos();
    else if (route === "waysides") await viewWaysides();
    else if (route === "unit") await viewUnit(arg);
    else if (route === "pass") await viewPass(arg);
    else { route = "dashboard"; await viewDashboard(); }
  } catch (e) {
    $view.innerHTML = `<section><div class="empty bad">${esc(e.message)}</div></section>`;
  }
}

// ---- theme: auto (follows the system), light or dark; the map follows it ----
const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
function applyTheme(t) {
  const root = document.documentElement;
  root.dataset.theme = t;
  const dark = t === "dark" || (t === "auto" && darkQuery.matches);
  const changed = root.dataset.dark !== (dark ? "1" : "0");
  root.dataset.dark = dark ? "1" : "0";
  document.querySelectorAll("#theme button").forEach((b) => b.classList.toggle("cur", b.dataset.t === t));
  if (changed && M.map) baseKinds().forEach(fillBase);
}
document.getElementById("theme").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-t]");
  if (!b) return;
  localStorage.setItem("fredhub-theme", b.dataset.t);
  applyTheme(b.dataset.t);
});
darkQuery.addEventListener("change", () => applyTheme(document.documentElement.dataset.theme));
applyTheme(localStorage.getItem("fredhub-theme") || "auto");
document.getElementById("menu").addEventListener("click", () => document.getElementById("side").classList.toggle("open"));

function connect() {
  const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${location.pathname.replace(/[^/]*$/, "")}api/live`);
  ws.onopen = () => { $conn.className = "up"; $conn.textContent = "live"; if (M.map) loadBeacons(); };
  ws.onclose = () => { $conn.className = "down"; $conn.textContent = "offline"; setTimeout(connect, 3000); };
  ws.onmessage = (ev) => {
    try {
      const m = JSON.parse(ev.data);
      if (m.kind === "decoder") { decoders.set(m.key, m); renderDecoders(); if (route === "decoders") renderProbes(); }
      else if (m.kind === "dpu") onLiveDpu();
      else if (m.kind === "itc") onLiveBeacon(m);
      else if (m.kind === "probe") { probeRows.unshift({ ...m.msg, ts_ms: m.ts_ms }); probeRows.length = Math.min(probeRows.length, PROBE_SHOW); if (route === "decoders") renderProbes(); }
      else onLiveFrame(m);
    } catch (_) {}
  };
}

window.addEventListener("hashchange", () => { dpuAll = false; render(); });

api("api/stats").then((s) => { document.getElementById("ver").textContent = s.version ? `v${s.version}` : ""; }).catch(() => {});
setInterval(renderDecoders, 10000);
api("api/decoders").then((d) => { d.forEach((x) => decoders.set(x.key, x)); renderDecoders(); }).catch(() => {});
render();
connect();
