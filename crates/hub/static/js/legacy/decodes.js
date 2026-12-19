"use strict";
import { $view, PER_PAGE, sections, expanded, openBursts, route, esc, time, clock, dur, ago, api, num, isHot, unitOf, HOT_CMD, splitBursts, valueCells, fixedNote, plural, unitLink, tog } from "./common.js";

/** HOT command shown across the five EOT value columns. */
export function hotCells(f) {
  const h = f.msg.hot || {};
  const em = h.command === "emergency";
  const code = h.command === "unknown" ? ` 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")}` : "";
  return `<td colspan="5"><span class="tag hot">HOT</span> <span class="${em ? "bad" : ""}">${esc(HOT_CMD[h.command] || h.command)}${code}</span>${h.parity_ok === false ? ' <span class="muted" title="trailing parity bit did not match">· parity</span>' : ""}</td>`;
}

export function frameRow(f, isNew, sub = false) {
  const e = f.msg.eot || {};
  return `<tr class="${isNew ? "new" : ""}${sub ? " sub" : ""}">${sub ? "<td></td>" : ""}
    <td>${clock(f.ts_ms)}</td>
    <td><a href="#/eot/${unitOf(f)}">${unitOf(f)}</a></td>
    ${isHot(f) ? hotCells(f) : valueCells(e)}
    <td class="muted">${num(f.msg.level_dbfs, 1)} dB${!sub && f.msg.bch_corrected ? " · fixed " + f.msg.bch_corrected : ""}</td>
    ${sub
      ? `<td class="muted">${f.msg.bch_corrected ? "BCH fixed " + f.msg.bch_corrected : ""}</td><td class="muted">${esc(f.msg.station || "")}</td>`
      : `<td class="muted">${esc(f.msg.station || "")}</td><td><a href="#/raw/eot?pass=${f.pass_id}">#${f.pass_id}</a></td>`}
  </tr>`;
}
export const frameHead = `<tr><th>Time</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Station</th><th>Pass</th></tr>`;

export function passTable(passes, showUnit = true) {
  if (!passes.length) return `<div class="empty">No passes yet.</div>`;
  return `<table><tr><th>Pass</th>${showUnit ? "<th>Unit</th>" : ""}<th>Start</th><th>Duration</th><th>Frames</th><th>HOT</th><th>Pressure (min–max)</th><th>Moving</th><th>Station</th></tr>
  ${passes.map((p) => `<tr><td><a href="#/raw/eot?pass=${p.id}">#${p.id}</a></td>
    ${showUnit ? `<td><a href="#/eot/${p.unit_addr}">${p.unit_addr}</a></td>` : ""}
    <td>${time(p.start_ms)}</td><td>${dur(p.end_ms - p.start_ms)}</td><td>${p.frames}</td><td>${p.hot_frames || ""}</td>
    <td>${p.min_pressure == null ? "—" : `${p.min_pressure}–${p.max_pressure} psi`}</td><td>${p.moving_frames}/${p.frames}</td><td class="muted">${esc(p.station || "")}</td></tr>`).join("")}</table>`;
}

// ---- EOT section: unit pass -> bursts -> frames ----
export const EOT_HEAD = `<thead><tr><th></th><th>Last heard</th><th>Unit</th><th>Brake pipe</th><th>Moving</th><th>Marker</th><th>Battery</th><th>Arm</th><th>Signal</th><th>Frames</th><th>Pass</th></tr></thead>`;

/** Signal details of one frame: audio level, RF level, carrier offset; raw bits as a tooltip. */
export function sigCell(f) {
  const m = f.msg;
  const parts = [`${num(m.level_dbfs, 1)} dB`];
  if (m.rf_dbfs != null) parts.push(`RF ${num(m.rf_dbfs, 1)} dBFS`);
  if (m.freq_offset_hz != null) parts.push(`${m.freq_offset_hz > 0 ? "+" : ""}${num(m.freq_offset_hz, 0)} Hz`);
  return `<td class="muted" title="${esc(m.raw ? `raw ${m.raw}` : "")}">${parts.join(" · ")}</td>`;
}

export function eotFrameRow(f) {
  return `<tr class="sub"><td></td><td>${clock(f.ts_ms)}</td><td>${unitLink(unitOf(f))}</td>${valueCells(f.msg.eot || {})}
    ${sigCell(f)}<td class="muted">${f.msg.bch_corrected ? "BCH fixed " + f.msg.bch_corrected : ""}</td><td></td></tr>`;
}

export function eotGroup(g, flash) {
  const p = g.pass, f = g.frames[0], key = `eot:${p.id}`, open = expanded.has(key);
  const bursts = splitBursts(g.frames), more = p.frames > g.frames.length;
  const rows = !open ? "" : bursts.map((bf) => {
    const bk = `${key}:${bf[bf.length - 1].id}`, bo = openBursts.has(bk), h = bf[0];
    return `<tr class="sub burst2" data-burst="${bk}"><td></td><td>${tog(bo)} ${clock(h.ts_ms)}</td><td class="muted">burst</td>
        ${valueCells(h.msg.eot || {})}<td class="muted">${num(h.msg.level_dbfs, 1)} dB</td>
        <td>${bf.length} <span class="muted">frame${bf.length === 1 ? "" : "s"}${fixedNote(bf)}</span></td><td></td></tr>
      ${bo ? bf.map(eotFrameRow).join("") : ""}`;
  }).join("") + (more ? `<tr class="sub"><td></td><td colspan="10" class="muted">… ${p.frames - g.frames.length} older frames on the <a href="#/raw/eot?pass=${p.id}">pass page</a></td></tr>` : "");
  return `<tbody class="${flash ? "new" : ""}">
    <tr class="burst" data-toggle="${key}">
      <td class="tog">${open ? "▾" : "▸"}</td><td>${clock(g.last_ms ?? f.ts_ms)}</td><td>${unitLink(p.unit_addr)}</td>
      ${valueCells(f.msg.eot || {})}
      <td class="muted">${num(f.msg.level_dbfs, 1)} dB</td>
      <td><b>${p.frames}</b> <span class="muted">frames · ${bursts.length}${more ? "+" : ""} burst${bursts.length === 1 ? "" : "s"}${p.end_ms > p.start_ms ? " · " + dur((g.last_ms ?? p.end_ms) - p.start_ms) : ""}</span></td>
      <td><a href="#/raw/eot?pass=${p.id}">#${p.id}</a></td>
    </tr>${rows}
  </tbody>`;
}

// ---- HOT section: unit -> transmissions -> frames ----
export const HOT_HEAD = `<thead><tr><th></th><th>Last heard</th><th>Unit addressed</th><th>Command</th><th>Frames</th><th title="trailing odd-parity bit">Parity</th><th>Signal</th><th>Pass</th></tr></thead>`;

export function cmdCell(frames) {
  const em = frames.some((x) => (x.msg.hot || {}).command === "emergency");
  if (em) return `<td><span class="bad"><b>EMERGENCY brake</b></span></td>`;
  const h = frames[0].msg.hot || {};
  const code = h.command === "unknown" ? ` 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")}` : "";
  return `<td>${esc(HOT_CMD[h.command] || h.command)}${code}</td>`;
}
export function parityCell(frames) {
  const bad = frames.filter((x) => (x.msg.hot || {}).parity_ok === false).length;
  return bad ? `<td class="warn">${bad} failed</td>` : `<td class="ok">ok</td>`;
}

