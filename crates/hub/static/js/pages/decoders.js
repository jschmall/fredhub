// Receivers (#/decoders): each fredd instance and its channels, fredd-itc's receiver, what is
// stored, the probe matches and the field groups the other pages show now (decoders-model.js).
// Redraws on each `decoder` event (at most every 2 s), on a source change and every 10 s;
// reloads /api/itc/stats, /api/stats and the probe frames every 60 s.

import { api, onLive } from "../api.js";
import { errorHtml } from "../fmt.js";
import { sources, config } from "../store.js";
import { pageHtml } from "../decoders-model.js";

let el = null;
let data = null;
let timers = [];
let unsubs = [];
let pending = null;

const onScreen = () => el && el.isConnected && el.dataset.page === "decoders";

function stop() {
  timers.forEach(clearInterval);
  timers = [];
  unsubs.forEach((u) => u());
  unsubs = [];
  clearTimeout(pending);
  pending = null;
}

function draw() {
  if (!onScreen()) return stop();
  if (!data) return;
  const box = el.querySelector("#dec-body");
  const open = new Set([...box.querySelectorAll("details[data-fold][open]")].map((x) => x.dataset.fold));
  data.noPlace = !!config.current && config.current.lat == null;
  box.innerHTML = pageHtml(data, sources, { liveMs: config.current?.source_live_ms || 300_000 });
  box.querySelectorAll("details[data-fold]").forEach((x) => { x.open = open.has(x.dataset.fold); });
}

async function loadSlow() {
  const [itcStats, stats, probes] = await Promise.all([
    api("api/itc/stats?hours=1").catch(() => null),
    api("api/stats").catch(() => null),
    api("api/raw/probe?limit=10").then((r) => r.items).catch(() => []),
  ]);
  Object.assign(data, { itcStats, stats, probes });
}

export async function renderDecoders(page) {
  stop();
  el = page;
  el.dataset.page = "decoders";
  el.innerHTML = `<div id="dec-body"><p class="muted">Please wait…</p></div>`;
  data = { decoders: [], itcStats: null, stats: null, probes: [] };
  try {
    data.decoders = await api("api/decoders");
    await loadSlow();
  } catch (e) {
    if (onScreen()) el.querySelector("#dec-body").innerHTML = `<section class="card">${errorHtml(e)}</section>`;
    return;
  }
  draw();
  const byKey = new Map(data.decoders.map((d) => [d.key, d]));
  unsubs.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind === "decoder") {
      byKey.set(m.key, { key: m.key, received_ms: m.received_ms, stats: m.stats });
      data.decoders = [...byKey.values()];
    } else if (m.kind === "probe") {
      data.probes = [{ ...m.msg, ts_ms: m.ts_ms }, ...data.probes].slice(0, 10);
    } else return;
    pending ||= setTimeout(() => { pending = null; draw(); }, 2000);
  }));
  unsubs.push(sources.subscribe(() => draw()));
  timers.push(setInterval(draw, 10_000));
  timers.push(setInterval(() => (onScreen() ? loadSlow().then(draw, () => {}) : stop()), 60_000));
}
