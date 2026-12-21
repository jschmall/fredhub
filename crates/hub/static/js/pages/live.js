// Live (#/): trains approaching, passing and just passed, locomotives on no train, and the
// trains of earlier today (docs/ui-design.md, "Live"). Full view (ITC, EOT and HOT live, and the
// station's line imported): the map with train bands beside the train cards. Table view
// otherwise: "Passing now" as a table. The line diagram shows whenever ITC is live (open
// question 2). The layout follows the live sources in place: a decoder that goes down switches
// the page to the table view without a reload. Data: /api/trains/active, /api/trains?hours=24
// and /api/itc/line at start and on each socket (re)connect, then `train`, `loco`, `wayside` and
// frame events; a tick drops trains whose time is up when no event says so. Earlier today is
// loaded again every minute.

import { api, onLive, onLiveState } from "../api.js";
import { esc, LEGEND } from "../fmt.js";
import { config, sources, live } from "../store.js";
import { showMap, drawTracks, setLine, setTrains, refreshWaysides, M } from "../map.js";
import { tracks, loadTracks } from "../tracks.js";
import {
  fromActive, applyLive, trainList, heldList, heldHtml, counts, cardHtml, tableHtml, locosHtml, earlierToday, earlierHtml,
  emptyText, hiddenNow, onlyVisits, bandLabel, diagramLabel, liveTitle,
} from "../live-model.js";
import { layout, diagramSvg, diagramSub, applyWayside } from "../line-view.js";

let el = null; // the page element while Live is on screen
let unsub = [];
let earlier = []; // /api/trains records (last 24 h)
let activeError = null; // why /api/trains/active failed, if it did
let tickTimer = null;
let refetchTimer = null;
let lineTimer = null;
let earlierTimer = null;
let tracksTimer = null;
let wsTimer = null;
let line = null; // /api/itc/line
let mapShown = false; // the map has been put in its slot (it stays there, hidden in table view)
let mapVisible = false;
let flip = localStorage.getItem("fredhub-diagram-flip") === "1";

const onScreen = () => el && el.isConnected && el.dataset.page === "live";

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  clearInterval(tickTimer);
  clearTimeout(refetchTimer);
  clearInterval(lineTimer);
  clearInterval(earlierTimer);
  clearInterval(tracksTimer);
  clearTimeout(wsTimer);
  tickTimer = refetchTimer = lineTimer = earlierTimer = tracksTimer = wsTimer = null;
}

async function loadLine() {
  line = await api("api/itc/line").catch((e) => ({ line: null, reason: "error", error: String(e?.message || e), waysides: [] }));
  setLine(line);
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
function refetchSoon(ms = 10_000) {
  if (refetchTimer) return;
  refetchTimer = setTimeout(async () => {
    refetchTimer = null;
    if (!onScreen()) return;
    try {
      const a = await api("api/trains/active");
      const s = live.get();
      s.locos = a.locos || [];
      for (const t of a.trains || []) if (!s.trains.has(t.id)) { s.trains.set(t.id, t); s.fresh.add(t.id); }
      for (const id of [...s.trains.keys()]) if (!(a.trains || []).some((t) => t.id === id)) s.trains.delete(id);
      draw();
    } catch (_) { /* next event or reconnect tries again */ }
  }, ms);
}

function header(s) {
  const c = counts(s);
  const chips = [];
  if (c.passing) chips.push(`<span class="state passing">${c.passing} passing</span>`);
  if (c.approaching) chips.push(`<span class="state approaching">${c.approaching} approaching</span>`);
  if (c.leaving) chips.push(`<span class="state leaving">${c.leaving} leaving</span>`);
  if (c.heard) chips.push(`<span class="state heard">${c.heard} in range</span>`);
  if (c.held && sources.visible("itc")) chips.push(`<span class="state heard" title="wayside tracks not shown: see under Passing now">${c.held} not shown</span>`);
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
  if (!onScreen()) return;
  const s = live.get();
  const src = sources;
  const lay = layout(src, line);
  const full = lay.full;
  const trains = trainList(s);
  const activeIds = new Set(s.trains.keys());
  const today = earlierToday([...s.gone.filter((g) => !earlier.some((e) => e.id === g.id)), ...earlier], activeIds);
  const hidden = hiddenNow(src);
  const label = config.current?.station_label || "station";
  let passing;
  if (activeError) passing = `<div class="body"><p class="muted">Active trains unavailable (${esc(activeError)}).</p></div>`;
  else if (!trains.length) passing = `<div class="body"><p class="muted">${emptyText(today[0], src, label)}</p></div>`;
  else if (full) passing = `<div class="tcs">${trains.map((t) => cardHtml(t, src, { fresh: s.fresh.has(t.id) })).join("")}</div>`;
  else passing = tableHtml(trains, src, { fresh: s.fresh })
    + (hidden.length ? `<p class="hidden-now muted">Hidden now: ${esc(hidden.join(", "))}. <a href="#/decoders">Decoders →</a></p>` : "");
  if (!activeError) passing += heldHtml(heldList(s), src);
  if (lay.note) passing += `<p class="live-note">${esc(lay.note)}</p>`;
  const locos = src.visible("itc") ? locosHtml(s.locos) : "";
  const $ = (id) => el.querySelector(`#${id}`);
  $("ln-grid").classList.toggle("full", full);
  showLayout(lay, trains);
  $("ln-now").innerHTML = passing;
  $("ln-locos").innerHTML = locos;
  $("ln-locos-card").hidden = !locos;
  $("ln-earlier").innerHTML = today.length ? earlierHtml(today, src) : `<div class="body"><p class="muted">No trains earlier today.</p></div>`;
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
    showMap($("mapslot")).then(() => setTrains(trainList(live.get()), (t) => bandLabel(t, sources)));
  } else if (lay.map && !mapVisible && M.map) {
    M.map.invalidateSize(); // Leaflet measures again after being hidden
  }
  mapVisible = lay.map;
  if (lay.map) setTrains(trains, (t) => bandLabel(t, sources));
  const card = $("ln-diagram-card");
  card.hidden = !lay.diagram;
  if (lay.diagram) {
    $("ln-diagram-sub").innerHTML = ` · ${diagramSub(line, { flip })}`;
    $("ln-diagram").innerHTML = diagramSvg(line, trains, {
      label: (t) => diagramLabel(t, sources), flip, stationLabel: config.current?.station_label || "station",
    });
  }
}

