"use strict";
import { sources } from "./store.js";
import { cfg, esc, clock, ago, api, num } from "./legacy/common.js";

// ---- map (dashboard) ----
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
export const M = { map: null, groups: {}, kind: null, note: "" };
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
  const map = L.map($mapbox, { zoomControl: true }).setView([cfg.lat, cfg.lon], 12);
  M.map = map;
  const bases = {};
  // CARTO tiles need a key (FREDHUB_CARTO_KEY); without one they are watermarked, so not offered
  for (const k of baseKinds()) { M.groups[k] = L.layerGroup(); fillBase(k); bases[TILES[k].name] = M.groups[k]; }
  const saved = localStorage.getItem("fredhub-tiles");
  M.kind = baseKinds().includes(saved) ? saved : baseKinds().includes(cfg.map_tiles) ? cfg.map_tiles : "osm";
  M.groups[M.kind].addTo(map);
  const orm = L.tileLayer("https://{s}.tiles.openrailwaymap.org/standard/{z}/{x}/{y}.png", {
    maxZoom: 19, subdomains: "abc", className: "orm-overlay",
    attribution: '<a href="https://www.openrailwaymap.org/">OpenRailwayMap</a> (CC-BY-SA)',
  }).addTo(map);
  const lines = L.layerGroup().addTo(map);
  M.beacons = L.layerGroup().addTo(map);
  M.waysides = L.layerGroup().addTo(map);
  L.control.layers(bases, { OpenRailwayMap: orm, "Nearby lines (OSM data)": lines, "ITC beacons": M.beacons, "ITC waysides": M.waysides }).addTo(map);
  map.on("baselayerchange", (e) => {
    const k = baseKinds().find((x) => M.groups[x] === e.layer);
    if (k) { M.kind = k; localStorage.setItem("fredhub-tiles", k); }
  });
  L.circleMarker([cfg.lat, cfg.lon], { radius: 7, color: "#c2410c", weight: 2, fillOpacity: 0.9 }).addTo(map).bindTooltip(esc(cfg.station_label || "station"));
  loadBeacons();
  loadWaysides();
  setInterval(loadWaysides, 30000);
  let t;
  try { t = await api("api/tracks"); } catch (_) { M.note = "Railway lines not fetched yet (the hub retries after a few minutes, then hourly)."; return; }
  for (const l of t.lines) {
    const main = l.usage === "main" && !l.service;
    L.polyline(l.coords, { color: main ? "#2563eb" : "#64748b", weight: main ? 4 : 2, opacity: main ? 0.55 : 0.45 })
      .bindTooltip(esc([l.name, l.usage, l.service].filter(Boolean).join(" · ") || "railway")).addTo(lines);
  }
  const km = (m) => `${m >= 1000 ? `${(m / 1000).toFixed(2)} km` : `${Math.round(m)} m`} (${(m / 1609.344).toFixed(2)} mi)`;
  const parts = [];
  for (const [n, label] of [[t.nearest_main, "nearest main line"], [t.nearest, "nearest track"]]) {
    if (!n || (label === "nearest track" && t.nearest_main && n.line_id === t.nearest_main.line_id)) continue;
    L.polyline([[cfg.lat, cfg.lon], n.point], { color: "#c2410c", dashArray: "6 6", weight: 2 }).addTo(map);
    parts.push(`${label} ${km(n.distance_m)}${n.name ? ` · ${esc(n.name)}` : ""}`);
  }
  const src = (cfg.track_distance_source || "").replace(/_/g, " ");
  M.note = `${parts.join(" · ") || "no railway line within the search radius"} · speed estimate uses ${cfg.track_distance_m == null ? "no distance" : `${km(cfg.track_distance_m)} (${esc(src)})`} · ${t.lines.length} lines within ${t.radius_m / 1000} km`;
}

// ITC beacons: a fixed symbol per base station; each captured beacon sends out one ring.
export const BEACON_STALE_MS = 5 * 60000;
export const beacons = new Map();       // base id -> { marker, data }
export const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
export const BEACON_SVG = '<svg viewBox="0 0 20 20" aria-hidden="true"><circle class="disc" cx="10" cy="10" r="9"/><circle class="dot" cx="10" cy="10" r="2"/><path d="M6.8 6.8a4.5 4.5 0 0 0 0 6.4M13.2 6.8a4.5 4.5 0 0 1 0 6.4"/></svg>';

