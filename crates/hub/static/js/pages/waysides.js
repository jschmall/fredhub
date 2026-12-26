// Signals (#/waysides, #/wayside/{wiu}): the table of signal sites, the selected site, and one
// lane per site over time (docs/technical/web-ui.md, "Signals"). The lanes and the trains come from
// one call (A11, /api/itc/waysides/history, without the change lists); the selected wayside's
// change list from the same call with `wiu=` over the last 24 h. Line, range, filter, search
// and selection live in the route's query, changed in place (history.replaceState). Wayside and
// train messages on the live socket reload the page's data, at most every 10 s; the lanes move
// on every minute.

import { onWidth, widthFor } from "../fit.js";
import { api, onLive, onReconnect } from "../api.js";
import { every, reloader, whenShown } from "../hidden.js";
import { esc, errorHtml, fmtHm, stationName } from "../fmt.js";
import { cap } from "../words.js";
import { signalKey } from "../line-view.js";
import { sources, config } from "../store.js";
import { whyOff } from "../sources.js";
import { CODES_UNKNOWN, codesUnknown, emptyHtml, emptyList, signalReason } from "../empty.js";
import { emptyFacts } from "../empty-data.js";
import { copyFrom } from "../copy.js";
import { railHtml, railRows, railSummary } from "../rail-info.js";
import { firstSignals, learnedHtml } from "../learned-line.js";
import { exportHtml, exportRows } from "../line-export.js";
import { checkHtml, packsHtml, refusal } from "../packs.js";
import {
  RANGES, FILTERS, rangeOf, view, notLiveText, lanesModel, lanesSize, lanesSvg, lanesLegend, tableRows, filterRows,
  filterCounts, tableHtml, detailHtml,
} from "../waysides-model.js";

const H = 3_600_000;
const DETAIL_MS = 24 * H;

let el = null;
let st = null; // { line, range, f, q, wiu }
let hist = null; // /api/itc/waysides/history (lanes)
let list = null; // /api/itc/waysides
let one = null; // the selected wayside's history (24 h, with changes)
let unsub = [];
let reloadPage = async () => {}; // loads and draws the page on screen
let typing = null;
let seq = 0;
let moreOpen = false;
const folds = new Set(); // open folds of the detail, kept when the page draws again

let learned = null; // /api/itc/lines/learned
let learnedErr = null;
let learnedShown = "";
let railShown = ""; // the HTML on screen: drawn again only after a change, so that a selected text stays selected

function drawRail() {
  const rows = railRows(list, hist.lines);
  const station = config.current?.lat != null;
  const html = railHtml(rows, station, firstSignals(learned)) + exportHtml(exportRows(list, hist.lines));
  el.querySelector("#ws-rail .right").textContent = railSummary(rows, station);
  if (html !== railShown) el.querySelector("#ws-rail-body").innerHTML = railShown = html;
  const lh = learnedErr ? errorHtml(learnedErr) : learnedHtml(learned, rows);
  if (lh !== learnedShown) el.querySelector("#ws-learned-body").innerHTML = learnedShown = lh;
}

/** What fredhub learned from the trains: only while its part of the card is open (the hub works it out on request). */
async function loadLearned() {
  if (!el?.querySelector("#ws-rail")?.open) return;
  try { learned = await api("api/itc/lines/learned"); learnedErr = null; } catch (e) { learnedErr = e; }
  if (onScreen()) drawRail();
}

let packs = null; // /api/itc/packs
let packFile = null; // the text of the checked file

/** The installed data packs and the import form: drawn when the card opens and after a change, so that an input stays. */
async function loadPacks(text = "") {
  try { packs = await api("api/itc/packs"); } catch (e) { if (onScreen()) el.querySelector("#ws-packs").innerHTML = errorHtml(e); return; }
  if (!onScreen()) return;
  const token = el.querySelector("#pk-form")?.elements.token.value || "";
  el.querySelector("#ws-packs").innerHTML = packsHtml(packs);
  const form = el.querySelector("#pk-form");
  if (form) form.elements.token.value = token;
  packFile = null;
  packSay(text);
}

function packSay(text, bad = false) {
  const msg = el.querySelector("#pk-msg");
  if (msg) { msg.className = bad ? "bad" : ""; msg.textContent = text; }
}

