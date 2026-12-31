// The Live page's map (0.14.0 restyle, docs/technical/web-ui.md "Map styling"): muted base tiles or
// satellite imagery, OSM rail thin, the station's line thick, waysides as two halves (signals
// facing each way, by aspect), ITC bases with their ping, the station, and each active train as
// a band from rear to head with an arrow and a label. One long-lived Leaflet map, moved into the
// page's slot (showMap) and parked when the page goes.
import { addCreditsToggle } from "./map-credits.js";
import { doubleTapZoom } from "./double-tap.js";
import { HOME_ZOOM, addHomeButton } from "./map-home.js";
import { sources, config } from "./store.js";
import { api, onReconnect } from "./api.js";
import { every } from "./hidden.js";
import { loadTracks } from "./tracks.js";
import { CROSSING_CREDIT, CROSSING_KEY, coveredHtml, crossingsOn, crossingsUnder, drawCrossings, keepCrossings, selectCrossings, sizeCrossings } from "./crossings.js";
import { MILEPOST_CREDIT, MILEPOST_KEY, keepMileposts, milepostSigns, milepostsOn } from "./mileposts.js";
import { esc, num, ago, fmtHm as clock, hasStationLabel, stationName } from "./fmt.js";
import { SIGNALS, count, signalLabel } from "./words.js";

/** The hub settings (/api/config), as the shell last read them. */
const cfg = new Proxy({}, { get: (_, k) => config.current?.[k] });
import { linePoints, railPoints, bandPoints, trainSpan, headBearing, sideAspect, hasLine, linesOf, trainsOn, siteName, trainsFor, MAP_KEY, MAP_KEY_BASE } from "./line-view.js";

// ---- map ----
export const TILES = {
  carto: {
    name: "CARTO", maxNativeZoom: 20,
    light: ["https://basemaps.cartocdn.com/rastertiles/light_all/{z}/{x}/{y}{r}.png?key={key}"],
    dark: ["https://basemaps.cartocdn.com/rastertiles/dark_all/{z}/{x}/{y}{r}.png?key={key}"],
    needsKey: true,
    attribution: '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors &copy; <a href="https://carto.com/attributions">CARTO</a>',
  },
  osm: {
    name: "OpenStreetMap", maxNativeZoom: 19,
    light: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"],
    dark: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"], darkFilter: true,
    attribution: '&copy; <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors',
  },
  esri: {
    name: "Esri gray", maxNativeZoom: 16,
    light: ["https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Base/MapServer/tile/{z}/{y}/{x}",
            "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Reference/MapServer/tile/{z}/{y}/{x}"],
    dark: ["https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer/tile/{z}/{y}/{x}",
           "https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Reference/MapServer/tile/{z}/{y}/{x}"],
    attribution: 'Tiles &copy; <a href="https://www.esri.com/">Esri</a> &mdash; Esri, HERE, Garmin, &copy; OpenStreetMap contributors, and the GIS User Community',
  },
};
/** Satellite imagery (the "Satellite" button). */
export const SATELLITE = {
  name: "Satellite", maxNativeZoom: 18,
  url: "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}",
  attribution: 'Imagery &copy; <a href="https://www.esri.com/">Esri</a>, Maxar, Earthstar Geographics, and the GIS User Community',
};
export const M = { map: null, heads: new Map(), groups: {}, kind: null, note: "", notes: {}, line: null, sat: false };
export const baseKinds = () => Object.keys(TILES).filter((k) => !TILES[k].needsKey || cfg.carto_key);
export const isDark = () => document.documentElement.dataset.dark === "1";
export const $mapbox = document.getElementById("mapbox");

export function fillBase(kind) {
  const T = TILES[kind], g = M.groups[kind], dark = isDark();
  g.clearLayers();
  (dark ? T.dark : T.light).forEach((url) => g.addLayer(L.tileLayer(url, {
    maxZoom: 19, maxNativeZoom: T.maxNativeZoom, attribution: T.attribution, key: encodeURIComponent(cfg.carto_key || ""),
    className: dark && T.darkFilter ? "tiles-dark" : "",
  })));
}

