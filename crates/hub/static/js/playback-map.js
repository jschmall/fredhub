// The map of the Playback page: a Leaflet map of its own (the one of Live shows the state now, and
// loads it again and again). The line, the signal sites and the trains at one time.

import { TILES, baseKinds, isDark } from "./map.js";
import { addCreditsToggle } from "./map-credits.js";
import { doubleTapZoom } from "./double-tap.js";
import { linePoints, railPoints, siteName, trainsFor } from "./line-view.js";
import { esc, stationName } from "./fmt.js";
import { SIGNALS } from "./words.js";
import { loadTracks } from "./tracks.js";
import { config } from "./store.js";
import { onMap, signalsAt, trainLabel } from "./playback-model.js";

/** Make the map in `slot`. `draw(p, now, t)` shows one time; `fits(place)` tells if it can show a place. */
export function playbackMap(slot, p) {
  const cfg = config.current || {};
  const map = L.map(slot, { zoomControl: true, zoomAnimation: false });
  const tiles = L.layerGroup().addTo(map);
  const saved = localStorage.getItem("fredhub-tiles");
  const kind = [saved, cfg.map_tiles, "osm"].find((k) => baseKinds().includes(k));
  const fill = () => {
    const T = TILES[kind], dark = isDark();
    tiles.clearLayers();
    for (const url of dark ? T.dark : T.light) {
      tiles.addLayer(L.tileLayer(url, { maxZoom: 19, maxNativeZoom: T.maxNativeZoom, attribution: T.attribution,
        key: encodeURIComponent(cfg.carto_key || ""), className: dark && T.darkFilter ? "tiles-dark" : "" }));
    }
  };
  map.createPane("rail").style.zIndex = 405;
  map.createPane("bands").style.zIndex = 420;
  addCreditsToggle(map, L);
  doubleTapZoom(L, map);

  const line = { waysides: [...p.sites.values()] };
  let pts = linePoints(line);
  map.fitBounds(pts.map((x) => [x.lat, x.lon]), { padding: [24, 24] });
  fill();
  window.addEventListener("fredhub:theme", fill);
  const path = L.polyline(pts.map((x) => [x.lat, x.lon]), { className: "mon-line", weight: 4, pane: "rail", interactive: false }).addTo(map);
  if (cfg.lat != null) {
    L.marker([cfg.lat, cfg.lon], { icon: L.divIcon({ className: "station-mk", html: "<i></i>", iconSize: [16, 16] }), keyboard: false, zIndexOffset: 500 })
      .addTo(map).bindTooltip(esc(stationName()), { direction: "right" });
  }

  const sites = line.waysides.filter((w) => w.mp_cont != null && w.lat != null && w.lon != null).map((w) => {
    const marker = L.marker([w.lat, w.lon], { icon: L.divIcon({ className: "wsym", html: "", iconSize: [12, 24] }), keyboard: false }).addTo(map);
    marker.bindTooltip("", { className: "ws-lbl" });
    return { w, marker, key: null };
  });
  const half = (c, pos) => `<i class="h ${pos} asp ${c || "none"}"></i>`;
  function drawSites(p, t) {
    for (const s of sites) {
      const a = signalsAt(p, s.w, t), key = `${a.rising} ${a.falling}`;
      if (key === s.key) continue;
      s.key = key;
      s.marker.getElement().innerHTML = half(a.rising, "up") + half(a.falling, "dn");
      const row = (k) => `<br>For ${esc(trainsFor(p.line, k))}: ${SIGNALS[a[k] || "none"].label}`;
      s.marker.setTooltipContent(`<b>${esc(siteName(s.w))}</b>${row("rising")}${row("falling")}`);
    }
  }

  const trains = new Map(); // id -> { head, band }
  function drawTrains(now) {
    const seen = new Set();
    for (const { train, place } of now.placed) {
      const at = onMap(pts, place);
      if (!at) continue;
      seen.add(train.id);
      let m = trains.get(train.id);
      if (!m) {
        const icon = L.divIcon({ className: "pb-head", html: "<i></i>", iconSize: [22, 22] });
        m = {
          band: L.polyline([], { className: "pb-band", weight: 8, lineCap: "butt", pane: "bands", interactive: false }).addTo(map),
          head: L.marker(at.at, { icon, keyboard: false, zIndexOffset: 800 }).addTo(map)
            .bindTooltip(esc(trainLabel(train)), { permanent: true, direction: place.rising ? "right" : "left", offset: [place.rising ? 12 : -12, 0], className: "pb-lbl" }),
        };
        m.head.on("click", () => { location.hash = `#/train/${train.id}`; });
        trains.set(train.id, m);
      }
      m.head.setLatLng(at.at);
      m.band.setLatLngs(at.band);
      const el = m.head.getElement();
      el.classList.toggle("est", !place.sure);
      el.firstChild.style.transform = `rotate(${at.bearing.toFixed(0)}deg)`;
      m.head.getTooltip().getElement()?.classList.toggle("est", !place.sure);
    }
    for (const [id, m] of trains) if (!seen.has(id)) { m.head.remove(); m.band.remove(); trains.delete(id); }
  }

  let last = null;
  let gone = false;
  const draw = (p, now, t) => { last = [p, now, t]; drawSites(p, t); drawTrains(now); };
  // along the rail once the rail lines are there; else straight between the sites
  loadTracks().then((t) => {
    if (gone) return;
    pts = railPoints(pts, t.lines);
    path.setLatLngs(pts.map((x) => [x.lat, x.lon]));
    if (last) draw(...last);
  }).catch(() => {});
  return {
    draw,
    fits: (place) => !!onMap(pts, place),
    remove() { gone = true; window.removeEventListener("fredhub:theme", fill); map.remove(); },
  };
}
