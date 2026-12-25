// Page table: what each route shows (docs/technical/web-ui.md, "Pages and navigation"). Old routes
// are redirected by the router; links to a part of a record are looked up here.

import { api } from "./api.js";
import { renderLive } from "./pages/live.js";
import { renderTrains } from "./pages/trains.js";
import { renderTrain } from "./pages/train.js";
import { renderEquipment, renderUnitPage } from "./pages/equipment.js";
import { renderWaysides, renderWaysidePage } from "./pages/waysides.js";
import { renderItc } from "./pages/itc.js";
import { renderDecoders } from "./pages/decoders.js";
import { renderRaw } from "./pages/raw.js";
import { renderWords } from "./pages/words.js";
import { renderCoverage } from "./pages/coverage.js";
import { renderSetup } from "./pages/setup.js";
import { renderPlayback } from "./pages/playback.js";
import { PAGE_WORDS as W, Name } from "./words.js";

const is404 = (e) => e?.status === 404 || /: 404$/.test(e?.message || "");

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

/** title, intro (the line under it) and render(params, query, element) for each page key of the router. */
export const PAGES = {
  live: { title: W.live.name, intro: W.live.intro, render: (p, q, el) => renderLive(el) },
  trains: { title: W.trains.name, intro: W.trains.intro, render: (p, q, el) => renderTrains(el, q) },
  train: { title: W.train.name, render: (p, q, el) => renderTrain(el, p.id, q) },
  "train-lookup": { title: W.train.name, render: (p) => trainLookup(p) },
  equipment: { title: W.equipment.name, intro: W.equipment.intro, render: (p, q, el) => renderEquipment(el, p.tab, q) },
  loco: {
    title: "Locomotive",
    render: (p, q, el) => (p.radio ? renderUnitPage(el, "loco", p.radio) : location.replace("#/equipment/locos")),
  },
  "eot-unit": { title: Name("rear-device"), render: (p, q, el) => renderUnitPage(el, "eot", p.addr) },
  waysides: { title: W.waysides.name, intro: W.waysides.intro, render: (p, q, el) => renderWaysides(el, q) },
  wayside: { title: Name("signal-site"), render: (p, q, el) => (p.wiu ? renderWaysidePage(el, p.wiu) : location.replace("#/waysides")) },
  itc: { title: W.itc.name, intro: W.itc.intro, render: (p, q, el) => renderItc(el, q) },
  decoders: { title: W.decoders.name, intro: W.decoders.intro, render: (p, q, el) => renderDecoders(el) },
  raw: { title: W.raw.name, intro: W.raw.intro, render: (p, q, el) => renderRaw(el, p.kind, q) },
  coverage: { title: W.coverage.name, intro: W.coverage.intro, render: (p, q, el) => renderCoverage(el) },
  setup: { title: W.setup.name, intro: W.setup.intro, render: (p, q, el) => renderSetup(el) },
  playback: { title: W.playback.name, intro: W.playback.intro, render: (p, q, el) => renderPlayback(el, q) },
  words: { title: W.words.name, intro: W.words.intro, render: (p, q, el) => renderWords(el, p.key) },
};
