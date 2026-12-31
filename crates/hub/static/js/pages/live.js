// Live (#/): trains approaching, passing and just passed, locomotives on no train, and the
// trains of earlier today (docs/technical/web-ui.md, "Live"). Full view (ITC, EOT and HOT live, and the
// station's line imported): the map with train bands beside the train cards. Table view
// otherwise: "Trains now" as a table. The track diagram shows whenever ITC is live (open
// question 2). The layout follows the live sources in place: a decoder that goes down switches
// the page to the table view without a reload. Data: /api/trains/active, /api/trains?hours=24
// and /api/itc/line at start and on each socket (re)connect, then `train`, `loco`, `wayside` and
// frame events; a tick drops trains whose time is up when no event says so. Earlier today is
// loaded again every minute.

import { api, onLive, onReconnect } from "../api.js";
import { every, reloader, whenShown } from "../hidden.js";
import { esc, LEGEND, stationName, tip } from "../fmt.js";
import { onWidth, widthFor } from "../fit.js";
import { count } from "../words.js";
import { config, sources, live } from "../store.js";
import { showMap, drawTracks, setLine, setTrains, refreshWaysides, goToTrain, M } from "../map.js";
import { tracks, loadTracks } from "../tracks.js";
import {
  fromActive, applyLive, trainList, heldList, heldHtml, counts, cardHtml, tableHtml, shortHtml, shortList, heardCount, locosHtml, earlierToday, earlierHtml,
  emptyText, hiddenNow, onlyVisits, bandLabel, diagramLabel, liveTitle, parkedButton, setPlace, stateBadge,
} from "../live-model.js";
import { RAIL_LINK, emptyHtml, startHtml, trainReasons } from "../empty.js";
import { noneSeen, silent } from "../sources.js";
import { emptyFacts } from "../empty-data.js";
import { CROSSING_KEY } from "../crossings.js";
import { MILEPOST_KEY } from "../mileposts.js";
import { layout, diagramSvg, diagramSub, diagramSides, signalKey, applyWayside, linesOf, lineName, stationPlace } from "../line-view.js";

let el = null; // the page element while Live is on screen
let unsub = [];
let earlier = []; // /api/trains records (last 24 h)
let activeError = null; // why /api/trains/active failed, if it did
let wsTimer = null;
let line = null; // /api/itc/line
let mapShown = false; // the map has been put in its slot (it stays there, hidden in table view)
let mapVisible = false;
let tech = localStorage.getItem("fredhub-live-tech") === "1"; // "Technical details" of the cards open
let showParked = localStorage.getItem("fredhub-live-parked") !== "0"; // parked trains are on the list, the map and the diagram
let short = null; // Trains now as a short list: { short, since } (shortList)
const openTrains = new Set(); // trains of the short list that show their full card
let flip = localStorage.getItem("fredhub-diagram-flip") === "1";

const shownTrains = () => trainList(live.get(), { parked: showParked });
const onScreen = () => el && el.isConnected && el.dataset.page === "live";

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  refetch.stop();
  clearTimeout(wsTimer);
  wsTimer = null;
}

async function loadLine() {
  line = await api("api/itc/line").catch((e) => ({ line: null, reason: "error", error: String(e?.message || e), waysides: [] }));
  setLine(line);
  setPlace(stationPlace(config.current, line));
}

async function load() {
  // a failed active-train request (a hub before 0.13.0, a server error) leaves the rest of the page working
  const [a, t] = await Promise.all([
    api("api/trains/active").catch((e) => ({ error: String(e?.message || e) })),
    api("api/trains?hours=24").catch(() => ({ trains: [] })),
    loadLine(),
  ]);
  live.set(fromActive(a));
  activeError = a.error || null;
  earlier = t.trains || [];
}

