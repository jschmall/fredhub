// Page table: what each route shows. Until a page's redesign lands (build plan in
// docs/ui-design.md), its route renders the page from before 0.12.0 inside the new shell.

import { api } from "./api.js";
import { esc } from "./fmt.js";
import { setRoute } from "./legacy/common.js";
import { viewDecodes } from "./legacy/decodes.js";
import { viewDecoders } from "./legacy/decoders.js";
import { viewDpu, viewDpuTrain, resetDpuAll } from "./legacy/dpu.js";
import { viewTrains, viewRecord, viewTrain, viewPasses, viewUnits, viewLocos, viewWaysides, viewUnit, viewPass } from "./legacy/trains.js";
import { renderLive } from "./pages/live.js";
import { renderTrains } from "./pages/trains.js";
import { renderTrain } from "./pages/train.js";
import { renderEquipment, renderUnitPage } from "./pages/equipment.js";
import { renderWaysides, renderWaysidePage } from "./pages/waysides.js";

/** A card for a page that is not built yet. */
export const placeholder = (title, ...lines) =>
  `<section class="card placeholder"><h2>${esc(title)}</h2><div class="body">${lines.map((l) => `<p>${l}</p>`).join("")}</div></section>`;

const is404 = (e) => e?.status === 404 || /: 404$/.test(e?.message || "");

/** Old link to a part of a record: go to the record holding it, else to `fallback`, else the old page. */
async function trainLookup(p, el) {
  const q = new URLSearchParams();
  if (p.part) q.set("part", p.part);
  if (p.t) q.set("t", p.t);
  let hit = null;
  try { hit = await api(`api/trains/lookup?${q}`); } catch (e) { if (!is404(e)) throw e; }
  if (hit?.id != null) return location.replace(`#/train/${hit.id}`);
  if (p.fallback) return location.replace(p.fallback);
  el.classList.add("legacy");
  setRoute("train");
  return viewTrain(p.unit, p.start);
}

/** The Train page; the page from before 0.16.0 at `?view=old` until Session 15 (an id that went away: looked up). */
async function train(p, q, el) {
  if (q.view !== "old") return renderTrain(el, p.id, q);
  el.classList.add("legacy");
  try {
    await viewRecord(p.id);
  } catch (e) {
    if (!is404(e)) throw e;
    const l = new URLSearchParams({ id: p.id });
    if (q.t) l.set("t", q.t);
    const hit = await api(`api/trains/lookup?${l}`).catch(() => null);
    if (hit?.id != null && String(hit.id) !== String(p.id)) return location.replace(`#/train/${hit.id}?view=old&t=${hit.anchor_ms}`);
    throw e;
  }
}

const legacy = (name, f) => (p, q, el) => { el.classList.add("legacy"); setRoute(name, p.arg ?? ""); return f(p, q, el); };

/** title, subtitle and render(params, query, element) for each page key of the router. */
export const PAGES = {
  live: { title: "Live", render: (p, q, el) => renderLive(el) },
  trains: {
    title: "Trains",
    // the pages before 0.15.0 stay until Session 15: DPU trains, and the old list (?view=old)
    render: (p, q, el) => q.kind === "dpu"
      ? legacy("dpu", () => viewDpu())(p, q, el)
      : q.view === "old" ? legacy("trains", () => viewTrains())(p, q, el) : renderTrains(el, q),
  },
  train: { title: "Train", render: (p, q, el) => train(p, q, el) },
  "train-lookup": { title: "Train", render: (p, q, el) => trainLookup(p, el) },
  equipment: {
    title: "Equipment",
    // the pages before 0.17.0 stay at ?view=old until Session 15
    render: (p, q, el) => {
      if (q.view !== "old") return renderEquipment(el, p.tab, q);
      if (p.tab === "eot") return legacy("units", () => viewUnits())(p, q, el);
      return legacy("locos", () => viewLocos())(p, q, el);
    },
  },
  loco: {
    title: "Locomotive",
    render: (p, q, el) => (p.radio ? renderUnitPage(el, "loco", p.radio) : location.replace("#/equipment/locos")),
  },
  "eot-unit": {
    title: "EOT unit",
    render: (p, q, el) => (q.view === "old" ? legacy("unit", () => viewUnit(p.addr))(p, q, el) : renderUnitPage(el, "eot", p.addr)),
  },
  waysides: {
    title: "Waysides",
    // the page before 0.18.0 stays at ?view=old until Session 15
    render: (p, q, el) => (q.view === "old" ? legacy("waysides", () => viewWaysides())(p, q, el) : renderWaysides(el, q)),
  },
  wayside: { title: "Wayside", render: (p, q, el) => (p.wiu ? renderWaysidePage(el, p.wiu) : location.replace("#/waysides")) },
  itc: {
    title: "ITC network",
    render: async (p, q, el) => {
      el.innerHTML = placeholder("ITC network",
        "Bases, channels and packet rates by link type come with the ITC network page.",
        `Until then the bases are on the <a href="#/">Live</a> map, and the receiver on <a href="#/decoders">Decoders</a>.`);
    },
  },
  decoders: { title: "Decoders", render: (p, q, el) => legacy("decoders", () => viewDecoders())(p, q, el) },
  raw: {
    title: "Raw data",
    render: (p, q, el) => {
      if (p.kind === "eot" && q.pass) return legacy("pass", () => viewPass(q.pass))(p, q, el);
      if (p.kind === "eot" && q.by === "pass") return legacy("passes", () => viewPasses())(p, q, el);
      if (p.kind === "eot" || p.kind === "hot") return legacy(p.kind, () => viewDecodes(p.kind))(p, q, el);
      if (p.kind === "dpu") {
        resetDpuAll();
        return q.train
          ? legacy("dpu", () => viewDpuTrain(q.train))({ arg: q.train }, q, el)
          : legacy("dpu", () => viewDpu())(p, q, el);
      }
      if (p.kind === "probe") {
        el.innerHTML = placeholder("Probe channels", `The probe channels are on <a href="#/decoders">Decoders</a> until the Raw data page lands.`);
        return;
      }
      el.innerHTML = placeholder("ITC packets", "The live packet tail comes with the Raw data page.",
        `The decoded ITC model is on <a href="#/waysides">Waysides</a> and <a href="#/equipment/locos">Equipment</a>.`);
    },
  },
};
