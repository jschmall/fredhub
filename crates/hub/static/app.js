"use strict";
const $view = document.getElementById("view");
const $conn = document.getElementById("conn");
const decoders = new Map();
const PER_PAGE = 10;
const BURST_GAP_MS = 5000;       // frames closer than this belong to one radio burst
// One live section per protocol: { page, data: { page, pages, total, groups: [{ pass, last_ms, frames }] }, missed }
const sections = { eot: { page: 1, data: null, missed: 0 }, hot: { page: 1, data: null, missed: 0 } };
const expanded = new Set();      // "kind:passId" of unit rows whose bursts are shown
const openBursts = new Set();    // "kind:passId:oldestFrameId" of bursts whose frames are shown
let route = "";
let cfg = { speed_units: ["mph", "kmh"] };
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

function decoderTable() {
  if (!decoders.size) return `<div class="empty">No decoder has reported yet (fredd sends stats to its UDP/TCP outputs every FREDD_STATS_INTERVAL seconds).</div>`;
  const rows = [...decoders.values()].map((d) => {
    const s = d.stats;
    const stale = Date.now() - d.received_ms > 3 * 1000 * Math.max(5, s.interval_s || 60);
    const rt = s.realtime;
    const rtClass = rt == null ? "" : rt > 0.98 && rt < 1.02 ? "ok" : rt > 0.9 ? "warn" : "bad";
    const keyed = s.power_peak_dbfs != null && s.power_mean_dbfs != null && s.power_peak_dbfs - s.power_mean_dbfs > 10;
    return `<tr>
      <td>${esc(d.key)}</td>
      <td class="${stale ? "bad" : "ok"}">${stale ? "stale" : "ok"} · ${ago(d.received_ms)}</td>
      <td class="muted" title="${esc(s.input)}">${esc(String(s.input || "").slice(0, 48))}</td>
      <td class="${rtClass}">${rt == null ? "" : rt.toFixed(3)}</td>
      <td>${num(s.power_mean_dbfs)} / <span class="${keyed ? "warn" : ""}" title="${keyed ? "a carrier keyed up in this interval" : ""}">${num(s.power_peak_dbfs)}</span></td>
      <td>${s.syncs}</td><td>${s.frames}</td><td>${s.bch_failed}</td>
      <td class="${s.overflows ? "warn" : ""}">${s.overflows}</td>
      <td class="muted">${dur(s.uptime_s * 1000)}</td>
    </tr>`;
  });
  const silent = [...decoders.values()].filter((d) => Date.now() - d.received_ms > 3 * 1000 * Math.max(5, d.stats.interval_s || 60));
  const notice = silent.map((d) => `<div class="notice">Decoder ${esc(d.key)} has not reported for ${dur(Date.now() - d.received_ms)}: no frames are being received from it.</div>`).join("");
  return `${notice}<table><tr><th>Decoder</th><th>Status</th><th>Input</th><th title="seconds of signal per second">Realtime</th><th title="channel power over the last interval, dBFS">Power mean / peak</th><th>Syncs</th><th>Frames</th><th>BCH failed</th><th>Overflows</th><th>Uptime</th></tr>${rows.join("")}</table>`;
}

