"use strict";
const $view = document.getElementById("view");
const $conn = document.getElementById("conn");
let liveRows = [];
const decoders = new Map();
let route = "";

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const time = (ms) => new Date(ms).toLocaleString();
const clock = (ms) => new Date(ms).toLocaleTimeString();
const dur = (ms) => { const s = Math.round(ms / 1000); return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`; };
const ago = (ms) => { const s = (Date.now() - ms) / 1000; return s < 60 ? "just now" : s < 3600 ? `${Math.floor(s / 60)} min ago` : s < 86400 ? `${Math.floor(s / 3600)} h ago` : `${Math.floor(s / 86400)} d ago`; };
const api = async (path) => { const r = await fetch(path); if (!r.ok) throw new Error(`${path}: ${r.status}`); return r.json(); };
const yes = (b) => (b ? "yes" : "—");
const battClass = { ok: "ok", low: "warn", very_low: "bad", not_monitored: "muted" };

function frameRow(f, isNew) {
  const e = f.msg.eot || {};
  return `<tr class="${isNew ? "new" : ""}">
    <td>${clock(f.ts_ms)}</td>
    <td><a href="#/unit/${e.unit_addr}">${e.unit_addr}</a></td>
    <td>${e.pressure_psig} psi</td>
    <td>${yes(e.motion)}</td>
    <td>${yes(e.marker_light)}</td>
    <td class="${battClass[e.battery_cond] || ""}">${esc(e.battery_cond)} · ${e.battery_charge_pct}%</td>
    <td>${esc(e.arm_status)}</td>
    <td class="muted">${f.msg.level_dbfs ?? ""} dB${f.msg.bch_corrected ? " · fixed " + f.msg.bch_corrected : ""}</td>
    <td class="muted">${esc(f.msg.station || "")}</td>
    <td><a href="#/pass/${f.pass_id}">#${f.pass_id}</a></td>
  </tr>`;
}
const frameHead = `<tr><th>Time</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Station</th><th>Pass</th></tr>`;

function passTable(passes, showUnit = true) {
  if (!passes.length) return `<div class="empty">No passes yet.</div>`;
  return `<table><tr><th>Pass</th>${showUnit ? "<th>Unit</th>" : ""}<th>Start</th><th>Duration</th><th>Frames</th><th>Pressure (min–max)</th><th>Moving</th><th>Station</th></tr>
  ${passes.map((p) => `<tr><td><a href="#/pass/${p.id}">#${p.id}</a></td>
    ${showUnit ? `<td><a href="#/unit/${p.unit_addr}">${p.unit_addr}</a></td>` : ""}
    <td>${time(p.start_ms)}</td><td>${dur(p.end_ms - p.start_ms)}</td><td>${p.frames}</td>
    <td>${p.min_pressure}–${p.max_pressure} psi</td><td>${p.moving_frames}/${p.frames}</td><td class="muted">${esc(p.station || "")}</td></tr>`).join("")}</table>`;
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
      <td>${s.power_mean_dbfs ?? "—"} / <span class="${keyed ? "warn" : ""}" title="${keyed ? "a carrier keyed up in this interval" : ""}">${s.power_peak_dbfs ?? "—"}</span></td>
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

async function viewLive() {
  const [stats, frames, decs] = await Promise.all([api("api/stats"), api("api/frames?limit=100"), api("api/decoders")]);
  decs.forEach((d) => decoders.set(d.key, d));
  liveRows = frames;
  const t = stats.totals;
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Frames stored</small><b id="t-frames">${t.frames}</b></div>
      <div class="tile"><small>Train passes</small><b id="t-passes">${t.passes}</b></div>
      <div class="tile"><small>EOT units</small><b>${t.units}</b></div>
      <div class="tile"><small>Last frame</small><b id="t-last" style="font-size:16px">${t.last_frame_ms ? ago(t.last_frame_ms) : "never"}</b></div>
    </div>
    <section><h2>Decoders</h2><div id="decoders">${decoderTable()}</div></section>
    <section><h2>Live frames</h2>
      ${frames.length ? `<table id="live">${frameHead}${frames.map((f) => frameRow(f)).join("")}</table>` : `<div class="empty" id="live-empty">Waiting for frames from fredd…</div><table id="live" hidden>${frameHead}</table>`}
    </section>`;
}

function onLiveFrame(f) {
  if (route !== "live") return;
  const table = document.getElementById("live");
  if (!table) return;
  table.hidden = false;
  document.getElementById("live-empty")?.remove();
  table.rows[0].insertAdjacentHTML("afterend", frameRow(f, true));
  while (table.rows.length > 201) table.deleteRow(-1);
  const n = document.getElementById("t-frames"); if (n) n.textContent = +n.textContent + 1;
  if (f.new_pass) { const p = document.getElementById("t-passes"); if (p) p.textContent = +p.textContent + 1; }
  const l = document.getElementById("t-last"); if (l) l.textContent = "just now";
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
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Unit</small><b><a href="#/unit/${p.unit_addr}">${p.unit_addr}</a></b></div>
      <div class="tile"><small>Start</small><b style="font-size:16px">${time(p.start_ms)}</b></div>
      <div class="tile"><small>Duration</small><b>${dur(p.end_ms - p.start_ms)}</b></div>
      <div class="tile"><small>Frames</small><b>${p.frames}</b></div>
    </div>
    <section><h2>Brake-pipe pressure</h2><div class="chart">${chart(d.frames)}</div></section>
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
setInterval(() => { if (route === "live") renderDecoders(); }, 10000);
render();
connect();
