// Train-control radio (#/itc): radio towers, channels, message rates and types over a range, from
// /api/itc/stats (A8). The range lives in the route's query. Reloads every 60 s (every 20 s for
// the last hour); while ITC is not live the last known values stay, in gray (itc-model.js).

import { api } from "../api.js";
import { every, whenShown } from "../hidden.js";
import { onWidth, widthFor } from "../fit.js";
import { esc, errorHtml } from "../fmt.js";
import { sources, config } from "../store.js";
import { emptyHtml, receiverReason } from "../empty.js";
import { emptyFacts } from "../empty-data.js";
import { RANGES, rangeOf, view, pageHtml } from "../itc-model.js";

let el = null;
let range = "24h";
let stats = null;
let stopTimer = null;
let unsub = null;
let seq = 0;
const open = new Set(); // towers with open details

const onScreen = () => el && el.isConnected && el.dataset.page === "itc";

function stop() {
  stopTimer?.();
  stopTimer = null;
  if (unsub) unsub();
  unsub = null;
}

async function load() {
  const n = ++seq;
  const s = await api(`api/itc/stats?hours=${rangeOf(range).hours}`);
  if (n === seq) stats = s;
}

function draw() {
  if (!onScreen()) return stop();
  if (whenShown(draw)) return;
  el.querySelector("#itc-ranges").innerHTML = RANGES.map((r) => `<button data-range="${r.key}"${r.key === range ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("");
  if (!stats) return;
  // no message in the range: the reason first (the tables below only say that they are empty)
  const none = stats.packets === 0
    ? `<section class="card itc-none">${emptyHtml("fredhub heard no train-control messages in this time.", [receiverReason(sources, "itc", emptyFacts(() => draw()))])}</section>` : "";
  el.querySelector("#itc-body").innerHTML = none + pageHtml(stats, view(sources, stats), { now: Date.now(), range, open, gapMs: config.current?.itc_visit_gap_ms, chartWidth: widthFor(el, { min: 280, pad: 30 }) });
}

function showError(e) {
  if (onScreen()) el.querySelector("#itc-body").innerHTML = `<section class="card">${errorHtml(e)}</section>`;
}

function follow() {
  stopTimer?.();
  stopTimer = every(() => (onScreen() ? load().then(draw, () => {}) : stop()), range === "1h" ? 20_000 : 60_000);
}

export async function renderItc(page, q = {}) {
  stop();
  el = page;
  el.dataset.page = "itc";
  el.classList.add("itc-page");
  range = rangeOf(q.range).key;
  stats = null;
  el.innerHTML = `<div class="top"><div class="right"><span class="seg" id="itc-ranges" role="group" aria-label="Time"></span></div></div>
<div id="itc-body"><p class="muted">Please wait…</p></div>`;
  el.addEventListener("click", (e) => {
    const tower = e.target.closest("tr[data-base]")?.dataset.base;
    if (tower) {
      open[open.has(tower) ? "delete" : "add"](tower);
      draw();
      return el.querySelector(`tr[data-base="${CSS.escape(tower)}"] button`)?.focus();
    }
    const b = e.target.closest("button[data-range]");
    if (!b || b.dataset.range === range) return;
    range = b.dataset.range;
    history.replaceState(null, "", `#/itc${range === "24h" ? "" : `?range=${range}`}`);
    draw();
    load().then(draw, showError);
    follow();
  });
  const offs = [sources.subscribe(() => (onScreen() ? draw() : stop())), onWidth(draw)];
  unsub = () => offs.forEach((f) => f());
  draw();
  try {
    await load();
  } catch (e) {
    return showError(e);
  }
  if (!page.isConnected) return; // another page is open now
  draw();
  follow();
}
