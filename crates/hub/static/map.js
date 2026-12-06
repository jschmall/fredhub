"use strict";
// Station, railway lines from OpenStreetMap (cached by the hub) and the nearest track.
const $info = document.getElementById("info");
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const api = async (p) => { const r = await fetch(p); if (!r.ok) throw new Error(`${p}: ${r.status} ${await r.text()}`); return r.json(); };
const km = (m) => (m >= 1000 ? `${(m / 1000).toFixed(2)} km` : `${Math.round(m)} m`) + ` (${(m / 1609.344).toFixed(2)} mi)`;

(async () => {
  const cfg = await api("api/config");
  if (!cfg.map) { $info.textContent = "The map is off: set FREDHUB_LAT and FREDHUB_LON (and leave FREDHUB_MAP on)."; return; }
  const map = L.map("map").setView([cfg.lat, cfg.lon], 13);
  const osm = L.tileLayer("https://tile.openstreetmap.org/{z}/{x}/{y}.png", {
    maxZoom: 19, attribution: '© <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors',
  }).addTo(map);
  const orm = L.tileLayer("https://{s}.tiles.openrailwaymap.org/standard/{z}/{x}/{y}.png", {
    maxZoom: 19, subdomains: "abc", attribution: '<a href="https://www.openrailwaymap.org/">OpenRailwayMap</a> (CC-BY-SA)',
  }).addTo(map);
  L.control.layers({ OpenStreetMap: osm }, { OpenRailwayMap: orm }, { collapsed: false }).addTo(map);
  L.circleMarker([cfg.lat, cfg.lon], { radius: 7, color: "#c2410c", fillOpacity: 0.9 }).addTo(map).bindPopup("Station");

  let t;
  try { t = await api("api/tracks"); } catch (e) { $info.textContent = "Railway lines not fetched yet (the hub retries after a few minutes, then hourly)."; return; }
  const main = L.layerGroup().addTo(map), other = L.layerGroup().addTo(map);
  for (const l of t.lines) {
    const isMain = l.usage === "main" && !l.service;
    L.polyline(l.coords, { color: isMain ? "#2563eb" : "#64748b", weight: isMain ? 4 : 2, opacity: 0.8 })
      .bindTooltip(esc([l.name, l.usage, l.service].filter(Boolean).join(" · ") || "railway")).addTo(isMain ? main : other);
  }
  const lines = [];
  for (const [n, label, color] of [[t.nearest_main, "nearest main line", "#2563eb"], [t.nearest, "nearest track", "#64748b"]]) {
    if (!n || (label === "nearest track" && t.nearest_main && n.line_id === t.nearest_main.line_id)) continue;
    L.polyline([[cfg.lat, cfg.lon], n.point], { color, dashArray: "6 6", weight: 2 }).addTo(map);
    lines.push(`${label}: ${km(n.distance_m)}${n.name ? ` · ${esc(n.name)}` : ""}`);
  }
  const dist = cfg.track_distance_m == null ? "none" : `${km(cfg.track_distance_m)} (${cfg.track_distance_source.replace(/_/g, " ")})`;
  $info.innerHTML = `${lines.join("<br>") || "no railway line within the search radius"}<br>speed estimate uses: ${dist}<br>${t.lines.length} lines within ${t.radius_m / 1000} km, fetched ${new Date(t.fetched_ms).toLocaleDateString()}`;
})().catch((e) => { $info.textContent = e.message; });
