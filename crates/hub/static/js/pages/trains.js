// Trains (#/trains): every train passage and every other record of the train model, newest
// first by the time at the station (docs/ui-design.md, "Trains"). Data: /api/trains with the
// 0.15.0 parameters (since, sort, class, q, dir, paging; CSV export) and /api/trains/active for
// the "now" / "soon" badges (its `hidden` is not used here: the list shows every record).
// Filters live in the route's query, changed in place (history.replaceState) so typing in the
// search keeps its focus. A `train` message on the live socket reloads the list, at most every 5 s.

import { api, onLive } from "../api.js";
import { esc, LEGEND, fmtDateTime } from "../fmt.js";
import { sources, config } from "../store.js";
import { setRoute } from "../legacy/common.js";
import {
  CLASSES, RANGES, activeStates, columns, tableHtml, stateFromQuery, queryOf, apiParams, chipsHtml, footerText, pagerHtml,
} from "../trains-model.js";
import { NAMES } from "../sources.js";

let el = null;
let st = null; // page state (filters)
let resp = null; // last /api/trains response
let active = new Map();
let unsub = [];
let reloadTimer = null;
let typing = null;
let seq = 0;

const onScreen = () => el && el.isConnected && el.dataset.page === "trains";

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  clearTimeout(reloadTimer);
  clearTimeout(typing);
  reloadTimer = typing = null;
}

/** datetime-local value of a time in the browser's zone (the inputs' own zone). */
const localInput = (ms) => {
  if (ms == null) return "";
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 16);
};

function setState(next, { reload = true } = {}) {
  st = next;
  const q = queryOf(st);
  history.replaceState(null, "", `#/trains${q ? `?${q}` : ""}`);
  if (reload) load().then(draw, showError);
}

async function load() {
  const n = ++seq;
  const [r, a] = await Promise.all([
    api(`api/trains?${apiParams(st)}`),
    api("api/trains/active").catch(() => ({ trains: [] })),
  ]);
  if (n !== seq) return;
  resp = r;
  active = activeStates(a);
}

function showError(e) {
  if (!onScreen()) return;
  el.querySelector("#tr-table").innerHTML = `<div class="body err-box">${esc(e?.message || e)}</div>`;
}