export function beaconPopup(b) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  return `<b>ITC base <span class="mono">${esc(b.base_id)}</span></b><dl class="kv beacon-kv">
    ${row("Last heard", `${ago(b.last_ms)} (${clock(b.last_ms)})`)}${row("Beacons", esc(b.beacons))}
    ${row("Own channel", esc(b.local_channel ?? "—"))}${row("Heard on", esc(b.channel ?? "—"))}${row("Utilisation (raw)", esc(b.util_raw ?? "—"))}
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
    x = { data: b, marker: L.marker([b.lat, b.lon], { icon, title: `ITC base ${b.base_id}`, alt: `ITC base ${b.base_id}` }) };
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
    a.href = "#"; a.title = "Show all ITC beacons"; a.setAttribute("role", "button"); a.setAttribute("aria-label", a.title);
    a.innerHTML = BEACON_SVG;
    L.DomEvent.disableClickPropagation(div);
    L.DomEvent.on(a, "click", (e) => {
      L.DomEvent.preventDefault(e);
      M.beacons.addTo(M.map);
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
setInterval(() => beacons.forEach(dimStale), 30000);

// ITC waysides: a point per wayside with an imported position, coloured by its current state.
// Hidden while no ITC decoder is live (the state would be old).
export const WS_STATES = {
  proceed: ["#16a34a", "a signal shows a proceed aspect"],
  restricting: ["#d97706", "a signal at restricting"],
  stop: ["#dc2626", "signals at stop"],
  dark: ["#64748b", "signals dark"],
  unknown: ["#a855f7", "codes without a name, or layout unknown"],
  none: ["#94a3b8", "not heard yet"],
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
export function wsDevice(d) {
  if (d.device === "switch") return `Switch: ${esc((d.state || String(d.bits)).replace("_", " "))}`;
  return `Signal: ${d.aspect ? `${esc(d.aspect)} <span class="muted">(${d.code}, ${esc(d.c || "")})</span>` : `code ${d.code} <span class="muted">(unknown)</span>`}`;
}
export function wsPopup(w) {
  const row = (k, v) => `<dt>${k}</dt><dd>${v}</dd>`;
  const sw = (w.devices || []).filter((d) => d.device === "switch"), sig = (w.devices || []).filter((d) => d.device === "signal");
  const devs = [...sw.map((d, i) => `${i + 1}. ${wsDevice(d)}`), ...sig.map((d, i) => `${i + 1}. ${wsDevice(d)}`)];
  const layout = w.layout ? `${w.layout.switches} switch${w.layout.switches === 1 ? "" : "es"}, ${w.layout.signals} signals (${esc(w.layout_c || "")})` : esc(w.layout_c || "—");
  return `<b>${esc(w.name || "Wayside")}</b> <span class="mono muted">${esc(w.wiu)}</span><dl class="kv beacon-kv">
    ${row("Milepost", w.milepost != null ? `${esc(w.milepost)}${w.subdivision ? ` · ${esc(w.subdivision)}` : ""}` : "—")}
    ${row("Position", `±${w.position_error_m != null ? Math.round(w.position_error_m) : "?"} m${w.position_confidence ? ` · ${esc(w.position_confidence)}` : ""}`)}
    ${row("Layout", layout)}
    ${row("Devices", devs.join("<br>") || esc(w.status || "—"))}
    ${row("Last change", w.since_ms ? `${ago(w.since_ms)} (${clock(w.since_ms)})` : "—")}
    ${row("Last heard", w.last_ms ? `${ago(w.last_ms)} (${clock(w.last_ms)})` : "never")}</dl>`;
}
export async function loadWaysides() {
  if (!M.map) return;
  // the state of a wayside is only current while ITC is live (the source rule, js/sources.js)
  if (!sources.isLive("itc")) { M.waysides.clearLayers(); return; }
  let w;
  try { w = await api("api/itc/waysides"); } catch (_) { return; }
  M.waysides.clearLayers();
  for (const x of w.waysides) {
    if (x.lat == null || x.lon == null) continue;
    const st = wsState(x), [color, what] = WS_STATES[st];
    L.circleMarker([x.lat, x.lon], { radius: 6, color: "#111827", weight: 1, fillColor: color, fillOpacity: st === "none" ? 0.3 : 0.95 })
      .bindTooltip(`${esc(x.name || x.wiu)} · ${what}`).bindPopup(() => wsPopup(x)).addTo(M.waysides);
  }
}

/** Put the (single, long-lived) map into `slot` on the dashboard. */
export async function showMap(slot) {
  if (!slot) return;
  if (!cfg.map) {
    slot.innerHTML = `<section><div class="empty">No map: set <code>FREDHUB_LAT</code> and <code>FREDHUB_LON</code> (and leave <code>FREDHUB_MAP</code> on) to show the railway lines around the station.</div></section>`;
    return;
  }
  slot.appendChild($mapbox);
  $mapbox.classList.remove("hidden");
  const note = document.createElement("div");
  note.className = "mapnote";
  slot.appendChild(note);
  if (!M.map) await initMap();
  M.map.invalidateSize();
  note.innerHTML = M.note;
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