export function hotFrameRow(f) {
  const h = f.msg.hot || {};
  return `<tr class="sub"><td></td><td>${clock(f.ts_ms)}</td><td>${unitLink(unitOf(f))}</td>${cmdCell([f])}
    <td class="muted">code 0x${(h.command_code ?? 0).toString(16).padStart(2, "0")} · header ${h.header ?? "?"}${f.msg.bch_corrected ? " · BCH fixed " + f.msg.bch_corrected : ""}</td>
    ${parityCell([f])}${sigCell(f)}<td></td></tr>`;
}

export function hotGroup(g, flash) {
  const p = g.pass, f = g.frames[0], key = `hot:${p.id}`, open = expanded.has(key);
  const tx = splitBursts(g.frames), n = p.hot_frames || g.frames.length, more = n > g.frames.length;
  const rows = !open ? "" : tx.map((bf) => {
    const bk = `${key}:${bf[bf.length - 1].id}`, bo = openBursts.has(bk), h = bf[0];
    return `<tr class="sub burst2" data-burst="${bk}"><td></td><td>${tog(bo)} ${clock(h.ts_ms)}</td><td class="muted">transmission</td>
        ${cmdCell(bf)}<td>${bf.length} <span class="muted">frame${bf.length === 1 ? "" : "s"}${fixedNote(bf)}</span></td>
        ${parityCell(bf)}<td class="muted">${num(h.msg.level_dbfs, 1)} dB</td><td></td></tr>
      ${bo ? bf.map(hotFrameRow).join("") : ""}`;
  }).join("") + (more ? `<tr class="sub"><td></td><td colspan="7" class="muted">… ${n - g.frames.length} older frames on the <a href="#/raw/eot?pass=${p.id}">pass page</a></td></tr>` : "");
  return `<tbody class="${flash ? "new" : ""}">
    <tr class="burst" data-toggle="${key}">
      <td class="tog">${open ? "▾" : "▸"}</td><td>${clock(g.last_ms ?? f.ts_ms)}</td><td>${unitLink(p.unit_addr)} <span class="muted" title="whether the EOT unit with this address was heard in the same pass">${p.frames ? `· EOT heard (${p.frames})` : "· EOT not heard"}</span></td>
      ${cmdCell(g.frames)}
      <td><b>${n}</b> <span class="muted">frame${n === 1 ? "" : "s"} · ${plural(tx.length, "transmission")}${more ? "+" : ""}</span></td>
      ${parityCell(g.frames)}<td class="muted">${num(f.msg.level_dbfs, 1)} dB</td>
      <td><a href="#/raw/eot?pass=${p.id}">#${p.id}</a></td>
    </tr>${rows}
  </tbody>`;
}

