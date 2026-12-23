// Trains (#/trains): every train passage and every other record of the train model, newest
// first by the time at the station (docs/technical/web-ui.md, "Trains"). Data: /api/trains with the
// 0.15.0 parameters (since, sort, class, q, dir, paging; CSV export) and /api/trains/active for
// the state badges (its `hidden` is not used here: the list shows every record).
// Filters live in the route's query, changed in place (history.replaceState) so typing in the
// search keeps its focus. A `train` message on the live socket reloads the list, at most every 5 s.

import { api, onLive, onReconnect } from "../api.js";
import { reloader, whenShown } from "../hidden.js";
import { esc, LEGEND, fmtDateTime, stationName } from "../fmt.js";
import { setPlace } from "../live-model.js";
import { RECEIVERS, bound, count } from "../words.js";
import { sources, config } from "../store.js";
import { emptyHtml, trainReasons } from "../empty.js";
import { emptyFacts } from "../empty-data.js";
import {
  CLASSES, RANGES, activeStates, columns, tableHtml, stateFromQuery, queryOf, apiParams, chipsHtml, footerText, pagerHtml,
} from "../trains-model.js";

let el = null;
let st = null; // page state (filters)
let resp = null; // last /api/trains response
let active = new Map();
let unsub = [];
let typing = null;
let seq = 0;
let tech = localStorage.getItem("fredhub-trains-tech") === "1"; // "Show technical columns"
let other = false; // "Other records" open

const onScreen = () => el && el.isConnected && el.dataset.page === "trains";

const reload = reloader(() => { if (onScreen()) load().then(draw, () => {}); });

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  reload.stop();
  clearTimeout(typing);
  typing = null;
}

/** datetime-local value of a time in the browser's zone (the inputs' own zone). */
const localInput = (ms) => {
  if (ms == null) return "";
  const d = new Date(ms - new Date(ms).getTimezoneOffset() * 60_000);
  return d.toISOString().slice(0, 16);
};

function setState(next, { reload = true } = {}) {
  if (!onScreen()) return; // (a search text that was still being typed)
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
  el.querySelector("#tr-table").innerHTML = `<div class="body err-box"><p>fredhub cannot show the trains now. Try again in one minute.</p><details><summary>Technical details</summary><p class="mono">${esc(e?.message || e)}</p></details></div>`;
}

