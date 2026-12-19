// Waysides (#/waysides, #/wayside/{wiu}): one lane per wayside of a line, the table, and the
// selected wayside's detail (docs/ui-design.md, "Waysides"). The lanes and the trains come from
// one call (A11, /api/itc/waysides/history, without the change lists); the selected wayside's
// change list from the same call with `wiu=` over the last 24 h. Line, range, filter, search
// and selection live in the route's query, changed in place (history.replaceState). Wayside and
// train messages on the live socket reload the page's data, at most every 10 s; the lanes move
// on every minute.

import { api, onLive } from "../api.js";
import { esc, fmtTime } from "../fmt.js";
import { sources, config } from "../store.js";
import { setRoute } from "../legacy/common.js";
import {
  RANGES, FILTERS, rangeOf, view, notLiveText, lanesModel, lanesSvg, lanesLegend, tableRows, filterRows,
  filterCounts, tableHtml, detailHtml, label,
} from "../waysides-model.js";

const H = 3_600_000;
const DETAIL_MS = 24 * H;

let el = null;
let st = null; // { line, range, f, q, wiu }
let hist = null; // /api/itc/waysides/history (lanes)
let list = null; // /api/itc/waysides
let one = null; // the selected wayside's history (24 h, with changes)
let unsub = [];
let reloadTimer = null;
let tick = null;
let typing = null;
let seq = 0;

const narrow = () => window.matchMedia("(max-width: 1000px)").matches;
const onScreen = (key = "waysides") => el && el.isConnected && el.dataset.page === key;
const names = (h) => ({
  rising: h?.line?.rising || config.current?.line?.rising || "rising",
  falling: h?.line?.falling || config.current?.line?.falling || "falling",
});
const stationLabel = () => config.current?.station_label || "station";

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  clearTimeout(reloadTimer);
  clearInterval(tick);
  clearTimeout(typing);
  reloadTimer = tick = typing = null;
}

function queryOf(s) {
  const q = new URLSearchParams();
  if (s.line) q.set("line", s.line);
  if (s.range && s.range !== "2h") q.set("range", s.range);
  if (s.f && s.f !== "24h") q.set("f", s.f);
  if (s.q) q.set("q", s.q);
  if (s.wiu) q.set("wiu", s.wiu);
  return q.toString();
}

function setState(next, { reload = false } = {}) {
  const sel = next.wiu !== st?.wiu;
  st = next;
  const q = queryOf(st);
  history.replaceState(null, "", `#/waysides${q ? `?${q}` : ""}`);
  (reload ? load() : sel ? loadOne() : Promise.resolve()).then(draw, showError);
}

async function load() {
  const n = ++seq;
  const now = Date.now();
  const p = new URLSearchParams({ since: String(now - rangeOf(st.range).ms), until: String(now), changes: "0" });
  if (st.line) p.set("line", st.line);
  const [h, l] = await Promise.all([api(`api/itc/waysides/history?${p}`), api("api/itc/waysides")]);
  if (n !== seq) return;
  hist = h;
  list = l.waysides || [];
  await loadOne();
}

async function loadOne() {
  one = null;
  if (!st.wiu) return;
  const now = Date.now();
  const p = new URLSearchParams({ wiu: st.wiu, since: String(now - DETAIL_MS), until: String(now) });
  one = await api(`api/itc/waysides/history?${p}`).catch(() => null);
}

function showError(e) {
  if (!onScreen()) return;
  el.querySelector("#ws-list").innerHTML = `<div class="body err-box">${esc(e?.message || e)}</div>`;
}

function linesHtml(h) {
  const ls = h?.lines || [];
  if (ls.length < 2) return "";
  const cur = h.line?.key;
  return `<span class="seg" role="group" aria-label="Line">${ls.map((l) => `<button data-line="${esc(l.key)}"${l.key === cur ? ` class="on"` : ""} title="${esc(`${l.waysides} waysides${l.line_data ? "" : " · no line data: no facing, mileposts as imported"}`)}">${esc(l.label)}</button>`).join("")}</span>`;
}