export async function initMap() {
  const map = L.map($mapbox, { zoomControl: true }).setView([cfg.lat, cfg.lon], HOME_ZOOM);
  M.map = map;
  addHomeButton(L, map, () => [cfg.lat, cfg.lon], () => !reducedMotion.matches);
  // a small map has no room for a box beside the buttons: they hide while a box is open
  map.on("popupopen popupclose", (e) => map.getContainer().classList.toggle("box-open", e.type === "popupopen" && map.getSize().x <= 500));
  // CARTO tiles need a key (FREDHUB_CARTO_KEY); without one they are watermarked, so not offered
  for (const k of baseKinds()) { M.groups[k] = L.layerGroup(); fillBase(k); }
  const saved = localStorage.getItem("fredhub-tiles");
  M.kind = baseKinds().includes(saved) ? saved : baseKinds().includes(cfg.map_tiles) ? cfg.map_tiles : "osm";
  M.satLayer = L.tileLayer(SATELLITE.url, { maxZoom: 19, maxNativeZoom: SATELLITE.maxNativeZoom, attribution: SATELLITE.attribution });
  M.sat = localStorage.getItem("fredhub-satellite") === "1";
  (M.sat ? M.satLayer : M.groups[M.kind]).addTo(map);
  map.createPane("rail").style.zIndex = 405;
  Object.assign(map.createPane("crossings").style, { zIndex: 406, pointerEvents: "none" }); // a canvas: what is under it stays selectable
  map.createPane("bands").style.zIndex = 420;
  Object.assign(map.createPane("mileposts").style, { zIndex: 410, pointerEvents: "none" });
  M.crossings = L.layerGroup([], { attribution: CROSSING_CREDIT });
  M.crossOn = crossingsOn();
  selectCrossings(L, map, shownCrossings);
  map.on("zoomend", () => sizeCrossings(M.crossings, map.getZoom()));
  M.mileposts = L.layerGroup([], { attribution: MILEPOST_CREDIT });
  M.mpOn = milepostsOn();
  M.drawMileposts = milepostSigns(L, map, M.mileposts, () => (M.mpOn && M.mpList) || [], () => signalPlaces(), "mileposts");
  doubleTapZoom(L, map);
  if (M.crossOn) showCrossings();
  if (M.mpOn) showMileposts();
  M.rail = L.layerGroup().addTo(map);
  M.monitored = L.layerGroup().addTo(map);
  M.beacons = L.layerGroup().addTo(map);
  M.waysides = L.layerGroup().addTo(map);
  M.trains = L.layerGroup().addTo(map);
  M.basesOn = localStorage.getItem("fredhub-bases") === "1";
  if (!M.basesOn) M.beacons.remove();
  addControls(map);
  addCreditsToggle(map, L);
  const station = L.divIcon({ className: "station-mk", html: "<i></i>", iconSize: [16, 16] });
  L.marker([cfg.lat, cfg.lon], { icon: station, keyboard: false, zIndexOffset: 500 }).addTo(map)
    .bindTooltip(esc(hasStationLabel() ? stationName() : "Receiver"), { permanent: true, direction: "right", offset: [8, 0], className: "station-lbl" });
  if (M.line) setLine(M.line);
  if (M.pendingTrains) setTrains(M.pendingTrains, M.trainLabel);
  loadBeacons();
  loadWaysides();
  every(loadWaysides, 30000);
  onReconnect(loadBeacons);
  try { drawTracks(await loadTracks()); } catch (_) { setNote("The rail lines are not on the map yet. fredhub tries again automatically."); }
}

/** OpenStreetMap track kinds in words. */
const TRACK = { main: "Main line", branch: "Branch line", industrial: "Industrial track", siding: "Siding", yard: "Yard track", spur: "Side track", crossover: "Crossover" };

const shownCrossings = () => (M.crossOn && M.crossList) || [];
/** A signal marker can cover the dot of a crossing: buttons for the box of the signal. */
function crossingsAt(w) {
  const px = (x) => M.map.latLngToContainerPoint([x.lat, x.lon]);
  return coveredHtml(crossingsUnder(shownCrossings(), px(w), px));
}

/** The box of a signal is longer than a small map: then the box scrolls. */
const boxSize = () => ({ maxHeight: Math.max(160, M.map.getSize().y - 50) });