/** Send to the hub with the token of the form; the answer, or null after a text about the refusal. */
async function packSend(path, body) {
  const input = el.querySelector("#pk-form").elements.token;
  const token = input.value.trim();
  if (!/^[\x21-\x7e]+$/.test(token)) { packSay(token ? refusal(401) : "Type the import token.", true); input.focus(); return null; }
  const buttons = [...el.querySelectorAll("#ws-packs button")];
  buttons.forEach((b) => { b.disabled = true; });
  packSay("Please wait…");
  try {
    const r = await fetch(path, { method: "POST", headers: { Authorization: `Bearer ${token}` }, body });
    if (!onScreen()) return null;
    if (!r.ok) { packSay(refusal(r.status, r.status === 400 ? await r.text() : ""), true); return null; }
    packSay("");
    return await r.json();
  } catch (_) {
    if (onScreen()) packSay("fredhub did not answer.", true);
    return null;
  } finally {
    buttons.forEach((b) => { b.disabled = false; });
  }
}

function packReset() {
  packFile = null;
  const box = el.querySelector("#pk-check");
  if (box) { box.hidden = true; box.innerHTML = ""; }
}

async function packCheck(form) {
  packReset();
  const file = form.elements.file.files[0];
  if (!file) { packSay("Select a file.", true); return; }
  const text = await file.text();
  const c = await packSend("api/itc/packs/import?check=1", text);
  if (!c) return;
  packFile = text;
  const box = el.querySelector("#pk-check");
  box.innerHTML = `${checkHtml(c)}<p class="links"><button type="button" class="btn" data-pack-install>Install</button></p>`;
  box.hidden = false;
}

async function packInstall() {
  const a = packFile && await packSend("api/itc/packs/import", packFile);
  if (a) await packDone("The pack is installed.");
}

async function packRemove(line) {
  if (await packSend(`api/itc/packs/remove?line=${encodeURIComponent(line)}`)) await packDone("The pack is removed.");
}

async function packDone(text) {
  await loadPacks(text);
  loadLearned();
  await load().then(draw, showError);
}

/** Put the detail in a box; its open folds stay open. */
function putDetail(box, html) {
  box.innerHTML = html;
  box.querySelectorAll("details[data-fold]").forEach((d) => {
    d.open = folds.has(d.dataset.fold);
    d.addEventListener("toggle", () => folds[d.open ? "add" : "delete"](d.dataset.fold));
  });
}

const narrow = () => window.matchMedia("(max-width: 1000px)").matches;
const onScreen = (key = "waysides") => el && el.isConnected && el.dataset.page === key;
const names = (h) => {
  const a = h?.line || config.current?.line; // a line without rail information has no direction names
  return { rising: a?.rising, falling: a?.falling };
};

const reload = reloader(() => reloadPage().catch(() => {}));

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  reload.stop();
  clearTimeout(typing);
  typing = null;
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
  if (!onScreen()) return; // (a search text that was still being typed)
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
  const { wiu } = st;
  const o = await api(`api/itc/waysides/history?${p}`).catch(() => null);
  if (st.wiu === wiu) one = o;
}

function showError(e) {
  if (!onScreen()) return;
  el.querySelector("#ws-list").innerHTML = errorHtml(e);
}

function linesHtml(h) {
  const ls = h?.lines || [];
  if (ls.length < 2) return "";
  const cur = h.line?.key;
  return `<span class="seg" role="group" aria-label="Line">${ls.map((l) => `<button data-line="${esc(l.key)}"${l.key === cur ? ` class="on"` : ""} title="${esc(`${l.waysides} signal sites.${l.line_data ? "" : " fredhub has no data about the directions of this line."}`)}">${esc(cap(l.label))}</button>`).join("")}</span>`;
}

function filtersHtml(rows, v) {
  const counts = filterCounts(rows);
  const chip = (f) => `<button class="chip${(st.f || "24h") === f.key ? " on" : ""}" data-f="${f.key}">${esc(f.label)}${f.count ? ` <b>${counts[f.key]}</b>` : ""}</button>`;
  const list = FILTERS.filter((f) => !f.needs || (f.needs === "itc" && v.now));
  const more = list.filter((f) => f.more);
  const open = moreOpen || more.some((f) => f.key === st.f);
  return `<input class="input" id="ws-q" type="search" placeholder="Name or mile marker" value="${esc(st.q)}" aria-label="Name, mile marker or site ID">${list.filter((f) => !f.more).map(chip).join("")}`
    + `<button class="chip" data-more aria-expanded="${open}">More filters</button>${open ? more.map(chip).join("") : ""}`;
}