function renderDecoders() {
  const el = document.getElementById("decoders");
  if (el) el.innerHTML = decoderTable();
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

function eotFrameRow(f) {
  return `<tr class="sub"><td></td><td>${clock(f.ts_ms)}</td><td>${unitLink(unitOf(f))}</td>${valueCells(f.msg.eot || {})}
    <td class="muted">${num(f.msg.level_dbfs, 1)} dB</td><td class="muted">${f.msg.bch_corrected ? "BCH fixed " + f.msg.bch_corrected : ""}</td><td></td></tr>`;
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
    ${parityCell([f])}<td class="muted">${num(f.msg.level_dbfs, 1)} dB</td><td></td></tr>`;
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
      <td class="tog">${open ? "▾" : "▸"}</td><td>${clock(g.last_ms ?? f.ts_ms)}</td><td>${unitLink(p.unit_addr)}</td>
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
    <span class="muted">${plural(d.total, "unit pass")}</span></div>`;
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

async function viewLive() {
  const [stats, decs] = await Promise.all([api("api/stats"), api("api/decoders")]);
  decs.forEach((d) => decoders.set(d.key, d));
  const t = stats.totals;
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>EOT frames</small><b id="t-frames">${t.frames}</b></div>
      <div class="tile"><small>HOT commands</small><b id="t-hot">${t.hot_frames ?? 0}</b></div>
      <div class="tile"><small>Train passes</small><b id="t-passes">${t.passes}</b></div>
      <div class="tile"><small>EOT units</small><b>${t.units}</b></div>
      <div class="tile"><small>Last frame</small><b id="t-last" style="font-size:16px">${t.last_frame_ms ? ago(t.last_frame_ms) : "never"}</b></div>
    </div>
    <section><h2>Decoders</h2><div id="decoders">${decoderTable()}</div></section>
    <section><h2>Recent EOT units <span class="muted">· end-of-train, rear → head · click a unit for its bursts, a burst for its frames</span></h2><div id="sec-eot"></div></section>
    <section><h2>Recent HOT commands <span class="muted">· head-of-train, head → rear · click a unit for its transmissions, a transmission for its frames</span></h2><div id="sec-hot"></div></section>
    <section hidden><h2>Probe channels <span class="muted">· survey of other channels (e.g. DPU) · fields are shown as if the frame were EOT/HOT and may mean something else</span></h2><div id="sec-probe"></div></section>`;
  wireSection("eot");
  wireSection("hot");
  await Promise.all([loadSection("eot", sections.eot.page), loadSection("hot", sections.hot.page),
    api(`api/probe?limit=${PROBE_SHOW}`).then((rows) => { probeRows = rows; renderProbes(); })]);
}

// Probe channels (fredd --probe): survey of unknown traffic such as DPU, shown only when used.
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
  if (route !== "live") return;
  const kind = isHot(f) ? "hot" : "eot";
  const n = document.getElementById(kind === "hot" ? "t-hot" : "t-frames"); if (n) n.textContent = +n.textContent + 1;
  if (f.new_pass) { const p = document.getElementById("t-passes"); if (p) p.textContent = +p.textContent + 1; }
  const l = document.getElementById("t-last"); if (l) l.textContent = "just now";
  const sec = sections[kind], d = sec.data;
  if (!d) return;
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

async function viewTrains() {
  const d = await api(`api/trains?hours=${trainHours}`);
  const by = (k) => d.trains.filter((t) => t.kind === k);
  const seg = `<span class="seg">${[24, 72, 168].map((h) => `<button data-h="${h}" class="${h === trainHours ? "cur" : ""}">${h < 48 ? `${h} h` : `${h / 24} d`}</button>`).join(" ")}</span>`;
  const trains = by("train"), polling = by("polling"), idle = by("idle");
  $view.innerHTML = `
    <section><h2>Trains <span class="muted">· EOT units heard moving, last ${trainHours < 48 ? `${trainHours} h` : `${trainHours / 24} days`}</span>${seg}</h2>
    ${trains.length ? `<table><tr><th>Unit</th><th>First heard</th><th>In range</th><th>EOT</th><th>HOT</th><th>Moving</th><th>Brake pipe</th><th title="transmitters heard under this address">Transmitters</th><th title="Doppler estimate at closest approach">Speed</th></tr>
      ${trains.map((t) => `<tr><td>${trainLink(t, t.unit_addr)}</td><td>${time(t.start_ms)}</td><td>${dur(t.end_ms - t.start_ms)}</td><td>${t.eot_frames}</td><td>${t.hot_frames || ""}</td><td>${pct(t.moving_frames, t.eot_frames)}</td><td>${range(t)}</td>${txCell(t)}${speedCell(t)}</tr>`).join("")}</table>`
      : `<div class="empty">No trains in this period.</div>`}</section>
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

async function viewTrain(unit, start) {
  const t = await api(`api/trains/${encodeURIComponent(unit)}/${encodeURIComponent(start)}`);
  const s = t.speed;
  const speedTile = !s ? "—" : s.none ? `<span class="muted" style="font-size:13px">${esc(NO_SPEED[s.none] || s.none)}</span>` : speedText(s.speed_ms);
  const legend = (t.transmitters || []).map((x, i) => `<span class="legend"><i style="background:${TX_COLORS[i % TX_COLORS.length]}"></i>${x.main ? "rear unit" : "other transmitter"}: ${x.offset_hz} Hz, ${x.bursts} bursts × ${x.frames_per_burst} frames, ${x.min_pressure ?? "?"}–${x.max_pressure ?? "?"} psi${x.rf_dbfs != null ? `, ${x.rf_dbfs} dBFS` : ""}</span>`).join("<br>");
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

async function render() {
  const h = location.hash.replace(/^#\/?/, "");
  const [name, arg] = h.split("/");
  route = name || "live";
  document.querySelectorAll("nav a").forEach((a) => a.classList.toggle("active", a.dataset.view === route || (route === "unit" && a.dataset.view === "units") || (route === "pass" && a.dataset.view === "passes") || (route === "train" && a.dataset.view === "trains")));
  try {
    if (route === "passes") await viewPasses();
    else if (route === "trains") await viewTrains();
    else if (route === "train") await viewTrain(arg, h.split("/")[2]);
    else if (route === "units") await viewUnits();
    else if (route === "unit") await viewUnit(arg);
    else if (route === "pass") await viewPass(arg);
    else await viewLive();
  } catch (e) {
    $view.innerHTML = `<section><div class="empty bad">${esc(e.message)}</div></section>`;
  }
}

function connect() {
  const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${location.pathname.replace(/[^/]*$/, "")}api/live`);
  ws.onopen = () => { $conn.className = "up"; $conn.textContent = "live"; };
  ws.onclose = () => { $conn.className = "down"; $conn.textContent = "offline"; setTimeout(connect, 3000); };
  ws.onmessage = (ev) => {
    try {
      const m = JSON.parse(ev.data);
      if (m.kind === "decoder") { decoders.set(m.key, m); if (route === "live") { renderDecoders(); renderProbes(); } }
      else if (m.kind === "probe") { probeRows.unshift({ ...m.msg, ts_ms: m.ts_ms }); probeRows.length = Math.min(probeRows.length, PROBE_SHOW); if (route === "live") renderProbes(); }
      else onLiveFrame(m);
    } catch (_) {}
  };
}

window.addEventListener("hashchange", render);
api("api/config").then((c) => { cfg = c; document.getElementById("maplink").hidden = !c.map; }).catch(() => {});
api("api/stats").then((s) => { document.getElementById("ver").textContent = s.version ? `v${s.version}` : ""; }).catch(() => {});
setInterval(() => { if (route === "live") renderDecoders(); }, 10000);
render();
connect();
