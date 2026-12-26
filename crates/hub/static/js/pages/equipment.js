// Equipment (#/equipment/{locos|eot|dpu}, #/loco/{radio}, #/eot/{addr}): every unit the site has
// heard and its history (docs/technical/web-ui.md, "Equipment"). The list and the selected unit's detail
// side by side on a desktop (`?radio=` / `?unit=` in the route); on a phone a row opens the
// unit's own page. Filters live in the route's query, changed in place (history.replaceState).
// A `loco` message on the live socket reloads the locomotives, at most every 10 s.

import { api, onLive, onReconnect } from "../api.js";
import { reloader, whenShown } from "../hidden.js";
import { esc, LEGEND, errorHtml } from "../fmt.js";
import { sources } from "../store.js";
import { whyOff } from "../sources.js";
import { emptyList, locoReason, receiverReason } from "../empty.js";
import { emptyFacts } from "../empty-data.js";
import {
  view, locoRows, filterLocos, railroads, filterUnits, locoTableHtml, unitTableHtml, tabsHtml,
  locoDetailHtml, unitDetailHtml, LOCO_FILTERS, UNIT_FILTERS, DPU_NOTE,
} from "../equipment-model.js";

let el = null;
let st = null; // { tab, q, f, rr, radio, unit }
let locos = null; // /api/itc/locos
let units = null; // /api/units
let failed = {}; // { locos, units }: the error of a list that did not load
let detail = null; // the selected unit's detail
let unsub = [];
let typing = null;
let seq = 0;

const narrow = () => window.matchMedia("(max-width: 1000px)").matches;
const onScreen = () => el && el.isConnected && el.dataset.page === "equipment";

const reload = reloader(() => { if (onScreen()) loadList().then(loadDetail).then(draw, () => {}); });

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  reload.stop();
  clearTimeout(typing);
  typing = null;
}

function queryOf(s) {
  const q = new URLSearchParams();
  if (s.q) q.set("q", s.q);
  if (s.f && s.f !== "24h") q.set("f", s.f);
  if (s.rr) q.set("rr", s.rr);
  if (s.tab === "locos" && s.radio) q.set("radio", s.radio);
  if (s.tab === "eot" && s.unit) q.set("unit", s.unit);
  return q.toString();
}

function setState(next, { reload = false } = {}) {
  if (!onScreen()) return; // (a search text that was still being typed)
  const sel = next.radio !== st?.radio || next.unit !== st?.unit;
  st = next;
  const q = queryOf(st);
  history.replaceState(null, "", `#/equipment/${st.tab}${q ? `?${q}` : ""}`);
  (reload ? loadList() : Promise.resolve()).then(() => (sel ? loadDetail() : null)).then(draw, showError);
}

async function loadList() {
  const n = ++seq;
  const err = {};
  const [l, u] = await Promise.all([
    api("api/itc/locos").catch((e) => { err.locos = e; return { locos: [], without_number: [] }; }),
    api("api/units?limit=1000").catch((e) => { err.units = e; return []; }),
  ]);
  if (n !== seq) return;
  failed = err;
  locos = l;
  units = u;
}

async function loadDetail() {
  detail = null;
  const { tab, radio, unit } = st;
  const path = tab === "locos" && radio ? `api/itc/locos/${encodeURIComponent(radio)}` : tab === "eot" && unit ? `api/units/${encodeURIComponent(unit)}` : null;
  if (!path) return;
  const d = await api(path).catch(() => null);
  if (st.tab === tab && st.radio === radio && st.unit === unit) detail = d;
}

function showError(e) {
  if (!onScreen()) return;
  el.querySelector("#eq-list").innerHTML = errorHtml(e);
}