function draw() {
  if (!onScreen() || !hist || !list || whenShown(draw)) return;
  const v = view(sources, hist);
  const now = Date.now();
  const nm = names(hist);
  el.querySelector("#ws-lines").innerHTML = linesHtml(hist);
  el.querySelector("#ws-ranges").innerHTML = RANGES.map((r) => `<button data-range="${r.key}"${r.key === (st.range || "2h") ? ` class="on"` : ""}>${esc(r.label)}</button>`).join("");
  const nl = notLiveText(v);
  el.querySelector("#ws-banner").hidden = !nl;
  el.querySelector("#ws-banner").textContent = nl || "";
  const m = lanesModel(hist, { now, size: lanesSize(widthFor(el.querySelector("#ws-lanes"), { min: 300 })) });
  const rows = tableRows(list, hist);
  el.querySelector("#ws-sub").textContent = "Each row is one signal site. The colors show what the signals showed.";
  el.querySelector("#ws-lanes").innerHTML = m.lanes.length
    ? `<div class="lanes-wrap${v.itcLive ? "" : " stale"}">${lanesSvg(m, { names: nm, nowLine: v.now, selected: st.wiu, stationLabel: stationName() })}</div>`
    : emptyHtml(rows.length ? "No signal site of this line has a history in this time." : "fredhub has heard no signal site.");
  el.querySelector("#ws-legend").innerHTML = m.lanes.length ? lanesLegend(m, nm) : "";
  el.querySelector("#ws-count").innerHTML = `${rows.filter((w) => w.last_ms != null).length} signal sites heard`;
  const box = el.querySelector("#ws-filters");
  const q = box.querySelector("#ws-q");
  box.innerHTML = filtersHtml(rows, v);
  if (q) box.querySelector("#ws-q").replaceWith(q);
  const shown = filterRows(rows, st, now, v);
  el.querySelector("#ws-list").innerHTML = shown.length ? tableHtml(shown, v, st.wiu, now)
    : emptyList({ total: rows.length, one: "signal site", none: "fredhub has heard no signal site.", reasons: rows.some((w) => w.last_ms != null) ? [] : [signalReason(sources, emptyFacts(() => draw()))] });
  const codes = el.querySelector("#ws-codes");
  codes.hidden = !codesUnknown(rows);
  codes.textContent = codes.hidden ? "" : `${CODES_UNKNOWN} The page shows them as “Unknown”.`;
  drawRail();
  const side = el.querySelector("#ws-detail");
  const w = list.find((x) => x.wiu === st.wiu);
  const h = one?.waysides?.find((x) => x.wiu === st.wiu);
  putDetail(side, detailHtml(w && { ...w, changes_24h: rows.find((x) => x.wiu === w.wiu)?.changes_24h }, h, one, v, { names: nm, now, rangeLabel: "last 24 hours" }));
  side.hidden = narrow() && !w;
  el.querySelector("#ws-hidden").innerHTML = v.hidden.includes("eot")
    ? `Not shown: the rear devices of the trains. ${whyOff(sources.get(), ["eot"])} <a href="#/decoders">See Receivers →</a>`
    : "";
}

