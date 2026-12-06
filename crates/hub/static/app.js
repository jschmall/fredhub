"use strict";
const $view = document.getElementById("view");
const $conn = document.getElementById("conn");
const decoders = new Map();
const PER_PAGE = 20;
let livePage = 1;
let live = null; // { page, pages, total, groups: [{ pass, frames }] }
const expanded = new Set();      // pass ids whose bursts are shown
const openBursts = new Set();    // "passId:firstFrameId" of bursts whose frames are shown
const BURST_GAP_MS = 5000;       // frames closer than this belong to one radio burst
let missed = 0; // frames that arrived while viewing a later page
let route = "";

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
const latestEot = (frames) => frames.find((f) => !isHot(f));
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
  return `<table><tr><th>Decoder</th><th>Status</th><th>Input</th><th title="seconds of signal per second">Realtime</th><th title="channel power over the last interval, dBFS">Power mean / peak</th><th>Syncs</th><th>Frames</th><th>BCH failed</th><th>Overflows</th><th>Uptime</th></tr>${rows.join("")}</table>`;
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

function burstRows(p, frames) {
  return splitBursts(frames).map((bf) => {
    const key = `${p.id}:${bf[bf.length - 1].id}`;
    const open = openBursts.has(key);
    const f = bf[0], ef = latestEot(bf);
    const fixed = bf.filter((x) => x.msg.bch_corrected).length;
    const nh = bf.filter(isHot).length, ne = bf.length - nh;
    return `<tr class="sub burst2" data-burst="${key}">
        <td></td>
        <td><span class="tog">${open ? "▾" : "▸"}</span> ${clock(f.ts_ms)}</td>
        <td class="muted">burst</td>
        ${ef ? valueCells(ef.msg.eot || {}) : hotCells(f)}
        <td class="muted">${num(f.msg.level_dbfs, 1)} dB</td>
        <td>${ne ? `${ne} <span class="muted">frame${ne === 1 ? "" : "s"}</span>` : ""}${nh ? ` <span class="tag hot">${nh} HOT</span>` : ""}<span class="muted">${fixed ? ` · ${fixed} BCH-fixed` : ""}</span></td>
        <td class="muted">${esc(f.msg.station || "")}</td>
      </tr>${open ? bf.map((fr) => frameRow(fr, false, true)).join("") : ""}`;
  }).join("");
}

function burstBody(g, flash) {
  const p = g.pass, f = g.frames[0] || {}, ef = latestEot(g.frames);
  const open = expanded.has(p.id);
  const nb = splitBursts(g.frames).length;
  const all = p.frames + (p.hot_frames || 0);
  const more = all > g.frames.length ? `<tr class="sub"><td></td><td colspan="10" class="muted">… ${all - g.frames.length} older frames on the <a href="#/pass/${p.id}">pass page</a></td></tr>` : "";
  const values = ef ? valueCells({ ...ef.msg.eot, pressure_psig: ef.msg.eot.pressure_psig ?? p.last_pressure })
    : p.last_pressure != null ? `<td>${p.last_pressure} psi</td><td colspan="4"></td>` : hotCells(f);
  return `<tbody data-pass="${p.id}" class="${flash ? "new" : ""}">
    <tr class="burst" data-toggle="${p.id}">
      <td class="tog" aria-label="${open ? "collapse" : "expand"}">${open ? "▾" : "▸"}</td>
      <td>${clock(p.end_ms)}</td>
      <td><a href="#/unit/${p.unit_addr}">${p.unit_addr}</a></td>
      ${values}
      <td class="muted">${num(f.msg && f.msg.level_dbfs, 1)} dB</td>
      <td>${p.frames ? `<b>${p.frames}</b> <span class="muted">frames</span>` : ""}${p.hot_frames ? ` <span class="tag hot">${p.hot_frames} HOT</span>` : ""} <span class="muted">· ${nb}${all > g.frames.length ? "+" : ""} burst${nb === 1 ? "" : "s"}${p.end_ms > p.start_ms ? " · " + dur(p.end_ms - p.start_ms) : ""}</span></td>
      <td><a href="#/pass/${p.id}">#${p.id}</a> <span class="muted">${esc(p.station || "")}</span></td>
    </tr>
    ${open ? burstRows(p, g.frames) + more : ""}
  </tbody>`;
}
const burstHead = `<thead><tr><th></th><th>Last heard</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Frames</th><th>Pass · station</th></tr></thead>`;