/** The crossings layer, on. The hub can still be waiting for the list: then the next look, a minute later, asks again. */
async function showCrossings() {
  M.crossings.addTo(M.map);
  if (M.crossList) return;
  try {
    M.crossList = (await api("api/crossings")).crossings;
    drawCrossings(L, M.crossings, M.crossList, "crossings", M.map.getZoom());
  } catch (_) { /* see the note */ }
  if (M.crossOn) setNote(!M.crossList ? "The rail crossings are not on the map yet. fredhub tries again automatically." : M.crossList.length ? "" : "The inventory has no open public rail crossings near here.", "crossings");
}
/** The [lat, lon] of each signal site on the map. */
const signalPlaces = () => M.waysides.getLayers().map((l) => l.getLatLng()).map((p) => [p.lat, p.lng]);
/** The signal sites on the map were drawn again: when their places changed, the signs of the mileposts move out of their way. */
function signalsDrawn() {
  const key = signalPlaces().join(" ");
  if (key !== M.signalKey) { M.signalKey = key; M.drawMileposts(); }
}
/** The mileposts layer, on; as for the crossings. */
async function showMileposts() {
  M.mileposts.addTo(M.map);
  try { M.mpList ||= (await api("api/mileposts")).mileposts; } catch (_) { /* see the note */ }
  M.drawMileposts();
  if (M.mpOn) setNote(!M.mpList ? "The mile markers are not on the map yet. fredhub tries again automatically." : M.mpList.length ? "" : "There are no mile markers for this area.", "mileposts");
}
every(() => { if (M.map && M.crossOn && !M.crossList) showCrossings(); if (M.map && M.mpOn && !M.mpList) showMileposts(); }, 60000);

/** A problem with the railway lines, the crossings or the mileposts, under the map; empty when there is none. */
function setNote(text, of = "rail") {
  M.notes[of] = text;
  text = M.note = [M.notes.rail, M.notes.crossings, M.notes.mileposts].filter(Boolean).join(" ");
  document.querySelectorAll(".mapnote").forEach((el) => { el.textContent = text; });
}

/** Draw the railway lines (an /api/tracks response), once; before the map exists there is nothing to do. */
export function drawTracks(t) {
  if (!M.map || M.railLines) return;
  // OSM rail thin and muted; the station's line (from the line data) is drawn over it. One shape for all
  // tracks with the same label: a large city has more than 9,000 tracks, and one shape for each stops the page
  const byLabel = new Map();
  for (const l of t.lines) {
    const label = [l.name, TRACK[l.service] || TRACK[l.usage] || ""].filter(Boolean).join(" · ") || "Rail line";
    if (byLabel.has(label)) byLabel.get(label).push(l.coords); else byLabel.set(label, [l.coords]);
  }
  for (const [label, coords] of byLabel) {
    // sticky: the label is at the pointer, not at the middle of the shape
    L.polyline(coords, { className: "osm-rail", weight: 1.6, pane: "rail", interactive: true })
      .bindTooltip(esc(label), { sticky: true, className: "rail-lbl" }).addTo(M.rail);
  }
  M.railLines = t.lines;
  if (M.line) setLine(M.line);
  if (M.pendingTrains) setTrains(M.pendingTrains, M.trainLabel);
  // dashed: from the station to the nearest main line, and to the nearest track if that is another one
  const near = [t.nearest_main, t.nearest?.line_id !== t.nearest_main?.line_id ? t.nearest : null].filter(Boolean);
  for (const n of near) {
    L.polyline([[cfg.lat, cfg.lon], n.point], { className: "station-link", dashArray: "4 5", weight: 1.5 }).addTo(M.map);
  }
  setNote(near.length ? "" : `No rail line within ${t.radius_m / 1000} km of ${stationName()}.`);
}

// ITC beacons: a fixed symbol per base station; each captured beacon sends out one ring.
export const BEACON_STALE_MS = 5 * 60000;
export const beacons = new Map();       // base id -> { marker, data }
export const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
export const BEACON_SVG = '<svg viewBox="0 0 20 20" aria-hidden="true"><circle class="disc" cx="10" cy="10" r="9"/><circle class="dot" cx="10" cy="10" r="2"/><path d="M6.8 6.8a4.5 4.5 0 0 0 0 6.4M13.2 6.8a4.5 4.5 0 0 1 0 6.4"/></svg>';