function filtersHtml(rows) {
  const fl = st.tab === "locos" ? LOCO_FILTERS : UNIT_FILTERS;
  const chips = fl.map((f) => `<button class="chip${(st.f || "24h") === f.key ? " on" : ""}" data-f="${f.key}">${esc(f.label)}</button>`).join("");
  const rr = st.tab === "locos"
    ? `<select class="input" id="eq-rr" aria-label="Railroad"><option value="">All railroads</option>${railroads(rows).map((r) => `<option value="${esc(r)}"${st.rr === r ? " selected" : ""}>${esc(r.toUpperCase())}</option>`).join("")}</select>`
    : "";
  const ph = st.tab === "locos" ? "Locomotive number or radio ID" : "Rear device number";
  return `<input class="input" id="eq-q" type="search" placeholder="${ph}" value="${esc(st.q)}" aria-label="Search">${chips}${rr}`;
}

/** An empty list: it did not load, the filters hide all of it, or the receiver gives the reason. */
function noneHtml(why, { failed: e, heard, ...o }) {
  if (e) return errorHtml(e);
  return emptyList({ ...o, reasons: heard ? [] : [why(sources, emptyFacts(() => draw()))] });
}

function draw() {
  if (!onScreen() || !locos || !units || whenShown(draw)) return;
  const v = view(sources, { units });
  const now = Date.now();
  const all = locoRows(locos);
  const counts = { locos: all.length, eot: units.length };
  el.querySelector("#eq-tabs").innerHTML = tabsHtml(v, st.tab, counts);
  const side = el.querySelector("#eq-detail");
  if (st.tab === "dpu") {
    el.querySelector("#eq-filters").innerHTML = "";
    el.querySelector("#eq-filters").hidden = true;
    el.querySelector("#eq-list").innerHTML = `<div class="body">${DPU_NOTE.map((p) => `<p>${esc(p)}</p>`).join("")}<p><a href="#/trains?class=dpu_only&range=7d">Remote locomotives without a train →</a> · <a href="#/raw/dpu">Messages →</a></p></div>`;
    side.innerHTML = "";
    side.hidden = true;
    return;
  }
  el.querySelector("#eq-filters").hidden = false;
  if (!el.querySelector("#eq-q")) el.querySelector("#eq-filters").innerHTML = filtersHtml(all);
  else {
    // keep the search box (and its focus): redraw the chips only
    const box = el.querySelector("#eq-filters");
    const q = box.querySelector("#eq-q");
    box.innerHTML = filtersHtml(all);
    const nq = box.querySelector("#eq-q");
    nq.replaceWith(q);
  }
  if (st.tab === "locos") {
    const rows = filterLocos(all, st, now);
    el.querySelector("#eq-list").innerHTML = rows.length ? locoTableHtml(rows, v, st.radio, now)
      : noneHtml(locoReason, { failed: failed.locos, total: all.length, heard: all.some((r) => r.heard_ms), one: "locomotive", none: "fredhub has heard no locomotive." });
    side.innerHTML = detail?.radio_id ? locoDetailHtml(detail, v, { now }) : `<section class="card"><div class="body"><p class="muted">Select a locomotive to see its trains.</p></div></section>`;
  } else {
    const rows = filterUnits(units, st, now);
    el.querySelector("#eq-list").innerHTML = rows.length ? unitTableHtml(rows, v, st.unit, now)
      : noneHtml((s, facts) => receiverReason(s, "eot", facts), { failed: failed.units, total: units.length, heard: units.length > 0, one: "rear device", none: "fredhub has heard no rear device." });
    const u = units.find((x) => String(x.unit_addr) === String(st.unit));
    side.innerHTML = detail ? unitDetailHtml(u, detail, v, { now }) : `<section class="card"><div class="body"><p class="muted">Select a rear device to see its trains.</p></div></section>`;
  }
  side.hidden = narrow() && !detail;
  el.querySelector("#eq-hidden").innerHTML = v.hidden.includes("hot") && st.tab === "eot"
    ? `Not shown: front device messages. ${whyOff(sources.get(), ["hot"])} <a href="#/decoders">See Receivers →</a>`
    : "";
}