function pager() {
  if (!live || live.pages <= 1) return "";
  const btn = (n, label = n, dis = false) => `<button data-page="${n}" ${dis ? "disabled" : ""} class="${n === live.page && label === n ? "cur" : ""}">${label}</button>`;
  const nums = [];
  for (let n = 1; n <= live.pages; n++) {
    if (n === 1 || n === live.pages || Math.abs(n - live.page) <= 2) nums.push(btn(n));
    else if (nums[nums.length - 1] !== "…") nums.push("…");
  }
  return `<div class="pager">${btn(live.page - 1, "‹ Prev", live.page <= 1)}${nums.join("")}${btn(live.page + 1, "Next ›", live.page >= live.pages)}
    <span class="muted">${live.total} bursts</span></div>`;
}

function renderBursts(flashId) {
  const el = document.getElementById("bursts");
  if (!el || !live) return;
  const note = missed && livePage !== 1 ? `<div class="notice">${missed} new frame${missed === 1 ? "" : "s"} since you left page 1 · <button data-page="1">Back to page 1</button></div>` : "";
  el.innerHTML = live.groups.length
    ? `${note}<table class="bursts">${burstHead}${live.groups.map((g) => burstBody(g, g.pass.id === flashId)).join("")}</table>${pager()}`
    : `<div class="empty">Waiting for frames from fredd…</div>`;
}

async function loadBursts(page) {
  livePage = page;
  if (page === 1) missed = 0;
  live = await api(`api/bursts?page=${page}&per_page=${PER_PAGE}`);
  renderBursts();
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
    <section><h2>Recent units <span class="muted">· one row per unit pass · click to see its bursts, click a burst to see its frames</span></h2><div id="bursts"></div></section>`;
  const el = document.getElementById("bursts");
  el.addEventListener("click", (ev) => {
    const pg = ev.target.closest("[data-page]");
    if (pg && !pg.disabled) { loadBursts(+pg.dataset.page).then(() => el.scrollIntoView({ block: "start" })); return; }
    if (ev.target.closest("a")) return;
    const br = ev.target.closest("[data-burst]");
    if (br) { const k = br.dataset.burst; openBursts.has(k) ? openBursts.delete(k) : openBursts.add(k); renderBursts(); return; }
    const row = ev.target.closest("[data-toggle]");
    if (!row) return;
    const id = +row.dataset.toggle;
    expanded.has(id) ? expanded.delete(id) : expanded.add(id);
    renderBursts();
  });
  await loadBursts(livePage);
}

function onLiveFrame(f) {
  if (route !== "live") return;
  const hot = isHot(f);
  const n = document.getElementById(hot ? "t-hot" : "t-frames"); if (n) n.textContent = +n.textContent + 1;
  if (f.new_pass) { const p = document.getElementById("t-passes"); if (p) p.textContent = +p.textContent + 1; }
  const l = document.getElementById("t-last"); if (l) l.textContent = "just now";
  if (!live) return;
  if (livePage !== 1) { missed++; renderBursts(); return; }
  const e = f.msg.eot || {};
  let i = live.groups.findIndex((g) => g.pass.id === f.pass_id);
  let g;
  if (i >= 0) {
    g = live.groups.splice(i, 1)[0];
    const p = g.pass;
    p.end_ms = Math.max(p.end_ms, f.ts_ms);
    if (hot) p.hot_frames = (p.hot_frames || 0) + 1;
    else {
      p.frames += 1;
      p.last_pressure = e.pressure_psig;
      p.min_pressure = Math.min(p.min_pressure ?? e.pressure_psig, e.pressure_psig);
      p.max_pressure = Math.max(p.max_pressure ?? e.pressure_psig, e.pressure_psig);
    }
    g.frames.unshift(f);
  } else {
    const pr = hot ? null : e.pressure_psig;
    g = { pass: { id: f.pass_id, unit_addr: f.unit_addr, station: f.msg.station, start_ms: f.ts_ms, end_ms: f.ts_ms, frames: hot ? 0 : 1,
                  hot_frames: hot ? 1 : 0, min_pressure: pr, max_pressure: pr, last_pressure: pr, moving_frames: e.motion ? 1 : 0 },
          frames: [f] };
    live.total += 1;
    live.pages = Math.max(1, Math.ceil(live.total / PER_PAGE));
  }
  live.groups.unshift(g);
  live.groups.length = Math.min(live.groups.length, PER_PAGE);
  renderBursts(g.pass.id);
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
  document.querySelectorAll("nav a").forEach((a) => a.classList.toggle("active", a.dataset.view === route || (route === "unit" && a.dataset.view === "units") || (route === "pass" && a.dataset.view === "passes")));
  try {
    if (route === "passes") await viewPasses();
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
      if (m.kind === "decoder") { decoders.set(m.key, m); if (route === "live") renderDecoders(); }
      else onLiveFrame(m);
    } catch (_) {}
  };
}

window.addEventListener("hashchange", render);
api("api/stats").then((s) => { document.getElementById("ver").textContent = s.version ? `v${s.version}` : ""; }).catch(() => {});
setInterval(() => { if (route === "live") renderDecoders(); }, 10000);
render();
connect();