export function beaconPopup(b) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  return `<b>Radio tower <span class="mono">${esc(b.base_id)}</span></b><dl class="kv beacon-kv">
    ${row("Last heard", `${ago(b.last_ms)} (${clock(b.last_ms)})`)}${row("ID messages", esc(b.beacons))}
    ${row("Channel of the tower", esc(b.local_channel ?? "—"))}${row("Heard on channel", esc(b.channel ?? "—"))}${row("Traffic level (estimated)", esc(b.util_raw ?? "—"))}
    ${row("Position", `${num(b.lat, 5)}, ${num(b.lon, 5)}`)}</dl>`;
}
export function dimStale(x) {
  const el = x.marker.getElement();
  if (el) el.classList.toggle("stale", Date.now() - x.data.last_ms > BEACON_STALE_MS);
}
export function putBeacon(b) {
  let x = beacons.get(b.base_id);
  if (!x) {
    const icon = L.divIcon({ className: "beacon", html: BEACON_SVG, iconSize: [20, 20] });
    x = { data: b, marker: L.marker([b.lat, b.lon], { icon, title: `Radio tower ${b.base_id}`, alt: `Radio tower ${b.base_id}` }) };
    x.marker.bindPopup(() => beaconPopup(x.data)).on("add", () => dimStale(x)).addTo(M.beacons);
    beacons.set(b.base_id, x);
    if (beacons.size === 1) addBeaconButton();
  } else if (b.last_ms >= x.data.last_ms) {
    if (b.lat !== x.data.lat || b.lon !== x.data.lon) x.marker.setLatLng([b.lat, b.lon]);
    x.data = b;
    if (x.marker.isPopupOpen()) x.marker.getPopup().update();
  }
  dimStale(x);
  return x;
}
export function ping(x) {
  const el = x.marker.getElement();
  // not drawn: no ring (animations would pile up and all play when the map comes back)
  if (!el || !el.offsetParent || document.hidden) return;
  const ring = document.createElement("i");
  ring.className = reducedMotion.matches ? "ring still" : "ring";
  el.appendChild(ring);
  setTimeout(() => ring.remove(), 2600);
}
export function addBeaconButton() {
  const c = L.control({ position: "topleft" });
  c.onAdd = () => {
    const div = L.DomUtil.create("div", "leaflet-bar"), a = L.DomUtil.create("a", "beacon-fit", div);
    a.href = "#"; a.title = "Show all radio towers"; a.setAttribute("role", "button"); a.setAttribute("aria-label", a.title);
    a.innerHTML = BEACON_SVG;
    L.DomEvent.disableClickPropagation(div);
    L.DomEvent.on(a, "click", (e) => {
      L.DomEvent.preventDefault(e);
      if (!M.basesOn) M.layers.querySelector('[data-k="bases"]').click();
      M.map.fitBounds([[cfg.lat, cfg.lon], ...[...beacons.values()].map((x) => x.marker.getLatLng())], { padding: [40, 40] });
    });
    return div;
  };
  c.addTo(M.map);
}
export async function loadBeacons() {
  try { (await api("api/itc")).bases.forEach(putBeacon); } catch (_) {}
}
/** A beacon arrived (m.ping: it was sent just now). Before the map exists there is nothing to draw: it loads the list itself. */
export function onLiveBeacon(m) {
  if (!M.map) return;
  const x = putBeacon(m.base);
  if (m.ping) ping(x);
}
every(() => beacons.forEach(dimStale), 30000);