function bind() {
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-f]");
    if (b) return setState({ ...st, f: b.dataset.f });
    const row = e.target.closest("tr.row");
    if (!row || e.target.closest("a")) return;
    if (row.dataset.radio) {
      if (narrow()) { location.hash = `#/loco/${encodeURIComponent(row.dataset.radio)}`; return; }
      return setState({ ...st, radio: row.dataset.radio });
    }
    if (row.dataset.unit) {
      if (narrow()) { location.hash = `#/eot/${encodeURIComponent(row.dataset.unit)}`; return; }
      return setState({ ...st, unit: row.dataset.unit });
    }
  });
  el.addEventListener("input", (e) => {
    if (e.target.id !== "eq-q") return;
    clearTimeout(typing);
    typing = setTimeout(() => setState({ ...st, q: e.target.value.trim() }), 250);
  });
  el.addEventListener("change", (e) => {
    if (e.target.id === "eq-rr") setState({ ...st, rr: e.target.value });
  });
}

export async function renderEquipment(page, tab, q = {}) {
  stop();
  el = page;
  el.dataset.page = "equipment";
  st = { tab: ["locos", "eot", "dpu"].includes(tab) ? tab : "locos", q: q.q || "", f: q.f || "24h", rr: q.rr || "", radio: q.radio || null, unit: q.unit || null };
  el.innerHTML = `<div class="split">
    <section class="card"><div id="eq-tabs"></div><div class="filters" id="eq-filters"></div>
      <div id="eq-list"><div class="body"><p class="muted">Please wait…</p></div></div></section>
    <div id="eq-detail"></div>
  </div>
  <p class="trains-hidden muted" id="eq-hidden"></p>
  <div style="margin-top:12px">${LEGEND}</div>`;
  bind();
  await loadList();
  await loadDetail();
  if (!page.isConnected) return; // another page is open now
  draw();
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind === "loco" || m.kind === "train") reload.soon(10_000);
  }));
  unsub.push(onReconnect(reload.now));
}

/** A unit's own page (#/loco/{radio}, #/eot/{addr}): the detail alone, for a phone or a link. */
export async function renderUnitPage(page, kind, id) {
  stop();
  el = null;
  page.dataset.page = kind === "loco" ? "loco" : "eot-unit";
  const v0 = () => view(sources, { units: [] });
  if (kind === "loco") {
    let d;
    try {
      d = await api(`api/itc/locos/${encodeURIComponent(id)}`);
    } catch (e) {
      if (!page.isConnected) return; // another page is open now
      if (!(e?.status === 404 || /: 404$/.test(e?.message || ""))) throw e;
      page.innerHTML = `<section class="card"><div class="body"><p>fredhub does not know a locomotive with radio ID <span class="mono">${esc(id)}</span>. fredhub deletes old data after some time.</p><p><a href="#/equipment/locos">← Locomotives</a></p></div></section>`;
      return;
    }
    if (!page.isConnected) return; // another page is open now
    const draw1 = () => { if (!page.isConnected || page.dataset.page !== "loco") return stop(); if (whenShown(draw1)) return; page.innerHTML = locoDetailHtml(d, v0(), { page: true }); };
    draw1();
    unsub.push(sources.subscribe(draw1));
    return;
  }
  const [d, us] = await Promise.all([api(`api/units/${encodeURIComponent(id)}`), api("api/units?limit=1000").catch(() => [])]);
  if (!page.isConnected) return; // another page is open now
  const u = us.find((x) => String(x.unit_addr) === String(id));
  const draw1 = () => { if (!page.isConnected || page.dataset.page !== "eot-unit") return stop(); if (whenShown(draw1)) return; page.innerHTML = unitDetailHtml(u, d, view(sources, { units: u ? [u] : [] }), { page: true }); };
  draw1();
  unsub.push(sources.subscribe(draw1));
}