// ---- shared section plumbing ----
export const KIND = {
  eot: { head: EOT_HEAD, group: eotGroup, empty: "No EOT frames yet." },
  hot: { head: HOT_HEAD, group: hotGroup, empty: "No HOT commands yet (fredd needs FREDD_PROTOCOLS=eot,hot or hot)." },
};

export function pager(kind, d) {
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

export function renderSection(kind, flashId) {
  const el = document.getElementById(`sec-${kind}`), sec = sections[kind], d = sec.data, K = KIND[kind];
  if (!el || !d) return;
  const note = sec.missed && sec.page !== 1 ? `<div class="notice">${plural(sec.missed, "new frame")} since you left page 1 · <button data-page="1">Back to page 1</button></div>` : "";
  el.innerHTML = d.groups.length
    ? `${note}<table class="bursts">${K.head}${d.groups.map((g) => K.group(g, g.pass.id === flashId)).join("")}</table>${pager(kind, d)}`
    : `<div class="empty">${K.empty}</div>`;
}

export async function loadSection(kind, page) {
  const sec = sections[kind];
  sec.page = page;
  if (page === 1) sec.missed = 0;
  sec.data = await api(`api/bursts?kind=${kind}&page=${page}&per_page=${PER_PAGE}`);
  renderSection(kind);
}

export function wireSection(kind) {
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

export const SECTION_NOTE = {
  eot: "end-of-train, rear → head · click a unit for its bursts, a burst for its frames · hover a frame's signal for its raw bits",
  hot: "head-of-train, head → rear · click a unit for its transmissions, a transmission for its frames",
};
export async function viewDecodes(kind) {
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

export function onLiveFrame(f) {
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