function filtersHtml(rows, v) {
  const counts = filterCounts(rows);
  const chips = FILTERS.filter((f) => !f.needs || (f.needs === "itc" && v.now))
    .map((f) => `<button class="chip${(st.f || "24h") === f.key ? " on" : ""}" data-f="${f.key}">${esc(f.label)}${f.count ? ` <b>${counts[f.key]}</b>` : ""}</button>`).join("");
  return `<input class="input" id="ws-q" type="search" placeholder="Name, milepost or WIU address" value="${esc(st.q)}" aria-label="Search">${chips}`;
}

function draw() {
  if (!onScreen() || !hist || !list) return;
  const v = view(sources, hist);
  const now = Date.now();
  const nm = names(hist);
  el.querySelector("#ws-lines").innerHTML = linesHtml(hist);
  el.querySelector("#ws-ranges").innerHTML = RANGES.map((r) => `<button data-range="${r.key}"${r.key === (st.range || "2h") ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("");
  const nl = notLiveText(v);
  el.querySelector("#ws-banner").hidden = !nl;
  el.querySelector("#ws-banner").textContent = nl || "";
  const m = lanesModel(hist, { now });
  el.querySelector("#ws-sub").textContent = `· ${rangeOf(st.range).label}, one lane per wayside, highest milepost on top`;
  el.querySelector("#ws-lanes").innerHTML = m.lanes.length
    ? `<div class="lanes-wrap${v.itcLive ? "" : " stale"}">${lanesSvg(m, { names: nm, nowLine: v.now, selected: st.wiu, stationLabel: stationLabel() })}</div>`
    : `<p class="muted">No wayside heard on this line.</p>`;
  el.querySelector("#ws-legend").innerHTML = m.lanes.length ? lanesLegend(m, nm) : "";
  const rows = tableRows(list, hist);
  const withPos = rows.filter((w) => w.milepost != null).length;
  el.querySelector("#ws-count").innerHTML = `${rows.filter((w) => w.last_ms != null).length} heard · ${withPos} with a milepost`;
  const box = el.querySelector("#ws-filters");
  const q = box.querySelector("#ws-q");
  box.innerHTML = filtersHtml(rows, v);
  if (q) box.querySelector("#ws-q").replaceWith(q);
  const shown = filterRows(rows, st, now, v);
  el.querySelector("#ws-list").innerHTML = tableHtml(shown, v, st.wiu, now);
  const side = el.querySelector("#ws-detail");
  const w = list.find((x) => x.wiu === st.wiu);
  const h = one?.waysides?.find((x) => x.wiu === st.wiu);
  side.innerHTML = detailHtml(w, h, one, v, { names: nm, now, rangeLabel: "last 24 h" });
  side.hidden = narrow() && !w;
  el.querySelector("#ws-hidden").innerHTML = v.hidden.includes("eot")
    ? `Hidden now: the EOT unit of the trains that passed (EOT decoder not live, no EOT unit recorded on these trains). <a href="#/decoders">Decoders →</a>`
    : "";
}

function bind() {
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-f]");
    if (b) return setState({ ...st, f: b.dataset.f });
    const r = e.target.closest("button[data-range]");
    if (r) return setState({ ...st, range: r.dataset.range }, { reload: true });
    const l = e.target.closest("button[data-line]");
    if (l) return setState({ ...st, line: l.dataset.line, wiu: null }, { reload: true });
    if (e.target.closest("a")) return;
    const pick = e.target.closest("tr.row[data-wiu], g.lane[data-wiu]");
    if (!pick) return;
    const wiu = pick.dataset.wiu;
    if (narrow()) { location.hash = `#/wayside/${encodeURIComponent(wiu)}`; return; }
    setState({ ...st, wiu: st.wiu === wiu && pick.tagName === "g" ? null : wiu });
  });
  el.addEventListener("input", (e) => {
    if (e.target.id !== "ws-q") return;
    clearTimeout(typing);
    typing = setTimeout(() => setState({ ...st, q: e.target.value.trim() }), 250);
  });
}

/** Reload on wayside and train messages (at most every 10 s) and every minute (the lanes move on). */
function follow(key, reload) {
  unsub.push(sources.subscribe(() => (onScreen(key) ? draw1(key) : stop())));
  unsub.push(onLive((m) => {
    if (!onScreen(key)) return stop();
    if ((m.kind !== "wayside" && m.kind !== "train") || reloadTimer) return;
    reloadTimer = setTimeout(() => {
      reloadTimer = null;
      if (onScreen(key)) reload().catch(() => {});
    }, 10_000);
  }));
  tick = setInterval(() => (onScreen(key) ? reload().catch(() => {}) : stop()), 60_000);
}

