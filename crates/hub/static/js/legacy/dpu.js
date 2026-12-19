"use strict";
import { $view, route, routeArg, rerender, esc, time, clock, dur, ago, api, num, IN_RANGE_MS, range } from "./common.js";
import { pager } from "./decodes.js";
import { chart, tsChart } from "../charts.js";

// ---- distributed power (DPU) ----
export let dpuHours = 24;
export let dpuAll = false;
export function resetDpuAll() { dpuAll = false; }              // the open train's message list shows everything
export const DPU_SHOWN = 100;
export const ADDR_NOTE = "radio address, not a road number";
export const dpuWord = (v, raw) => v ? esc(String(v).replace("dynamic_setup", "dynamic set-up")) : raw == null ? "—" : `<span class="muted" title="code not known">0x${raw.toString(16).padStart(2, "0")}</span>`;
export const mhz = (hz) => (hz / 1e6).toFixed(3);
export const dpuUnits = (t, role) => t.units.filter((u) => u.role === role);
export const dpuInRange = (t) => Date.now() - t.end_ms < IN_RANGE_MS;
export const dpuLink = (t, text) => `<a href="#/raw/dpu?train=${t.id}">${text}</a>`;
export const addrs = (units) => units.length ? units.map((u) => `<span class="mono" title="${ADDR_NOTE}">${esc(u.addr)}</span>`).join(", ") : `<span class="muted">not heard</span>`;
/** The lead's newest command. */
export const dpuCommand = (t) => dpuUnits(t, "lead").filter((u) => u.state).sort((a, b) => b.state_ms - a.state_ms)[0]?.state;

/** One line per remote (or one saying that none was heard). */
export const perRemote = (t, f) => { const r = dpuUnits(t, "remote"); return r.length ? r.map((u) => `<div>${f(u.state)}</div>`).join("") : `<span class="muted">not heard</span>`; };

export function dpuTable(list) {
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

export async function viewDpu() {
  const d = await api(`api/dpu?hours=${dpuHours}`);
  if (route !== "dpu" || routeArg) return;
  const seg = `<span class="seg">${[24, 72, 168].map((h) => `<button data-h="${h}" class="${h === dpuHours ? "cur" : ""}">${h < 48 ? `${h} h` : `${h / 24} d`}</button>`).join(" ")}</span>`;
  $view.innerHTML = `<section><h2>Distributed power <span class="muted">· trains with remote-controlled locomotives · lead and remote share one channel</span>${seg}</h2>${dpuTable(d.trains)}</section>`;
  $view.querySelectorAll(".seg button").forEach((b) => b.addEventListener("click", () => { dpuHours = +b.dataset.h; rerender(); }));
}

/** Throttle as a chart level: 1-8 power, 0 idle, -1 dynamic brake, -2 off. */
export const LEVELS = { off: -2, dynamic: -1, idle: 0 };
export const level = (t) => t == null ? null : t in LEVELS ? LEVELS[t] : /^N[1-8]$/.test(t) ? +t[1] : null;
export const levelName = (v) => ({ "-2": "off", "-1": "dynamic", 0: "idle" }[v] ?? `N${v}`);

export function dpuMessageRow(m) {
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

export async function viewDpuTrain(id) {
  const d = await api(`api/dpu/${encodeURIComponent(id)}`);
  if (route !== "dpu" || routeArg !== id) return;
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
  document.getElementById("dpu-all")?.addEventListener("click", () => { dpuAll = true; rerender(); });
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

export const dpuTile = (trains) => { const near = trains.filter(dpuInRange); return near.length ? near.map((t) => dpuLink(t, mhz(t.freq_hz))).join(" ") : "—"; };
export let dpuTimer = null;
/** A DPU message arrived: refresh what shows it, at most every 2 s. */
export function onLiveDpu() {
  if (dpuTimer || (route !== "dpu" && route !== "dashboard")) return;
  dpuTimer = setTimeout(async () => {
    dpuTimer = null;
    try {
      // not while someone is reading a graph
      if (route === "dpu" && !document.querySelector(".ts .tip:not([hidden])")) await (routeArg ? viewDpuTrain(routeArg) : viewDpu());
      else if (route === "dashboard") { const d = await api("api/dpu?hours=1"), el = document.getElementById("t-dpu"); if (el) el.innerHTML = dpuTile(d.trains); }
    } catch (_) {}
  }, 2000);
}
