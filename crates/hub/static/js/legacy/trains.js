"use strict";
import { $view, rerender, esc, time, clock, dur, ago, api, cfgReady, num, isHot, speedText, NO_SPEED, speedCell, txCell, pct, range, trainLink, recordLink, itcLive, locoList, dirText, wsSpeed, lenText } from "./common.js";
import { frameRow, frameHead, passTable } from "./decodes.js";
import { TX_COLORS, burstChart, chart } from "../charts.js";

let trainHours = 24;
export async function viewTrains() {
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
  $view.querySelectorAll(".seg button").forEach((b) => b.addEventListener("click", () => { trainHours = +b.dataset.h; rerender(); }));
}

/** One joined train (train model): what each decoder added, with source and confidence. */
export async function viewRecord(id) {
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
      ${row("Distributed power", t.dpu ? `<a href="#/raw/dpu?train=${t.dpu.id}">${esc(t.dpu.train_key)}</a> (${(t.dpu.units || []).length} units)` : "", t.dpu)}
    </table></section>
    ${(t.locos || []).length ? `<section><h2>Locomotives</h2><table><tr><th>Locomotive</th><th>Radio</th><th>Handover</th><th></th><th></th></tr>
      ${t.locos.map((l) => `<tr><td>${l.number ? `${esc((l.railroad || "").toUpperCase())} ${esc(l.number)}` : "—"}</td><td>${esc(l.radio_id)}</td><td>${l.handover ? `${esc(l.handover.from)} → ${esc(l.handover.to)} ${clock(l.handover.ms)}` : ""}</td><td>${c(l)}</td><td class="muted">${esc(l.note || "")}</td></tr>`).join("")}</table></section>` : ""}
    ${(t.waysides || []).length ? `<section><h2>Waysides passed <span class="muted">· signal behind the head drops to stop or restricting</span></h2><table><tr><th>Wayside</th><th>Milepost</th><th>Head</th><th>Block clear</th><th>Signal</th></tr>
      ${t.waysides.map((w) => `<tr><td>${esc(w.name || w.wiu)}</td><td>${w.milepost ?? ""}</td><td>${clock(w.head_ms)}</td><td>${w.clear_ms ? clock(w.clear_ms) : ""}</td><td>${w.signal}: ${w.from} → ${w.to}</td></tr>`).join("")}</table></section>` : ""}
    ${(t.notes || []).length ? `<section><h2>Notes</h2><ul>${t.notes.map((n) => `<li>${esc(n)}</li>`).join("")}</ul></section>` : ""}`;
}

export async function viewTrain(unit, start) {
  const t = await api(`api/trains/${encodeURIComponent(unit)}/${encodeURIComponent(start)}`);
  const s = t.speed;
  const speedTile = !s ? "—" : s.none ? `<span class="muted" style="font-size:13px">${esc(NO_SPEED[s.none] || s.none)}</span>` : speedText(s.speed_ms);
  const legend = (t.transmitters || []).map((x, i) => `<span class="legend"><i style="background:${TX_COLORS[i % TX_COLORS.length]}"></i>${x.main ? "rear unit" : x.keyup_only ? "key-up frames only" : "other transmitter"}: ${x.offset_hz} Hz, ${x.bursts} bursts × ${x.frames_per_burst} frames, ${x.min_pressure ?? "?"}–${x.max_pressure ?? "?"} psi${x.rf_dbfs != null ? `, ${x.rf_dbfs} dBFS` : ""}</span>`).join("<br>");
  const hasRf = t.bursts.some((b) => b.rf_dbfs != null);
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Unit</small><b><a href="#/eot/${t.unit_addr}">${t.unit_addr}</a></b></div>
      <div class="tile"><small>${t.kind === "polling" ? "Polled (HOT only)" : t.kind === "idle" ? "Idle unit" : "Train"}</small><b style="font-size:16px">${time(t.start_ms)}</b></div>
      <div class="tile"><small>In range</small><b>${dur(t.end_ms - t.start_ms)}</b></div>
      <div class="tile"><small>Frames</small><b>${t.eot_frames}${t.hot_frames ? ` <span class="tag hot">${t.hot_frames} HOT</span>` : ""}</b></div>
      <div class="tile"><small>Speed</small><b>${speedTile}</b></div>
    </div>
    ${t.bursts.length ? `<section><h2>Carrier offset per burst <span class="muted">· Doppler: a train passing at speed steps down by about 3 Hz per mph at closest approach</span></h2>
      <div class="chart">${burstChart(t.bursts, "offset_hz", "Hz from channel centre", s && !s.none ? s : null)}<div class="muted" style="font-size:12px">${legend}</div></div></section>` : ""}
    ${hasRf ? `<section><h2>RF level per burst</h2><div class="chart">${burstChart(t.bursts, "rf_dbfs", "dBFS (strongest frame)", s && !s.none ? s : null)}</div></section>` : ""}
    ${t.bursts.length ? `<section><h2>Brake-pipe pressure</h2><div class="chart">${burstChart(t.bursts, "pressure", "psi", null)}</div></section>` : ""}
    <section><h2>Passes</h2><div class="empty">${t.pass_ids.map((id) => `<a href="#/raw/eot?pass=${id}">#${id}</a>`).join(" ")}</div></section>`;
}

export async function viewPasses() {
  const passes = await api("api/passes?limit=200");
  $view.innerHTML = `<section><h2>Recent train passes</h2>${passTable(passes)}</section>`;
}