/** Wayside changes come in bursts: draw at most once a second. */
function waysideSoon() {
  if (wsTimer) return;
  wsTimer = setTimeout(() => { wsTimer = null; if (onScreen()) { refreshWaysides(); draw(); } }, 1000);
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
  const s = live.get();
  s.skew = s.now_ms ? s.now_ms - Date.now() : 0;
  mapShown = mapVisible = false;
  el.innerHTML = `
    <div class="live-grid" id="ln-grid">
      <div class="live-map" id="ln-map" hidden><div id="mapslot"></div></div>
      <section class="card live-now"><header>Passing now <span class="right">updates live</span></header><div id="ln-now"></div></section>
    </div>
    <section class="card strip-card" id="ln-diagram-card" hidden><header>Line<span class="muted" style="font-weight:400" id="ln-diagram-sub"></span>
      <span class="right"><span class="s itc">ITC</span><button type="button" class="ld-flip" title="Swap the ends of the line diagram">⇄ Flip</button></span></header>
      <div class="body" id="ln-diagram"></div></section>
    <section class="card" id="ln-locos-card" hidden><header>Locomotives heard, not on a train <span class="right"><span class="s itc">ITC</span></span></header><div id="ln-locos"></div></section>
    <section class="card"><header>Earlier today <span class="right"><a href="#/trains">All trains →</a></span></header><div id="ln-earlier"></div></section>
    ${LEGEND}`;
  el.querySelector(".ld-flip").addEventListener("click", () => {
    flip = !flip;
    localStorage.setItem("fredhub-diagram-flip", flip ? "1" : "0");
    draw();
  });
  draw();
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    if (m.kind === "wayside") { if (applyWayside(line, m)) waysideSoon(); return; }
    const st = live.get();
    if (applyLive(st, m)) {
      if (m.kind === "train" && m.event === "leave" && m.record && !onlyVisits(m.record)) {
        earlier = earlier.filter((e) => e.id !== m.id);
      }
      draw();
    }
    if (m.kind === "loco") refetchSoon();
  }));
  // after a reconnect the events in between are lost: load again
  let first = true;
  unsub.push(onLiveState(async (up) => {
    if (first) { first = false; return; }
    if (up && onScreen()) { await load().catch(() => {}); draw(); }
  }));
  // the records of earlier today change after the page loaded (the model's updates join parts
  // and replace records): load them again every minute, so no replaced record lingers
  earlierTimer = setInterval(async () => {
    if (!onScreen()) return;
    const t = await api("api/trains?hours=24").catch(() => null);
    if (t?.trains && onScreen()) { earlier = t.trains; draw(); }
  }, 60_000);
  // the line data changes only with an import; its wayside states come with the events
  lineTimer = setInterval(async () => { if (onScreen()) { await loadLine(); draw(); } }, 5 * 60_000);
  unsub.push(sources.subscribe(() => draw()));
  tickTimer = setInterval(tick, 5_000);
  fetchTracks();
  tracksTimer = setInterval(fetchTracks, 60_000);
}