// ITC waysides: a point per wayside with an imported position, coloured by its current state.
// Hidden while no ITC decoder is live (the state would be old).
export const WS_STATES = {
  proceed: ["#16a34a", "Clear or caution"],
  restricting: ["#d97706", SIGNALS.restricting.label],
  stop: ["#dc2626", SIGNALS.stop.label],
  dark: ["#64748b", SIGNALS.dark.label],
  unknown: ["#a855f7", SIGNALS.unknown.label],
  none: ["#94a3b8", SIGNALS.none.label],
};
export function wsState(w) {
  if (!w.status) return "none";
  const a = (w.devices || []).filter((d) => d.device === "signal").map((d) => d.aspect || "");
  if (!a.length) return "unknown";
  if (a.some((x) => ["clear", "approach", "middle", "diverging"].includes(x))) return "proceed";
  if (a.includes("restricting")) return "restricting";
  if (a.includes("stop")) return "stop";
  if (a.every((x) => x === "dark")) return "dark";
  return "unknown";
}
/** Switch position in words. */
const SWITCH = { normal: "Main route", reverse: "Other route", in_transit: "Moves now", transit: "Moves now" };
export function wsPopup(w, line = M.line?.line) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  // the line response has signals and switches with their direction; the list of sites has devices
  const sw = w.switches || (w.devices || []).filter((d) => d.device === "switch");
  const sig = w.signals || (w.devices || []).filter((d) => d.device === "signal");
  const devs = [
    ...sig.map((d, i) => row(`Signal ${d.n ?? i + 1}`, `<b>${d.code == null && !d.aspect ? SIGNALS.none.label : signalLabel(d.aspect)}</b>${d.facing && line ? ` <span class="muted">for ${esc(trainsFor(line, d.facing))}</span>` : ""}`)),
    ...sw.map((d, i) => row(`Switch ${d.n ?? i + 1}`, `<b>${SWITCH[d.state] || SIGNALS.unknown.label}</b>`)),
  ];
  return `<b>${esc(siteName(w))}</b><dl class="kv beacon-kv">
    ${devs.join("") || row("Signals", SIGNALS.none.label)}
    ${row("Last change", w.since_ms ? `${ago(w.since_ms)} (${clock(w.since_ms)})` : "No data")}
    ${row("Mile marker", w.milepost != null ? `${esc(num(w.milepost, 1))}${w.subdivision ? ` · ${esc(w.subdivision)}` : ""}` : "No data")}
    ${row("Equipment", `${count(sw.length, "switch", "switches")}, ${count(sig.length, "signal")}`)}
    ${row("Last heard", w.last_ms ? `${ago(w.last_ms)} (${clock(w.last_ms)})` : "Not heard")}</dl><a href="#/wayside/${encodeURIComponent(w.wiu)}">Signal site →</a>`;
}
export async function loadWaysides() {
  if (!M.map) return;
  // the state of a wayside is only current while ITC is live (the source rule, js/sources.js)
  if (!sources.isLive("itc")) { M.waysides.clearLayers(); signalsDrawn(); return; }
  // with the station's line, the Live page draws its waysides (two halves, setLine)
  if (hasLine(M.line)) { drawLineWaysides(); return; }
  let w;
  try { w = await api("api/itc/waysides"); } catch (_) { return; }
  M.waysides.clearLayers();
  for (const x of w.waysides) {
    if (x.lat == null || x.lon == null) continue;
    const st = wsState(x), [color, what] = WS_STATES[st];
    L.circleMarker([x.lat, x.lon], { radius: 6, color: "#111827", weight: 1, fillColor: color, fillOpacity: st === "none" ? 0.3 : 0.95 })
      .bindTooltip(`${esc(siteName(x))} · ${what}`).bindPopup(() => wsPopup(x) + crossingsAt(x), boxSize()).addTo(M.waysides);
  }
  signalsDrawn();
}