export async function viewUnits() {
  const units = await api("api/units?limit=500");
  $view.innerHTML = `<section><h2>EOT units</h2>${units.length ? `<table><tr><th>Unit</th><th>First seen</th><th>Last seen</th><th>Passes</th><th>Frames</th><th>Last pressure</th></tr>
    ${units.map((u) => `<tr><td><a href="#/eot/${u.unit_addr}">${u.unit_addr}</a></td><td>${time(u.first_ms)}</td><td>${ago(u.last_ms)}</td><td>${u.passes}</td><td>${u.frames}</td><td>${u.last_pressure ?? ""} psi</td></tr>`).join("")}</table>` : `<div class="empty">No units yet.</div>`}</section>`;
}

// ITC tables (plain for now: the train views are being redesigned)
export async function viewLocos() {
  const [{ locos }, { visits }] = await Promise.all([api("api/itc/locos"), api("api/itc/visits?limit=50")]);
  const name = (l) => l ? `${esc(l.railroad.toUpperCase())} ${esc(l.number)}` : "";
  const hand = (v) => v.bases.map((b) => `${esc(b.base_id)} <span class="muted">${clock(b.start_ms)}</span>`).join(" → ");
  $view.innerHTML = `<section><h2>Locomotives (ITC) · ${locos.length}</h2>${locos.length ? `<table><tr><th>Road number</th><th>Radio</th><th>First seen</th><th>Last seen</th><th>Visits</th><th>Sightings</th><th>Source</th></tr>
    ${locos.map((l) => `<tr><td>${name(l)}</td><td>${esc(l.radio_id)}</td><td>${time(l.first_ms)}</td><td>${ago(Math.max(l.last_ms, l.last_sighting_ms || 0))}</td><td>${l.visits}</td><td>${l.sightings}</td><td>${esc(l.source)}</td></tr>`).join("")}</table>` : `<div class="empty">No locomotive heard yet.</div>`}</section>
    <section><h2>Latest visits</h2>${visits.length ? `<table><tr><th>Locomotive</th><th>Radio</th><th>From</th><th>To</th><th>Sightings</th><th>Bases (handover)</th></tr>
    ${visits.map((v) => `<tr><td>${name(v.loco)}</td><td>${esc(v.radio_id)}</td><td>${time(v.start_ms)}</td><td>${clock(v.end_ms)}</td><td>${v.sightings}</td><td>${hand(v)}</td></tr>`).join("")}</table>` : `<div class="empty">No visits yet.</div>`}</section>`;
}

export async function viewWaysides() {
  const { waysides } = await api("api/itc/waysides");
  const dev = (d) => d.device === "switch" ? `SW ${esc(d.state ?? d.bits)}` : `S ${d.code}${d.aspect ? ` <span class="muted">${esc(d.aspect)}?</span>` : ""}`;
  $view.innerHTML = `<section><h2>Waysides (ITC) · ${waysides.length}</h2>${waysides.length ? `<table><tr><th>WIU address</th><th>Name</th><th>Milepost</th><th>Line</th><th>Group</th><th>Layout</th><th>Devices now</th><th>Since</th><th>Last heard</th><th>Changes</th><th>Messages</th></tr>
    ${waysides.map((w) => `<tr><td>${esc(w.wiu)}</td><td>${esc(w.name || "")}</td><td>${w.milepost ?? ""}</td><td>${w.line ?? ""}</td><td>${w.group ?? ""}</td><td>${w.layout ? `${w.layout.switches}+${w.layout.signals} <span class="muted">${esc(w.layout_c || "")}</span>` : esc(w.layout_c || "")}</td><td>${(w.devices || []).map(dev).join(" · ") || esc(w.status || "")}</td><td>${w.since_ms ? time(w.since_ms) : ""}</td><td>${w.last_ms ? ago(w.last_ms) : ""}</td><td>${w.changes}</td><td>${w.messages}</td></tr>`).join("")}</table>
    <p class="muted">Signal names marked ? are inferred (per-railroad code tables); codes without a name are unknown. Layout: switches+signals, confirmed (import file), inferred (detected) or mismatch (a status does not fit the imported layout).</p>` : `<div class="empty">No wayside heard yet.</div>`}</section>`;
}

export async function viewUnit(addr) {
  const u = await api(`api/units/${encodeURIComponent(addr)}`);
  $view.innerHTML = `<section><h2>Unit ${esc(addr)} · ${u.passes.length} passes</h2>${passTable(u.passes, false)}</section>`;
}

export async function viewPass(id) {
  const d = await api(`api/passes/${encodeURIComponent(id)}`);
  const p = d.pass;
  const eotFrames = d.frames.filter((f) => !isHot(f));
  $view.innerHTML = `
    <div class="tiles">
      <div class="tile"><small>Unit</small><b><a href="#/eot/${p.unit_addr}">${p.unit_addr}</a></b></div>
      <div class="tile"><small>Start</small><b style="font-size:16px">${time(p.start_ms)}</b></div>
      <div class="tile"><small>Duration</small><b>${dur(p.end_ms - p.start_ms)}</b></div>
      <div class="tile"><small>Frames</small><b>${p.frames}${p.hot_frames ? ` <span class="tag hot">${p.hot_frames} HOT</span>` : ""}</b></div>
    </div>
    <section><h2>Brake-pipe pressure</h2><div class="chart">${chart(eotFrames)}</div></section>
    <section><h2>Frames</h2><table>${frameHead}${d.frames.slice().reverse().map((f) => frameRow(f)).join("")}</table></section>`;
}

