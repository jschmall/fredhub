// Playback (#/playback): the trains of one line in the last 24 hours again, on a map of its own, with
// play, pause, speed and a time slider. The rules are in playback-model.js; one /api/playback answer
// has the whole range, so the page asks the hub again only for a new line or for the newest data.

import { api } from "../api.js";
import { every } from "../hidden.js";
import { errorHtml, esc, fmtDate, fmtHm, fmtTime, zoneName } from "../fmt.js";
import { onWidth, widthFor } from "../fit.js";
import { signalKey, trainsFor } from "../line-view.js";
import { config } from "../store.js";
import { MARK, SPEEDS, canMap, clampTime, diagramSvg, listHtml, noMapWhy, notes, prepare, speedLabel, step, stripSvg, trainsAt } from "../playback-model.js";
import { playbackMap } from "../playback-map.js";

/** Draws in a second while it plays: enough for a smooth move, and little work. */
const DRAW_MS = 100;
/** PageUp and PageDown on the slider. */
const PAGE_MS = 10 * 60_000;
let stopLast = () => {}; // ends the page before: its map and its clock

export async function renderPlayback(el, query = {}) {
  stopLast();
  let ended = false;
  let map = null, frame = 0, stopSave = () => {}, stopWidth = () => {};
  const end = () => {
    ended = true;
    cancelAnimationFrame(frame);
    stopSave();
    stopWidth();
    map?.remove();
    map = null;
    window.removeEventListener("hashchange", left);
  };
  const left = () => { if (!el.isConnected) end(); };
  stopLast = end;
  window.addEventListener("hashchange", left);

  let speed = SPEEDS.includes(+localStorage.getItem("fredhub-playback-speed")) ? +localStorage.getItem("fredhub-playback-speed") : 60;
  let p, t, playing = false;

  async function load(line, at) {
    let r;
    try {
      r = await api(`api/playback${line ? `?line=${encodeURIComponent(line)}` : ""}`);
    } catch (e) {
      if (e.status !== 404 || !line) throw e;
      r = await api("api/playback"); // an old link to a line that is gone
    }
    if (ended || !el.isConnected) return false;
    p = prepare(r);
    t = clampTime(p, at);
    return true;
  }
  if (!await load(query.line, +query.t || NaN)) return;

  const $ = (s) => el.querySelector(s);
  const when = (ms) => `${fmtDate(ms)}, ${fmtTime(ms)} ${zoneName(ms)}`;
  // the address keeps the line and the time: a reload, or the way back from a train, comes back here
  let kept = null;
  function save() {
    const h = `#/playback?${new URLSearchParams({ ...(p.line ? { line: p.line.key } : {}), t: String(Math.round(t)) })}`;
    if (ended || !el.isConnected || h === kept) return;
    kept = h;
    history.replaceState(history.state, "", h);
  }

  function build() {
    map?.remove();
    map = null;
    const why = noMapWhy(p, config.current);
    const empty = p.data_from_ms == null || p.to <= p.from;
    const pick = p.lines.length > 1
      ? `<label class="pb-line">Rail line <select class="input" data-k="line">${p.lines.map((l) => `<option value="${esc(l.key)}"${l.key === p.line?.key ? " selected" : ""}>${esc(l.label)}</option>`).join("")}</select></label>`
      : p.line ? `<span class="pb-line">${esc(p.line.label)}</span>` : "";
    el.innerHTML = `<div class="stack pb">
      <section class="card pb-ctl" aria-label="Playback controls">
        <div class="pb-row"><button type="button" class="btn pb-play" data-k="play"${empty ? " disabled" : ""}></button>
          <span class="seg" role="group" aria-label="Speed">${SPEEDS.map((s) => `<button type="button" data-speed="${s}">${speedLabel(s)}</button>`).join("")}</span>
          <b class="pb-time" data-k="time"></b><span class="pb-side">${pick}<button type="button" class="btn" data-k="new">Get the newest data</button></span></div>
        <div class="pb-bar"><input type="range" data-k="slider" min="${p.from}" max="${p.to}" step="60000" aria-label="Time"${empty ? " disabled" : ""}>${stripSvg(p)}
          <div class="pb-ends"><span>${empty ? "" : esc(`${fmtDate(p.from)}, ${fmtHm(p.from)}`)}</span><span>${empty ? "" : esc(`${fmtDate(p.to)}, ${fmtHm(p.to)}`)}</span></div></div>
      </section>
      <div class="pb-grid${why ? " nomap" : ""}">
        ${why ? "" : `<section class="card pb-mapcard"><div class="pb-map" data-k="map" role="region" aria-label="Map. The list has the same trains."></div>
          <div class="body small muted">${signalKey()}<p>Upper half of a signal site: for ${esc(trainsFor(p.line, "rising"))}. Lower half: for ${esc(trainsFor(p.line, "falling"))}. The meanings are estimates.</p></div></section>`}
        <section class="card pb-list"><h2>Trains at this time</h2><div class="body" data-k="list"></div></section>
      </div>
      <section class="card pb-diagram" data-k="dcard" hidden><h2>Track diagram</h2><div class="body scroll" data-k="diagram"></div></section>
      <section class="card"><h2>About this page</h2><div class="body small">
        ${why ? `<p>${esc(why)}</p>` : ""}${empty ? "<p>fredhub has no data for this time yet.</p>" : ""}
        <p>${MARK.sure} A signal changed when the front of the train passed it. ${MARK.est} The train was between two signal sites. fredhub assumes a constant speed, but the train possibly stopped there.</p>
        <p>fredhub shows no place before the first signal site or after the last one. The rear shows only while signal changes give it.</p>
        ${notes(p, { fmt: when }).map((n) => `<p>${esc(n)}</p>`).join("")}</div></section></div>`;
    if (!why && canMap(p)) map = playbackMap($('[data-k="map"]'), p);
    showSpeed();
    showPlay();
    draw();
  }

  const showSpeed = () => el.querySelectorAll("[data-speed]").forEach((b) => {
    b.classList.toggle("on", +b.dataset.speed === speed);
    b.setAttribute("aria-pressed", String(+b.dataset.speed === speed));
  });
  const showPlay = () => { $('[data-k="play"]').textContent = playing ? "Pause" : "Play"; };

  /** New HTML only when it changed, and the keyboard focus stays on the same link. */
  function put(box, html) {
    if (box.pbHtml === html) return;
    const href = box.contains(document.activeElement) ? document.activeElement.getAttribute("href") : null;
    box.pbHtml = html;
    box.innerHTML = html;
    if (href) [...box.querySelectorAll("a")].find((a) => a.getAttribute("href") === href)?.focus();
  }

  let width = 0; // of the track diagram; 0: measure again
  function draw() {
    const now = trainsAt(p, t);
    $('[data-k="time"]').textContent = p.data_from_ms == null ? "" : when(t);
    const slider = $('[data-k="slider"]');
    slider.value = t;
    slider.setAttribute("aria-valuetext", when(t));
    map?.draw(p, now, t);
    put($('[data-k="list"]'), listHtml(p, now, t, { mapped: map?.fits }));
    const card = $('[data-k="dcard"]');
    if (!width) { card.hidden = false; width = widthFor($('[data-k="diagram"]'), { min: 540 }); }
    const svg = diagramSvg(p, now, t, width);
    card.hidden = !svg;
    put($('[data-k="diagram"]'), svg);
  }

  let before = 0, drawn = 0;
  function tick(ms) {
    if (!playing) return;
    if (!el.isConnected) { end(); return; }
    if (ms - drawn >= DRAW_MS) {
      t = step(p, t, ms - before, speed);
      before = drawn = ms;
      draw();
      if (t >= p.to) { play(false); return; }
    }
    frame = requestAnimationFrame(tick);
  }
  function play(on) {
    if (on && t >= p.to) t = p.from; // at the end: from the start again
    playing = on;
    cancelAnimationFrame(frame);
    showPlay();
    if (on) { before = drawn = performance.now(); frame = requestAnimationFrame(tick); } else save();
  }
  const seek = (to) => { t = clampTime(p, to); draw(); };

  async function reload(line) {
    play(false);
    try {
      if (await load(line, t)) { build(); save(); }
    } catch (e) {
      if (!ended && el.isConnected) put($('[data-k="list"]'), errorHtml(e));
    }
  }

  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    if (b.dataset.speed) {
      speed = +b.dataset.speed;
      localStorage.setItem("fredhub-playback-speed", String(speed));
      showSpeed();
    } else if (b.dataset.k === "play") play(!playing);
    else if (b.dataset.k === "new") reload(p.line?.key);
  });
  el.addEventListener("input", (e) => { if (e.target.dataset.k === "slider") seek(+e.target.value); });
  el.addEventListener("change", (e) => {
    if (e.target.dataset.k === "slider") save();
    if (e.target.dataset.k === "line") reload(e.target.value);
  });
  el.addEventListener("keydown", (e) => {
    const d = { PageUp: 1, PageDown: -1 }[e.key];
    if (!d || e.target.dataset?.k !== "slider") return;
    e.preventDefault();
    seek(t + d * PAGE_MS);
    save();
  });
  stopSave = every(() => { if (playing) save(); }, 5_000);
  stopWidth = onWidth(() => { width = 0; draw(); });
  build();
}