function bind() {
  el.addEventListener("click", (e) => {
    const c = e.target.closest("button[data-copy]");
    if (c) return copyFrom(el, c);
    if (e.target.closest("button[data-pack-install]")) return packInstall();
    const pr = e.target.closest("button[data-pack-remove]");
    if (pr) return packRemove(pr.dataset.packRemove);
    if (e.target.closest("button[data-more]")) { moreOpen = !moreOpen; if (!moreOpen && FILTERS.find((f) => f.key === st.f)?.more) return setState({ ...st, f: "24h" }); return draw(); }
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
  el.addEventListener("submit", (e) => { if (e.target.id === "pk-form") { e.preventDefault(); packCheck(e.target); } });
  el.addEventListener("change", (e) => { if (e.target.name === "file") { packReset(); packSay(""); } });
  el.addEventListener("input", (e) => {
    if (e.target.id !== "ws-q") return;
    clearTimeout(typing);
    typing = setTimeout(() => setState({ ...st, q: e.target.value.trim() }), 250);
  });
}

/** Reload on wayside and train messages (at most every 10 s) and every minute (the lanes move on). */
function follow(key, load) {
  reloadPage = async () => { if (onScreen(key)) await load(); };
  unsub.push(sources.subscribe(() => (onScreen(key) ? draw1(key) : stop())));
  unsub.push(onWidth(() => draw1(key)));
  unsub.push(onLive((m) => {
    if (!onScreen(key)) return stop();
    if (m.kind === "wayside" || m.kind === "train") reload.soon(10_000);
  }));
  unsub.push(onReconnect(reload.now));
  unsub.push(every(() => (onScreen(key) ? reload.now() : stop()), 60_000, { reloads: true }));
}

let draw1 = () => {};

export async function renderWaysides(page, q = {}) {
  stop();
  el = page;
  el.dataset.page = "waysides";
  st = { line: q.line || "", range: rangeOf(q.range).key, f: q.f || "24h", q: q.q || "", wiu: q.wiu || null };
  el.innerHTML = `<div class="top ws-top"><div class="right" id="ws-lines"></div></div>
  <p class="banner" id="ws-banner" hidden></p>
  <p class="banner" id="ws-codes" hidden></p>
  <div class="stack">
    <div class="split">
      <section class="card"><header>Signals now <span class="right muted" id="ws-count"></span></header>
        <div class="filters" id="ws-filters"></div><div class="body" style="padding-bottom:0">${signalKey()}</div><div id="ws-list"></div></section>
      <div id="ws-detail"></div>
    </div>
    <section class="card"><header>Signal history
      <span class="right"><span class="seg" id="ws-ranges" role="group" aria-label="Time"></span></span></header>
      <p class="card-intro" id="ws-sub"></p>
      <div class="body scroll" id="ws-lanes"><p class="muted">Please wait…</p></div>
      <div class="body" id="ws-legend" style="padding-top:0"></div></section>
    <details class="card fold" id="ws-rail"><summary>Rail information <span class="right"></span></summary><div id="ws-rail-body"></div>
      <div class="body su-help rail-todo"><h3>Data packs</h3><div id="ws-packs"></div></div>
      <div class="body su-help rail-todo learned"><h3>Learned from the trains</h3><div id="ws-learned-body"></div></div></details>
    <p class="trains-hidden muted" id="ws-hidden"></p>
    <p class="muted" style="font-size:12px">The railroad does not publish its signal codes. fredhub estimated their meaning from train movements. A meaning can be incorrect.</p>
  </div>`;
  railShown = learnedShown = "";
  bind();
  el.querySelector("#ws-packs").innerHTML = packsHtml(null);
  el.querySelector("#ws-rail").addEventListener("toggle", (e) => { loadLearned(); if (e.target.open) loadPacks(); });
  draw1 = () => draw();
  await load();
  if (!page.isConnected) return; // another page is open now
  draw();
  // the link "See what is missing" of an empty page
  const rail = el.querySelector("#ws-rail");
  if (q.info && rail) { rail.open = true; rail.scrollIntoView(); }
  follow("waysides", () => { loadLearned(); return load().then(draw); });
}

/** A wayside's own page (#/wayside/{wiu}): its lane and detail over the last 24 h, for a phone or a link. */
export async function renderWaysidePage(page, wiu) {
  stop();
  el = page;
  el.dataset.page = "wayside";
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
  if (!page.isConnected) return; // another page is open now
  if (!d) {
    page.innerHTML = `<section class="card"><div class="body"><p>fredhub does not know this signal site.</p><p class="muted mono">${esc(wiu)}</p><p><a href="#/waysides">← Signals</a></p></div></section>`;
    return;
  }
  draw1 = () => {
    if (!onScreen("wayside")) return stop();
    if (whenShown(draw1)) return;
    const v = view(sources, d.h);
    const now = Date.now();
    const nm = names(d.h);
    const m = lanesModel(d.h, { now, size: lanesSize(widthFor(page, { min: 300, pad: 30 })) });
    const nl = notLiveText(v);
    putDetail(page, `${nl ? `<p class="banner">${esc(nl)}</p>` : ""}<div class="stack">
      ${detailHtml(d.w, d.h.waysides?.[0], d.h, v, { names: nm, now, page: true, rangeLabel: "last 24 hours" })}
      <section class="card"><header>Signal history</header><p class="card-intro">${fmtHm(d.h.since_ms)} yesterday to ${fmtHm(d.h.until_ms)} today.</p>
        <div class="body scroll"><div class="lanes-wrap one${v.itcLive ? "" : " stale"}">${lanesSvg(m, { names: nm, nowLine: v.now, stationLabel: stationName() })}</div></div>
        <div class="body" style="padding-top:0">${lanesLegend(m, nm)}</div></section></div>`);
  };
  draw1();
  follow("wayside", async () => { d = (await get()) || d; draw1(); });
}
