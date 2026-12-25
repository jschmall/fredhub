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

/** The entries of the key under the map on a phone; the CSS shows them while the layer is on. */
export const CROSSING_KEY = `<span class="k-cross"><i></i>Crossing</span><span class="k-cross"><i class="foot"></i>Crossing for people on foot</span>`;

/** The box of one crossing. */
export function crossingPopup(c) {
  const row = (k, v) => (v ? `<dt>${k}</dt><dd>${esc(v)}</dd>` : "");
  return `<b>${esc(crossingName(c))}</b><dl class="kv beacon-kv">
    ${row("Kind", c.road ? "Road crossing" : "For people on foot")}
    ${row("Town", c.city)}${row("Road", c.highway === "Local" ? "Local road" : c.highway)}${row("Railroad", c.railroad)}
    ${row("Crossing number", c.id)}${row("Position", c.estimated ? "Estimated in the inventory" : "")}</dl>`;
}

/** Draw the crossings into a Leaflet layer group: one canvas under the rail, so 2,000 of them stay fast. */
export function drawCrossings(L, group, list, pane) {
  const renderer = L.canvas({ pane, tolerance: 6 });
  // the box moves clear of the buttons at the top right, where there is room for that (else they hide: map.js)
  const opts = { autoPanPaddingBottomRight: group._map?.getSize().x > 500 ? [130, 5] : [5, 5] };
  group.clearLayers();
  for (const c of list) {
    L.circleMarker([c.lat, c.lon], { renderer, pane, radius: 4.5, color: "#1f2937", weight: 1.5, fillColor: c.road ? "#fde047" : "#ffffff", fillOpacity: 1 })
      .bindTooltip(esc(crossingName(c))).bindPopup(() => crossingPopup(c), opts).addTo(group);
  }
}