/** Locomotives on no train change with visits that the events do not carry whole: fetch again, at most every 10 s. */
const refetch = reloader(async () => {
  if (!onScreen()) return;
  try {
    const a = await api("api/trains/active");
    const s = live.get();
    s.locos = a.locos || [];
    for (const t of a.trains || []) if (!s.trains.has(t.id)) { s.trains.set(t.id, t); s.fresh.add(t.id); }
    for (const id of [...s.trains.keys()]) if (!(a.trains || []).some((t) => t.id === id)) s.trains.delete(id);
    draw();
  } catch (_) { /* next event or reconnect tries again */ }
});

function header(s) {
  const c = counts(s);
  const chips = [];
  for (const [k, text] of [["passing", "here now"], ["approaching", "on the way"], ["leaving", "just passed"], ["nearby", "still nearby"], ["parked", "parked"], ["away", "moves away"], ["heard", "position unknown"]]) {
    if (c[k]) chips.push(stateBadge(k, `${c[k]} ${k === "away" && c[k] > 1 ? "move away" : text}`));
  }
  if (c.held && sources.visible("itc")) chips.push(`<span class="state heard"${tip("These trains are too far away, or they do not come nearer. See the text below the list.")}>${count(c.held, "more train")} not shown</span>`);
  document.getElementById("page-right").innerHTML = chips.join("");
  title();
}

function title() {
  document.getElementById("page-title").textContent = liveTitle(config.current?.map ? tracks() : null);
}

/** The railway lines for the heading and the map; the hub may not have them yet, so this is called again. */
async function fetchTracks() {
  if (!onScreen() || !config.current?.map) return;
  try { drawTracks(await loadTracks()); } catch (_) { return; }
  if (onScreen()) title();
}

function draw() {
  if (!onScreen() || whenShown(draw)) return;
  const s = live.get();
  const src = sources;
  const lay = layout(src, line);
  const full = lay.full;
  const trains = shownTrains();
  const activeIds = new Set(s.trains.keys());
  const today = earlierToday([...s.gone.filter((g) => !earlier.some((e) => e.id === g.id)), ...earlier], activeIds);
  const hidden = hiddenNow(src);
  const notShown = hidden.length ? `<p class="hidden-now muted">Not shown now: ${esc(hidden.join(", "))}. ${silent(src.get()).length ? "A receiver does not report." : "This needs a receiver that is not set up."} <a href="#/decoders">See Receivers →</a></p>` : "";
  const now = Date.now() + (s.skew || 0);
  short = shortList(short, heardCount(s, now), now);
  for (const id of openTrains) if (!activeIds.has(id)) openTrains.delete(id);
  // first the bands on the map: they tell which trains have a place on it
  if (lay.map) setTrains(trains, (t) => bandLabel(t, sources));
  const onMap = lay.map ? M.heads : new Map();
  let passing;
  if (activeError) passing = `<div class="body"><p class="muted">fredhub cannot show the trains now. The page tries again automatically.</p><details><summary>Technical details</summary><p class="mono faint">${esc(activeError)}</p></details></div>`;
  else if (!trains.length && parkedButton(s, showParked)) passing = `<div class="body"><p class="muted">Only parked trains are near ${esc(stationName())} now, and they are hidden.</p></div>`;
  else if (!trains.length) {
    // nothing all day: say why (a quiet hour after a train needs no reason)
    const facts = today.length ? null : emptyFacts(() => draw());
    passing = emptyHtml(emptyText(today[0], src), today.length ? [] : trainReasons(src, facts && { ...facts, line: lay.note ? null : line }));
  }
  else if (short.short) passing = shortHtml(trains, src, { fresh: s.fresh, open: openTrains, tech, onMap }) + (full ? "" : notShown);
  else if (full) passing = `<div class="tcs">${trains.map((t) => cardHtml(t, src, { fresh: s.fresh.has(t.id), tech, onMap: onMap.has(t.id) })).join("")}</div>`;
  else passing = tableHtml(trains, src, { fresh: s.fresh })
    + notShown;
  if (!activeError) passing += heldHtml(heldList(s), src);
  if (lay.note) passing += `<p class="live-note">${esc(lay.note)}${RAIL_LINK}</p>`;
  const locos = src.visible("itc") ? locosHtml(s.locos) : "";
  const $ = (id) => el.querySelector(`#${id}`);
  const start = noneSeen(src.get()) && !activeError && !trains.length && !today.length; // a new installation
  $("ln-start").hidden = !start;
  $("ln-grid").hidden = $("ln-earlier-card").hidden = start;
  if (start) $("ln-start-body").innerHTML = startHtml(config.current?.lat != null);
  $("ln-grid").classList.toggle("full", full);
  showLayout(lay, trains);
  // the list is drawn again with each message: the keyboard stays on the train it was on
  const active = document.activeElement?.closest?.("#ln-now .go, #ln-now details.tc > summary");
  const focused = active?.closest(".tc").dataset.id, on = active?.matches(".go") ? ".go" : "summary.hd";
  $("ln-now").innerHTML = passing;
  if (focused) $("ln-now").querySelector(`.tc[data-id="${CSS.escape(focused)}"] ${on}`)?.focus({ preventScroll: true });
  const parked = $("ln-parked"), label = parkedButton(s, showParked);
  parked.hidden = !label;
  parked.previousElementSibling.hidden = !!label; // no room for the two on a phone
  if (parked.textContent !== label) parked.textContent = label;
  $("ln-locos").innerHTML = locos;
  $("ln-locos-card").hidden = !locos;
  $("ln-earlier").innerHTML = today.length ? earlierHtml(today, src) : `<div class="body"><p class="muted">No trains passed earlier today.</p></div>`;
  s.fresh.clear();
  s.changed.clear();
  header(s);
}

