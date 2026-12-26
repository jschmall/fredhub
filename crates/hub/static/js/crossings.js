// The rail crossings layer of the map: open public crossings at road level near the receiver, from the
// inventory of the Federal Railroad Administration (/api/crossings). Off at first; the browser keeps the
// choice. The hub has the list in a file, so the browser asks no other server.
import { esc } from "./fmt.js";

export const CROSSING_CREDIT = "Rail crossings: Federal Railroad Administration";
const KEY = "fredhub-crossings";
export const crossingsOn = (store = localStorage) => store.getItem(KEY) === "1";
export const keepCrossings = (on, store = localStorage) => store.setItem(KEY, on ? "1" : "0");

/** The name on the label: the street, else what the place is. */
export const crossingName = (c) => c.street || (c.road ? "Rail crossing, name unknown" : "Crossing for people on foot");

/** The entries of the map key, on the map or under it on a phone. The CSS shows them while the layer is on. */
export const CROSSING_KEY = `<span class="k-cross"><i></i>Crossing Vehicle</span><span class="k-cross"><i class="foot"></i>Crossing Pedestrian</span>`;

/**
 * The kinds of road in "Highway Type & No." of the inventory, from the FRA Crossing Inventory Guide (part I, item 6).
 * Only a code without a number needs words: "CR 19" is readable. "ST" stays as it is: the guide says state road, but
 * many crossings of a city street have it too.
 */
const ROAD_KIND = {
  L: "Local city street", LS: "Local city street", LR: "Local road", LOCAL: "Local road", C: "County road", CR: "County road", "CO RD": "County road",
  SR: "State road", SH: "State road", US: "U.S. route", I: "Interstate", TL: "Toll road", FM: "Farm to market road",
};
const NO_ROAD = /^(na|n\/a|tbd|none|unknown|not applicable|not (yet )?(reported|provided|assigned) by state|[0-]*)$/i;

/** The kind of road in words; empty when the inventory has only a placeholder ("NA", "TBD"). */
export function roadKind(highway) {
  const s = (highway || "").trim();
  if (NO_ROAD.test(s)) return "";
  return ROAD_KIND[s.replace(/[\s-]*0*$/, "").toUpperCase()] || s; // "LS0000": no number
}

/** The box of one crossing. */
export function crossingPopup(c) {
  const row = (k, v) => (v ? `<dt>${k}</dt><dd>${esc(v)}</dd>` : "");
  return `<b>${esc(crossingName(c))}</b><dl class="kv beacon-kv">
    ${row("Kind", c.road ? "Road crossing" : "For people on foot")}
    ${row("Town", c.city)}${row("Road", roadKind(c.highway))}${row("Railroad", c.railroad)}
    ${row("Crossing number", c.id)}${row("Position", c.estimated ? "Estimated in the inventory" : "")}</dl>`;
}

/** The radius of a dot in pixels: larger when the map zooms in, so that the dot does not get lost on a wide road. */
export const crossingRadius = (zoom) => 4.5 + 0.9 * Math.min(Math.max((zoom ?? 0) - 12, 0), 7);

/** Draw the crossings into a Leaflet layer group: one canvas, so 2,000 of them stay fast. `selectCrossings` has the clicks. */
export function drawCrossings(L, group, list, pane, zoom) {
  const renderer = L.canvas({ pane });
  group.clearLayers();
  for (const c of list) {
    L.circleMarker([c.lat, c.lon], { renderer, pane, interactive: false, radius: crossingRadius(zoom), color: "#1f2937", weight: 1.5, fillColor: c.road ? "#fde047" : "#ffffff", fillOpacity: 1 }).addTo(group);
  }
}

/** The map has a new zoom: the dots get their new size. */
export const sizeCrossings = (group, zoom) => group.eachLayer((c) => c.setRadius(crossingRadius(zoom)));

/** The crossing at a point of the map, at most `reach` pixels from it; `toPoint(c)` gives the place of a crossing in pixels. */
export function crossingAt(list, p, toPoint, reach = 11) {
  let best = null, min = reach;
  for (const c of list) {
    const q = toPoint(c), d = Math.hypot(q.x - p.x, q.y - p.y);
    if (d <= min) { min = d; best = c; }
  }
  return best;
}

/** For the box of a marker that covers crossings: a button for each of them. `near`: [{ c, i }], with the place in the list. */
export const coveredHtml = (near) => near.map(({ c, i }) => `<button type="button" class="linkish cross-link" data-crossing="${i}">${esc(crossingName(c))} (rail crossing) →</button>`).join("");

/** The crossings of `list` that a marker at `p` covers, at most `reach` pixels from it, the nearest first. */
export function crossingsUnder(list, p, toPoint, reach = 20) {
  return list.map((c, i) => { const q = toPoint(c); return { c, i, d: Math.hypot(q.x - p.x, q.y - p.y) }; })
    .filter((x) => x.d <= reach).sort((a, b) => a.d - b.d).slice(0, 3);
}

/**
 * The name and the box of the crossings. A crossing is always on a rail line, and the line has a label of its own. If the
 * dots were above the line in the usual way, their canvas would take each event of the map. So the map looks for the
 * crossing itself, also when the pointer is on the line. A marker (train, signal, tower) keeps its own clicks; the box of a
 * signal has a button for each crossing under it (`coveredHtml`).
 * `list()` gives the crossings that are on the map now.
 */
export function selectCrossings(L, map, list) {
  const name = L.tooltip({ direction: "top" });
  const radius = () => crossingRadius(map.getZoom());
  const at = (e) => (e.originalEvent?.target?.closest?.(".leaflet-marker-icon, .leaflet-popup, .leaflet-control") ? null
    : crossingAt(list(), e.containerPoint, (c) => map.latLngToContainerPoint([c.lat, c.lon]), Math.max(11, radius() + 4)));
  const show = (c) => {
    map.getContainer().classList.toggle("at-crossing", !!c); // hides the label of the line
    name.options.offset = [0, -radius() - 1.5];
    if (c) name.setLatLng([c.lat, c.lon]).setContent(esc(crossingName(c))).addTo(map); else name.remove();
  };
  map.on("mousemove", (e) => show(at(e)));
  map.on("mouseout", () => show(null));
  const open = (c) => {
    name.remove(); // the label of the line stays hidden: a tap opens it too
    // the box moves clear of the buttons at the top right, where there is room for that (else they hide: map.js)
    L.popup({ autoPanPaddingBottomRight: map.getSize().x > 500 ? [130, 5] : [5, 5] })
      .setLatLng([c.lat, c.lon]).setContent(crossingPopup(c)).openOn(map);
  };
  map.on("click", (e) => { const c = at(e); if (c) open(c); });
  map.on("popupopen", (e) => {
    e.popup.getElement().onclick = (ev) => {
      const b = ev.target.closest("[data-crossing]"), c = b && list()[+b.dataset.crossing];
      if (c) open(c);
    };
  });
}
