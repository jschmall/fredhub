// Page table: what each route shows (docs/technical/web-ui.md, "Pages and navigation"). Old routes
// are redirected by the router; links to a part of a record are looked up here.

import { api } from "./api.js";
import { PAGE_WORDS as W, Name } from "./words.js";

const is404 = (e) => e?.status === 404 || /: 404$/.test(e?.message || "");

/**
 * The code of a page loads when somebody opens the page. If that fails and the hub answers, the file is of
 * another version (or the browser remembers the failure): then the whole page loads again.
 */
async function code(load) {
  try { return await load(); } catch (e) {
    const there = await api("api/config").catch(() => null);
    if (there && globalThis.fredhubReload?.("file missing")) return new Promise(() => {});
    throw e;
  }
}

/** `load` gets the code; `draw(module, params, query, element)` draws, unless another page opened in between. */
const page = (load, draw) => ({
  load,
  async render(p, q, el) {
    const m = await code(load);
    if (el.isConnected) await draw(m, p, q, el);
  },
});
const equipment = () => import("./pages/equipment.js");
const waysides = () => import("./pages/waysides.js");

/** Old link to a part of a record: go to the record holding it, else to `fallback`. */
async function trainLookup(p) {
  const q = new URLSearchParams();
  if (p.part) q.set("part", p.part);
  if (p.t) q.set("t", p.t);
  let hit = null;
  try { hit = await api(`api/trains/lookup?${q}`); } catch (e) { if (!is404(e)) throw e; }
  if (hit?.id != null) return location.replace(`#/train/${hit.id}`);
  return location.replace(p.fallback);
}

/** title, intro (the line under it) and render(params, query, element) for each page key of the router. `load` gets the code early. */
export const PAGES = {
  live: { title: W.live.name, intro: W.live.intro, ...page(() => import("./pages/live.js"), (m, p, q, el) => m.renderLive(el)) },
  trains: { title: W.trains.name, intro: W.trains.intro, ...page(() => import("./pages/trains.js"), (m, p, q, el) => m.renderTrains(el, q)) },
  train: { title: W.train.name, ...page(() => import("./pages/train.js"), (m, p, q, el) => m.renderTrain(el, p.id, q)) },
  "train-lookup": { title: W.train.name, render: (p) => trainLookup(p) },
  equipment: { title: W.equipment.name, intro: W.equipment.intro, ...page(equipment, (m, p, q, el) => m.renderEquipment(el, p.tab, q)) },
  loco: {
    title: "Locomotive",
    ...page(equipment, (m, p, q, el) => (p.radio ? m.renderUnitPage(el, "loco", p.radio) : location.replace("#/equipment/locos"))),
  },
  "eot-unit": { title: Name("rear-device"), ...page(equipment, (m, p, q, el) => m.renderUnitPage(el, "eot", p.addr)) },
  waysides: { title: W.waysides.name, intro: W.waysides.intro, ...page(waysides, (m, p, q, el) => m.renderWaysides(el, q)) },
  wayside: { title: Name("signal-site"), ...page(waysides, (m, p, q, el) => (p.wiu ? m.renderWaysidePage(el, p.wiu) : location.replace("#/waysides"))) },
  itc: { title: W.itc.name, intro: W.itc.intro, ...page(() => import("./pages/itc.js"), (m, p, q, el) => m.renderItc(el, q)) },
  decoders: { title: W.decoders.name, intro: W.decoders.intro, ...page(() => import("./pages/decoders.js"), (m, p, q, el) => m.renderDecoders(el)) },
  raw: { title: W.raw.name, intro: W.raw.intro, ...page(() => import("./pages/raw.js"), (m, p, q, el) => m.renderRaw(el, p.kind, q)) },
  coverage: { title: W.coverage.name, intro: W.coverage.intro, ...page(() => import("./pages/coverage.js"), (m, p, q, el) => m.renderCoverage(el)) },
  setup: { title: W.setup.name, intro: W.setup.intro, ...page(() => import("./pages/setup.js"), (m, p, q, el) => m.renderSetup(el)) },
  playback: { title: W.playback.name, intro: W.playback.intro, ...page(() => import("./pages/playback.js"), (m, p, q, el) => m.renderPlayback(el, q)) },
  words: { title: W.words.name, intro: W.words.intro, ...page(() => import("./pages/words.js"), (m, p, q, el) => m.renderWords(el, p.key)) },
};