/** The map (full view) and the line diagram (ITC live), shown or hidden in place. */
function showLayout(lay, trains) {
  const $ = (id) => el.querySelector(`#${id}`);
  const wrap = $("ln-map");
  wrap.hidden = !lay.map;
  if (lay.map && !mapShown) {
    mapShown = true;
    showMap($("mapslot")).then(draw); // now with the trains on the map
  } else if (lay.map && !mapVisible && M.map) {
    M.map.invalidateSize(); // Leaflet measures again after being hidden
  }
  mapVisible = lay.map;
  const card = $("ln-diagram-card");
  card.hidden = !lay.diagram;
  if (lay.diagram) {
    // more than one line near the receiver: a diagram for each, with its name
    const lines = linesOf(line), one = lines.length < 2;
    $("ln-diagram-sub").innerHTML = one ? esc(diagramSub(line, { flip })) : "";
    $("ln-diagram").innerHTML = lines.map((l) => (one ? "" : `<p class="ld-line"><b>${esc(lineName(l))}</b> <span class="muted">${esc(diagramSub(l, { flip }))}</span></p>`)
      + diagramSvg(l, trains, { label: (t) => diagramLabel(t, sources), flip, stationLabel: stationName(), w: widthFor($("ln-diagram"), { min: 540 }) })
      + `<p class="muted ld-sides">${esc(diagramSides(l))}</p>`).join("");
  }
}

/** Wayside changes come in bursts: draw at most once a second. */
function waysideSoon() {
  if (wsTimer) return;
  wsTimer = setTimeout(() => { wsTimer = null; drawWaysides(); }, 1000);
}
function drawWaysides() {
  if (!onScreen() || whenShown(drawWaysides)) return;
  refreshWaysides();
  draw();
}

/** Between events: drop trains whose leave time or silence window has passed (the hub's next update says so too). */
function tick() {
  if (!onScreen()) return stop();
  const s = live.get();
  const now = Date.now() + (s.skew || 0);
  let dropped = false;
  for (const [id, t] of s.trains) {
    const silent = t.last_ms != null && now - t.last_ms > 10 * 60_000 + 30_000;
    const left = t.leave_ms != null && now > t.leave_ms + 30_000;
    if (silent || left) { s.trains.delete(id); s.gone.unshift(t); dropped = true; }
  }
  if (dropped || s.trains.size) draw();
}