// ---- controls: Map / Satellite on the map, Radio towers, Mileposts and Rail crossings under it, a compact aspect legend
const seg = (...buttons) => `<span class="seg">${buttons.map(([k, t]) => `<button type="button" data-k="${k}">${t}</button>`).join("")}</span>`;
/** Give the buttons of `div` their state now and after each click. `on[k]()`: is it on, `click[k]()`: change it. */
function wireButtons(div, on, click) {
  const sync = () => div.querySelectorAll("[data-k]").forEach((b) => {
    b.classList.toggle("on", on[b.dataset.k]());
    b.setAttribute("aria-pressed", String(on[b.dataset.k]()));
  });
  div.addEventListener("click", (e) => { const f = click[e.target?.dataset?.k]; if (f) { f(); sync(); } });
  sync();
}
function setSatellite(map, sat) {
  if (sat === M.sat) return;
  M.sat = sat;
  localStorage.setItem("fredhub-satellite", sat ? "1" : "0");
  if (sat) { M.groups[M.kind].remove(); M.satLayer.addTo(map); } else { M.satLayer.remove(); M.groups[M.kind].addTo(map); }
}
/** The buttons for the layers. They are not on the map, where they cover much of it on a phone. */
function layerButtons(map) {
  const div = document.createElement("div");
  div.className = "map-ctl below";
  div.innerHTML = seg(["bases", "Radio towers"]) + seg(["mp", "Mile markers"]) + seg(["cross", "Rail crossings"]);
  const inKey = () => { // their entries in the key
    map.getContainer().classList.toggle("with-crossings", M.crossOn);
    map.getContainer().classList.toggle("with-mileposts", M.mpOn);
  };
  wireButtons(div, { bases: () => M.basesOn, mp: () => M.mpOn, cross: () => M.crossOn }, {
    bases() {
      M.basesOn = !M.basesOn;
      localStorage.setItem("fredhub-bases", M.basesOn ? "1" : "0");
      if (M.basesOn) M.beacons.addTo(map); else M.beacons.remove();
    },
    mp() {
      M.mpOn = !M.mpOn;
      keepMileposts(M.mpOn);
      if (M.mpOn) showMileposts(); else { M.mileposts.remove(); setNote("", "mileposts"); }
      inKey();
    },
    cross() {
      M.crossOn = !M.crossOn;
      keepCrossings(M.crossOn);
      if (M.crossOn) showCrossings(); else { M.crossings.remove(); setNote("", "crossings"); }
      inKey();
    },
  });
  inKey();
  return div;
}
function addControls(map) {
  const c = L.control({ position: "topright" });
  c.onAdd = () => {
    const div = L.DomUtil.create("div", "map-ctl");
    div.innerHTML = seg(["map", "Map"], ["sat", "Satellite"]);
    L.DomEvent.disableClickPropagation(div);
    wireButtons(div, { map: () => !M.sat, sat: () => M.sat }, { map: () => setSatellite(map, false), sat: () => setSatellite(map, true) });
    return div;
  };
  c.addTo(map);
  M.layers = layerButtons(map);
  $mapbox.after(M.layers);
  const k = L.control({ position: "bottomleft" });
  k.onAdd = () => {
    const div = L.DomUtil.create("div", "map-key");
    div.innerHTML = MAP_KEY.map(([c, t]) => `<span><i class="asp ${c}"></i> ${t}</span>`).join("") + `<span class="k-base">◉ ${MAP_KEY_BASE}</span>${MILEPOST_KEY}${CROSSING_KEY}`;
    return div;
  };
  k.addTo(map);
}

// ---- the station's line (A7): the monitored line and its waysides as two halves
export function wsIcon(w) {
  const r = sideAspect(w, "rising"), f = sideAspect(w, "falling");
  const half = (c, pos) => `<i class="h ${pos} asp ${c || "none"}"></i>`;
  return L.divIcon({ className: "wsym", html: half(r, "up") + half(f, "dn"), iconSize: [12, 24] });
}
function drawLineWaysides() {
  M.waysides.clearLayers();
  for (const { line, waysides } of linesOf(M.line)) {
    const sides = `Upper half: signals for ${trainsFor(line, "rising")}. Lower half: signals for ${trainsFor(line, "falling")}.`;
    for (const w of waysides) {
      if (w.lat == null || w.lon == null) continue;
      L.marker([w.lat, w.lon], { icon: wsIcon(w), alt: siteName(w), keyboard: false })
        .bindTooltip(`<b>${esc(siteName(w))}</b><br>${esc(sides)}`, { className: "ws-lbl" }).bindPopup(() => wsPopup(w, line) + crossingsAt(w), boxSize()).addTo(M.waysides);
    }
  }
  signalsDrawn();
}
/** The station's lines (a /api/itc/line response, with `more`): drawn now, or when the map is made. */
export function setLine(line) {
  M.line = line;
  if (!M.map) return;
  M.monitored.clearLayers();
  if (!hasLine(line)) { M.pts = null; loadWaysides(); return; }
  // along the OSM rail once /api/tracks is in (#5), else straight between the waysides
  M.pts = linesOf(line).map((l) => railPoints(linePoints(l), M.railLines));
  for (const line of M.pts) {
    const pts = line.map((p) => [p.lat, p.lon]);
    if (pts.length >= 2) L.polyline(pts, { className: "mon-line", weight: 4, pane: "rail", interactive: false }).addTo(M.monitored);
  }
  if (sources.isLive("itc")) drawLineWaysides(); else { M.waysides.clearLayers(); signalsDrawn(); }
}
/** A wayside changed (already applied to M.line): redraw its symbol. */
export function refreshWaysides() { if (M.map && hasLine(M.line) && sources.isLive("itc")) drawLineWaysides(); }

