// ITC network (#/itc): bases, channels, packet rates and the link-type mix over a range, from
// /api/itc/stats (A8). The range lives in the route's query. Reloads every 60 s (every 20 s for
// the last hour); while ITC is not live the last known values stay, greyed (itc-model.js).

import { api } from "../api.js";
import { esc } from "../fmt.js";
import { sources } from "../store.js";
import { setRoute } from "../legacy/common.js";
import { RANGES, rangeOf, view, pageHtml } from "../itc-model.js";

let el = null;
let range = "24h";
let stats = null;
let timer = null;
let unsub = null;
let seq = 0;

const onScreen = () => el && el.isConnected && el.dataset.page === "itc";

function stop() {
  clearInterval(timer);
  timer = null;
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
  el.querySelector("#itc-ranges").innerHTML = RANGES.map((r) => `<button data-range="${r.key}"${r.key === range ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("");
  if (!stats) return;
  el.querySelector("#itc-body").innerHTML = pageHtml(stats, view(sources, stats), { now: Date.now(), range, chartWidth: window.matchMedia("(max-width: 760px)").matches ? 380 : 1000 });
}

function showError(e) {
  if (onScreen()) el.querySelector("#itc-body").innerHTML = `<section class="card"><div class="body err-box">${esc(e?.message || e)}</div></section>`;
}

function every() {
  clearInterval(timer);
  timer = setInterval(() => (onScreen() ? load().then(draw, () => {}) : stop()), range === "1h" ? 20_000 : 60_000);
}

export async function renderItc(page, q = {}) {
  stop();
  el = page;
  el.dataset.page = "itc";
  el.classList.add("itc-page");
  setRoute("itc");
  range = rangeOf(q.range).key;
  stats = null;
  document.getElementById("page-sub").textContent = "220 MHz PTC radio: bases, channels and traffic";
  el.innerHTML = `<div class="top"><div class="right"><span class="seg" id="itc-ranges" role="group" aria-label="Range"></span></div></div>
<div id="itc-body"><p class="muted">Loading…</p></div>`;
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-range]");
    if (!b || b.dataset.range === range) return;
    range = b.dataset.range;
    history.replaceState(null, "", `#/itc${range === "24h" ? "" : `?range=${range}`}`);
    draw();
    load().then(draw, showError);
    every();
  });
  unsub = sources.subscribe(() => (onScreen() ? draw() : stop()));
  draw();
  try {
    await load();
  } catch (e) {
    return showError(e);
  }
  draw();
  every();
}