export async function renderLive(page) {
  stop();
  el = page;
  el.dataset.page = "live";
  el.className = "stack";
  await load();
  if (!page.isConnected) return; // another page is open now
  const s = live.get();
  s.skew = s.now_ms ? s.now_ms - Date.now() : 0;
  mapShown = mapVisible = false;
  short = null;
  el.innerHTML = `
    <section class="card" id="ln-start" hidden><header>Start here</header><div id="ln-start-body"></div></section>
    <div class="live-grid" id="ln-grid">
      <div class="live-map" id="ln-map" hidden><div id="mapslot"></div>${signalKey(undefined, MILEPOST_KEY + CROSSING_KEY)}</div>
      <section class="card live-now"><header>Trains now <span class="right"><span class="auto">This list changes automatically.</span><button type="button" class="ld-flip" id="ln-parked" hidden></button></span></header><div id="ln-now"></div></section>
    </div>
    <section class="card strip-card" id="ln-diagram-card" hidden><header>Track diagram <span class="muted sub" id="ln-diagram-sub"></span>
      <span class="right"><button type="button" class="ld-flip"${tip("Change the left end and the right end of the diagram.", { link: true })}>⇄ Reverse</button></span></header>
      <div class="body"><div id="ln-diagram"></div>${signalKey()}</div></section>
    <section class="card" id="ln-locos-card" hidden><header>Locomotives, train unknown</header><div id="ln-locos"></div></section>
    <section class="card" id="ln-earlier-card"><header>Earlier today <span class="right"><a href="#/trains">All trains →</a></span></header><div id="ln-earlier"></div></section>
    ${LEGEND}`;
  el.querySelector("#ln-parked").addEventListener("click", () => {
    showParked = !showParked;
    localStorage.setItem("fredhub-live-parked", showParked ? "1" : "0");
    draw();
  });
  el.querySelector("#ln-diagram-card .ld-flip").addEventListener("click", () => {
    flip = !flip;
    localStorage.setItem("fredhub-diagram-flip", flip ? "1" : "0");
    draw();
  });
  el.querySelector("#ln-now").addEventListener("click", (e) => {
    const go = e.target.closest(".go");
    if (!go) return;
    e.preventDefault(); // on a line of the short list: the card stays as it is
    goToTrain(Number(go.dataset.id));
  });
  // the choice is kept, and holds for every card (they are drawn again with each message)
  el.addEventListener("toggle", (e) => {
    if (e.target.matches?.("details.tc")) {
      const id = Number(e.target.dataset.id);
      if (e.target.open) openTrains.add(id); else openTrains.delete(id);
      return;
    }
    if (!e.target.matches?.("details.tech") || e.target.open === tech) return;
    tech = e.target.open;
    localStorage.setItem("fredhub-live-tech", tech ? "1" : "0");
    el.querySelectorAll("details.tech").forEach((d) => { d.open = tech; });
  }, true);
  draw();
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind === "wayside") { if (linesOf(line).some((l) => applyWayside(l, m))) waysideSoon(); return; }
    const st = live.get();
    if (applyLive(st, m)) {
      if (m.kind === "train" && m.event === "leave" && m.record && !onlyVisits(m.record)) {
        earlier = earlier.filter((e) => e.id !== m.id);
      }
      draw();
    }
    if (m.kind === "loco") refetch.soon(10_000);
  }));
  // after a reconnect the events in between are lost: load again
  unsub.push(onReconnect(async () => {
    if (!onScreen()) return;
    refetch.stop();
    await load().catch(() => {});
    draw();
  }));
  // the records of earlier today change after the page loaded (the model's updates join parts
  // and replace records): load them again every minute, so no replaced record lingers
  unsub.push(every(async () => {
    if (!onScreen()) return;
    const t = await api("api/trains?hours=24").catch(() => null);
    if (t?.trains && onScreen()) { earlier = t.trains; draw(); }
  }, 60_000, { reloads: true }));
  // the line data changes only with an import; its wayside states come with the events
  unsub.push(every(async () => { if (onScreen()) { await loadLine(); draw(); } }, 5 * 60_000, { reloads: true }));
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onWidth(draw));
  unsub.push(every(tick, 5_000));
  fetchTracks();
  unsub.push(every(fetchTracks, 60_000));
}
