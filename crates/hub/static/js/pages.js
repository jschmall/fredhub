// Page table: what each route shows (docs/ui-design.md, "Pages and navigation"). Old routes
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

/** title and render(params, query, element) for each page key of the router. */
export const PAGES = {
  live: { title: "Live", render: (p, q, el) => renderLive(el) },
  trains: { title: "Trains", render: (p, q, el) => renderTrains(el, q) },
  train: { title: "Train", render: (p, q, el) => renderTrain(el, p.id, q) },
  "train-lookup": { title: "Train", render: (p) => trainLookup(p) },
  equipment: { title: "Equipment", render: (p, q, el) => renderEquipment(el, p.tab, q) },
  loco: {
    title: "Locomotive",
    render: (p, q, el) => (p.radio ? renderUnitPage(el, "loco", p.radio) : location.replace("#/equipment/locos")),
  },
  "eot-unit": { title: "EOT unit", render: (p, q, el) => renderUnitPage(el, "eot", p.addr) },
  waysides: { title: "Waysides", render: (p, q, el) => renderWaysides(el, q) },
  wayside: { title: "Wayside", render: (p, q, el) => (p.wiu ? renderWaysidePage(el, p.wiu) : location.replace("#/waysides")) },
  itc: { title: "ITC network", render: (p, q, el) => renderItc(el, q) },
  decoders: { title: "Decoders", render: (p, q, el) => renderDecoders(el) },
  raw: { title: "Raw data", render: (p, q, el) => renderRaw(el, p.kind, q) },
};