function drawTop() {
  const seg = RANGES.map((r) => `<button data-range="${r.key}"${st.range === r.key ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("")
    + `<button data-range="custom"${st.range === "custom" ? ` class="on"` : ""}>Range…</button>`;
  const custom = st.range === "custom"
    ? `<span class="trains-range"><label>From <input type="datetime-local" id="tr-since" value="${localInput(st.since ?? Date.now() - 86_400_000)}"></label>`
      + `<label>to <input type="datetime-local" id="tr-until" value="${localInput(st.until)}"></label></span>`
    : "";
  const sort = `<span class="seg" title="Order"><button data-sort="anchor"${st.sort === "anchor" ? ` class="on"` : ""}>At station</button><button data-sort="end"${st.sort === "end" ? ` class="on"` : ""}>Last heard</button></span>`;
  document.getElementById("page-right").innerHTML = `${custom}<span class="seg">${seg}</span>${sort}<a class="btn" id="tr-csv" download="fredhub-trains.csv" href="api/trains?${apiParams(st, Date.now(), { csv: true })}">CSV</a>`;
}

function draw() {
  if (!onScreen() || !resp) return;
  drawTop();
  const src = sources;
  const rows = resp.trains || [];
  el.querySelector("#tr-chips").innerHTML = chipsHtml(st, resp.counts || {}, src);
  const dirs = ["", "falling", "rising"];
  const names = dirNames();
  el.querySelector("#tr-dir").innerHTML = dirs
    .map((d) => {
      const label = d === "" ? "Both ways" : d === "rising" ? `▶ ${cap(names.rising)}` : `◀ ${cap(names.falling)}`;
      const v = d === "" ? "" : names[d];
      return `<button data-dir="${esc(v)}"${(st.dir || "") === v ? ` class="on"` : ""}>${esc(label)}</button>`;
    })
    .join("");
  el.querySelector("#tr-dir").hidden = !src.isLive("itc") && !rows.some((r) => r.direction);
  el.querySelector("#tr-table").innerHTML = rows.length
    ? tableHtml(rows, src, active)
    : `<div class="body"><p class="muted">No records ${st.q ? `matching “${esc(st.q)}” ` : ""}in this range.</p></div>`;
  const { hidden } = columns(src, rows, active);
  el.querySelector("#tr-foot").innerHTML = `<span class="muted">${esc(footerText(resp, rows.length))}</span>${pagerHtml(st, resp.total)}`;
  el.querySelector("#tr-hidden").innerHTML = hidden.length
    ? `Hidden now: the ${hidden.map((k) => NAMES[k]).join(", ")} column${hidden.length > 1 ? "s" : ""} (decoder not live, nothing recorded on this page). <a href="#/decoders">Decoders →</a>`
    : "";
  if (st.range === "custom" && resp.since_ms != null) {
    document.getElementById("page-sub").textContent = `from ${fmtDateTime(resp.since_ms, { seconds: false })}${resp.until_ms != null ? ` to ${fmtDateTime(resp.until_ms, { seconds: false })}` : ""}`;
  }
}

const cap = (s) => String(s || "").charAt(0).toUpperCase() + String(s || "").slice(1);

/** Direction names of the station's line (/api/config `line`), else north / south. */
function dirNames() {
  const l = config.current?.line;
  return { rising: l?.rising || "north", falling: l?.falling || "south" };
}

function bind() {
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b?.dataset.class) {
      const k = b.dataset.class;
      // a click picks that class; with Ctrl / Cmd / Shift it adds or removes it
      let classes = e.ctrlKey || e.metaKey || e.shiftKey
        ? (st.classes.includes(k) ? st.classes.filter((c) => c !== k) : [...st.classes, k])
        : [k];
      if (!classes.length) classes = [k];
      classes = CLASSES.map((c) => c.key).filter((c) => classes.includes(c));
      return setState({ ...st, classes, page: 1 });
    }
    if (b?.dataset.dir != null) return setState({ ...st, dir: b.dataset.dir, page: 1 });
    if (b?.dataset.page) { window.scrollTo(0, 0); return setState({ ...st, page: +b.dataset.page }); }
    const row = e.target.closest("tr.row");
    if (row && !e.target.closest("a") && row.dataset.id) {
      const r = (resp?.trains || []).find((x) => String(x.id) === row.dataset.id);
      location.hash = `#/train/${row.dataset.id}${r?.anchor_ms != null ? `?t=${r.anchor_ms}` : ""}`;
    }
  });
  el.querySelector("#tr-q").addEventListener("input", (e) => {
    clearTimeout(typing);
    typing = setTimeout(() => setState({ ...st, q: e.target.value.trim(), page: 1 }), 300);
  });
}

function bindTop() {
  const top = document.getElementById("page-right");
  top.onclick = (e) => {
    const b = e.target.closest("button");
    if (b?.dataset.range) {
      const s = { ...st, range: b.dataset.range, page: 1 };
      if (s.range === "custom" && s.since == null) s.since = Date.now() - 86_400_000;
      return setState(s);
    }
    if (b?.dataset.sort) return setState({ ...st, sort: b.dataset.sort, page: 1 });
  };
  top.onchange = (e) => {
    const v = e.target.value ? new Date(e.target.value).getTime() : null;
    if (e.target.id === "tr-since") setState({ ...st, since: v, page: 1 });
    if (e.target.id === "tr-until") setState({ ...st, until: v, page: 1 });
  };
}

export async function renderTrains(page, q) {
  stop();
  el = page;
  el.dataset.page = "trains";
  setRoute("trains");
  st = stateFromQuery(q);
  document.getElementById("page-sub").textContent = "one row per train passage at the station, joined from every decoder";
  el.innerHTML = `<section class="card">
    <div class="filters"><input class="input" id="tr-q" type="search" style="min-width:270px" placeholder="Road number, EOT unit or radio ID" value="${esc(st.q)}" aria-label="Search">
      <span id="tr-chips"></span><span style="margin-left:auto" class="seg" id="tr-dir"></span></div>
    <div id="tr-table"><div class="body"><p class="muted">Loading…</p></div></div>
    <div class="filters trains-foot" id="tr-foot"></div>
  </section>
  <p class="trains-hidden muted" id="tr-hidden"></p>
  <div style="margin-top:12px">${LEGEND}</div>`;
  bind();
  bindTop();
  await load();
  draw();
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind !== "train" || reloadTimer) return;
    reloadTimer = setTimeout(() => {
      reloadTimer = null;
      if (onScreen()) load().then(draw, () => {});
    }, 5_000);
  }));
}