function drawTop() {
  const seg = RANGES.map((r) => `<button data-range="${r.key}"${st.range === r.key ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("")
    + `<button data-range="custom"${st.range === "custom" ? ` class="on"` : ""}>Select dates</button>`;
  const custom = st.range === "custom"
    ? `<span class="trains-range"><label>From <input type="datetime-local" id="tr-since" value="${localInput(st.since ?? Date.now() - 86_400_000)}"></label>`
      + `<label>To <input type="datetime-local" id="tr-until" value="${localInput(st.until)}"></label></span>`
    : "";
  document.getElementById("page-right").innerHTML = `${custom}<span class="seg">${seg}</span><a class="btn" id="tr-csv" download="fredhub-trains.csv" href="api/trains?${apiParams(st, Date.now(), { csv: true })}">Download spreadsheet (CSV)</a>`;
}

/** An empty list: the filters or the page number hide the rows, only other records are there, or the reasons why nothing is. */
function noneHtml(onlyTrains) {
  const what = onlyTrains ? "trains" : "records";
  if (st.q || st.dir) return emptyHtml(`No ${what}${st.q ? ` for “${esc(st.q)}”` : ""} for these filters in this time.`);
  if (resp.total > 0) return emptyHtml("This page of the list is empty. Go to a page before it.");
  const n = Object.entries(resp.counts || {}).reduce((a, [k, c]) => a + (st.classes.includes(k) ? 0 : c), 0);
  const others = n ? [{ text: `This time has ${count(n, "record")} of other types. Select “Other records” to see them.` }] : [];
  const past = st.until != null && st.until < Date.now(); // the receivers of today say nothing about a time in the past
  return emptyHtml(`No ${what} in this time.`, [...others, ...(past ? [] : trainReasons(sources, emptyFacts(() => draw())))]);
}

function draw() {
  if (!onScreen() || !resp || whenShown(draw)) return;
  drawTop();
  const src = sources;
  const rows = resp.trains || [];
  const onlyTrains = st.classes.join(",") === "train", more = other || !onlyTrains || st.sort !== "anchor";
  el.querySelector("#tr-more").hidden = !more;
  el.querySelector("#tr-other").setAttribute("aria-expanded", String(more));
  el.querySelector("#tr-tech").textContent = tech ? "Hide technical columns" : "Show technical columns";
  el.querySelector("#tr-chips").innerHTML = chipsHtml(st, resp.counts || {}, src);
  el.querySelector("#tr-sort").innerHTML = [["anchor", `Time at ${stationName()}`], ["end", "Last heard"]]
    .map(([k, l]) => `<button data-sort="${k}"${st.sort === k ? ` class="on"` : ""}>${esc(l)}</button>`).join("");
  const dirs = ["", "falling", "rising"];
  const names = dirNames();
  el.querySelector("#tr-dir").innerHTML = dirs
    .map((d) => {
      const label = d === "" ? "All directions" : bound(names[d]);
      const v = d === "" ? "" : names[d];
      return `<button data-dir="${esc(v)}"${(st.dir || "") === v ? ` class="on"` : ""}>${esc(label)}</button>`;
    })
    .join("");
  el.querySelector("#tr-dir").hidden = !src.isLive("itc") && !rows.some((r) => r.direction);
  el.querySelector("#tr-table").innerHTML = rows.length
    ? tableHtml(rows, src, active, Date.now(), { tech })
    : noneHtml(onlyTrains);
  const { hidden } = columns(src, rows, active, { tech });
  el.querySelector("#tr-foot").innerHTML = `<span class="muted">${esc(footerText(resp, rows.length, onlyTrains ? "train" : "record"))}</span>${pagerHtml(st, resp.total)}`;
  el.querySelector("#tr-hidden").innerHTML = hidden.length
    ? `Not shown: ${hidden.map((k) => esc(RECEIVERS[k].name.toLowerCase())).join(", ")}. ${hidden.length > 1 ? "These receivers do" : "This receiver does"} not report. <a href="#/decoders">See Receivers →</a>`
    : "";
  if (st.range === "custom" && resp.since_ms != null) {
    document.getElementById("page-sub").textContent = `From ${fmtDateTime(resp.since_ms, { seconds: false })}${resp.until_ms != null ? ` to ${fmtDateTime(resp.until_ms, { seconds: false })}` : ""}`;
  }
}

/** Direction names of the station's line (/api/config `line`), else north / south. */
function dirNames() {
  const l = config.current?.line;
  return { rising: l?.rising || "north", falling: l?.falling || "south" };
}

function bind() {
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b?.id === "tr-tech") { tech = !tech; localStorage.setItem("fredhub-trains-tech", tech ? "1" : "0"); return draw(); }
    if (b?.id === "tr-other") {
      other = el.querySelector("#tr-more").hidden;
      // closing the filters goes back to the trains
      return other ? draw() : setState({ ...st, classes: ["train"], sort: "anchor", page: 1 });
    }
    if (b?.dataset.sort) return setState({ ...st, sort: b.dataset.sort, page: 1 });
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
  st = stateFromQuery(q);
  other = false;
  setPlace({ mp: config.current?.line?.station_milepost });
  el.innerHTML = `<section class="card">
    <div class="filters"><input class="input" id="tr-q" type="search" placeholder="Locomotive number or device number" value="${esc(st.q)}" aria-label="Search">
      <span class="seg" id="tr-dir"></span>
      <span class="right"><button type="button" class="btn" id="tr-other" aria-expanded="false" aria-controls="tr-more">Other records</button><button type="button" class="btn" id="tr-tech"></button></span></div>
    <div class="filters" id="tr-more" hidden><span id="tr-chips"></span><span class="right muted">Order: <span class="seg" id="tr-sort"></span></span></div>
    <div id="tr-table"><div class="body"><p class="muted">Please wait…</p></div></div>
    <div class="filters trains-foot" id="tr-foot"></div>
  </section>
  <p class="trains-hidden muted" id="tr-hidden"></p>
  <div style="margin-top:12px">${LEGEND}</div>`;
  bind();
  bindTop();
  await load();
  if (!page.isConnected) return; // another page is open now
  draw();
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind === "train") reload.soon(5_000);
  }));
  unsub.push(onReconnect(reload.now));
}