let draw1 = () => {};

export async function renderWaysides(page, q = {}) {
  stop();
  el = page;
  el.dataset.page = "waysides";
  setRoute("waysides");
  st = { line: q.line || "", range: rangeOf(q.range).key, f: q.f || "24h", q: q.q || "", wiu: q.wiu || null };
  document.getElementById("page-sub").textContent = "signals and switches by WIU, from ITC wayside status";
  el.innerHTML = `<div class="top ws-top"><div class="right" id="ws-lines"></div></div>
  <p class="banner" id="ws-banner" hidden></p>
  <div class="stack">
    <section class="card"><header>Signal history <span class="muted" id="ws-sub" style="font-weight:400"></span>
      <span class="right"><span class="seg" id="ws-ranges" role="group" aria-label="Range"></span></span></header>
      <div class="body scroll" id="ws-lanes"><p class="muted">Loading…</p></div>
      <div class="body" id="ws-legend" style="padding-top:0"></div></section>
    <div class="split">
      <section class="card"><header>Waysides <span class="right muted" id="ws-count"></span></header>
        <div class="filters" id="ws-filters"></div><div id="ws-list"></div></section>
      <div id="ws-detail"></div>
    </div>
    <p class="trains-hidden muted" id="ws-hidden"></p>
    <p class="muted" style="font-size:12px">Aspect names come from the railroad's code table and are <span class="cf inferred">inferred</span> unless marked confirmed. The page before 0.18.0: <a href="#/waysides?view=old">old Waysides page</a>.</p>
  </div>`;
  bind();
  draw1 = () => draw();
  await load();
  draw();
  follow("waysides", () => load().then(draw));
}

/** A wayside's own page (#/wayside/{wiu}): its lane and detail over the last 24 h, for a phone or a link. */
export async function renderWaysidePage(page, wiu) {
  stop();
  el = page;
  el.dataset.page = "wayside";
  setRoute("waysides");
  const get = async () => {
    const now = Date.now();
    const p = new URLSearchParams({ wiu, since: String(now - DETAIL_MS), until: String(now) });
    let h, w;
    try {
      [h, w] = await Promise.all([api(`api/itc/waysides/history?${p}`), api(`api/itc/waysides/${encodeURIComponent(wiu)}?limit=1`)]);
    } catch (e) {
      if (!(e?.status === 404 || /: 404$/.test(e?.message || ""))) throw e;
      return null;
    }
    // this wayside only (its lane, its trains)
    h = { ...h, waysides: (h.waysides || []).filter((x) => x.wiu === wiu), passages: (h.passages || []).filter((x) => x.wiu === wiu) };
    return { h, w };
  };
  let d = await get();
  if (!d) {
    page.innerHTML = `<section class="card"><div class="body"><p>Wayside <span class="mono">${esc(wiu)}</span> has not been heard and is not in the waysides import.</p><p><a href="#/waysides">← Waysides</a></p></div></section>`;
    return;
  }
  document.getElementById("page-sub").textContent = label(d.w).text;
  draw1 = () => {
    if (!onScreen("wayside")) return stop();
    const v = view(sources, d.h);
    const now = Date.now();
    const nm = names(d.h);
    const m = lanesModel(d.h, { now });
    const nl = notLiveText(v);
    page.innerHTML = `${nl ? `<p class="banner">${esc(nl)}</p>` : ""}<div class="stack">
      <section class="card"><header>Last 24 h <span class="muted" style="font-weight:400">· ${esc(fmtTime(d.h.since_ms, { seconds: false }))}–${esc(fmtTime(d.h.until_ms, { seconds: false }))}</span></header>
        <div class="body scroll"><div class="lanes-wrap one${v.itcLive ? "" : " stale"}">${lanesSvg(m, { names: nm, nowLine: v.now, stationLabel: stationLabel() })}</div></div>
        <div class="body" style="padding-top:0">${lanesLegend(m, nm)}</div></section>
      ${detailHtml(d.w, d.h.waysides?.[0], d.h, v, { names: nm, now, page: true, rangeLabel: "last 24 h" })}</div>`;
  };
  draw1();
  follow("wayside", async () => { d = (await get()) || d; draw1(); });
}