/** Active trains as bands from rear to head; `label(t)` gives the text card ("◀ XR 4417 +3"). */
export function setTrains(trains, label = () => "") {
  M.pendingTrains = trains;
  M.trainLabel = label || M.trainLabel || (() => "");
  M.heads.clear();
  if (!M.map || !hasLine(M.line)) return;
  M.trains.clearLayers();
  linesOf(M.line).forEach((l, i) => drawBands(trainsOn(l, trains), M.pts?.[i] || linePoints(l)));
}
function drawBands(trains, pts) {
  for (const t of trains) {
    const s = trainSpan(t);
    if (!s) continue;
    const band = bandPoints(pts, s);
    if (band.length < 2) continue;
    const cls = `band st-${t.state || "heard"}${s.stub ? " stub" : ""}`;
    L.polyline(band, { className: cls, weight: 9, lineCap: "round", lineJoin: "round", pane: "bands", interactive: false }).addTo(M.trains);
    const head = band[band.length - 1];
    if (!M.heads.has(t.id)) M.heads.set(t.id, head); // the nearest line comes first
    const icon = L.divIcon({ className: `band-head st-${t.state || "heard"}`, html: `<i style="transform:rotate(${headBearing(pts, s).toFixed(0)}deg)"></i>`, iconSize: [18, 18] });
    const txt = M.trainLabel(t);
    const m = L.marker(head, { icon, keyboard: false, interactive: true, zIndexOffset: 800 }).addTo(M.trains);
    if (txt) m.bindTooltip(esc(txt), { permanent: true, direction: s.rising ? "right" : "left", offset: [s.rising ? 10 : -10, 0], className: `band-lbl st-${t.state || "heard"}` });
    m.on("click", () => { location.hash = `#/train/${t.id}`; });
  }
}

/** Center the map on the front of a train that is drawn (M.heads), and bring the map on the screen. The zoom stays. */
export function goToTrain(id) {
  const head = M.heads.get(id);
  if (!M.map || !head) return;
  const animate = !reducedMotion.matches;
  M.map.closePopup();
  M.map.setView(head, M.map.getZoom(), { animate });
  $mapbox.scrollIntoView({ block: "nearest", behavior: animate ? "smooth" : "auto" });
}

/** Put the (single, long-lived) map into `slot` on the Live page. */
export async function showMap(slot) {
  if (!slot) return;
  if (!cfg.map) {
    slot.innerHTML = `<section class="card placeholder"><div class="body">No map. ${cfg.lat == null ? "The position of the receiver is not configured." : "The map is off in the configuration."}</div></section>`;
    return;
  }
  slot.appendChild($mapbox);
  if (M.layers) slot.appendChild(M.layers);
  $mapbox.classList.remove("hidden");
  const note = document.createElement("div");
  note.className = "mapnote";
  note.textContent = M.note;
  slot.appendChild(note);
  if (!M.map) await initMap();
  M.map.invalidateSize();
}
export function parkMap() {
  if ($mapbox.parentElement !== document.body) { document.body.appendChild($mapbox); $mapbox.classList.add("hidden"); }
}


// the base tiles follow the theme
window.addEventListener("fredhub:theme", () => { if (M.map) baseKinds().forEach(fillBase); });
// waysides appear or go when ITC comes or goes
let itcWas = null;
sources.subscribe(() => {
  const now = sources.isLive("itc");
  if (now !== itcWas) { itcWas = now; if (M.map) loadWaysides(); }
});
