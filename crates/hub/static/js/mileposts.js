// The mileposts layer of the map: whole mileposts near the receiver and along its line, from the milepost file of
// the Federal Railroad Administration (/api/mileposts). Off at first; the browser keeps the choice. The hub has
// the list in a file, so the browser asks no other server. The file does not tell the railroad of a milepost.

export const MILEPOST_CREDIT = "Mile markers: Federal Railroad Administration";
const KEY = "fredhub-mileposts";
export const milepostsOn = (store = localStorage) => store.getItem(KEY) === "1";
export const keepMileposts = (on, store = localStorage) => store.setItem(KEY, on ? "1" : "0");

/** The entry of the map key, on the map or under it on a phone. The CSS shows it while the layer is on. */
export const MILEPOST_KEY = `<span class="k-mp"><i class="mp-sign">12</i>Mile marker</span>`;

/** The room of one sign on the map, pixels. */
const ROOM = { x: 44, y: 24 };
/** 10, 20 … are the last ones to go when the map zooms out, then 5, 15 … */
const rank = (mp) => (mp % 10 === 0 ? 0 : mp % 5 === 0 ? 1 : 2);

/** The mileposts that have room for their sign at a zoom; `toPoint(m)` gives the place of a milepost in pixels at that zoom. */
export function fittingMileposts(list, toPoint) {
  const cells = new Map(), out = [];
  for (const m of [...list].sort((a, b) => rank(a.mp) - rank(b.mp))) {
    const p = toPoint(m), cx = Math.floor(p.x / ROOM.x), cy = Math.floor(p.y / ROOM.y);
    let free = true;
    for (let x = cx - 1; x <= cx + 1; x++) for (let y = cy - 1; y <= cy + 1; y++) {
      const q = cells.get(`${x},${y}`); // two signs in one cell are too close, so each cell has one at most
      if (q && Math.abs(q.x - p.x) < ROOM.x && Math.abs(q.y - p.y) < ROOM.y) free = false;
    }
    if (free) { cells.set(`${cx},${cy}`, p); out.push(m); }
  }
  return out;
}

/**
 * Keep the signs in `group` right for the part of the map that shows. `list()` gives the mileposts, empty while the layer is off.
 * Returns the function that draws them. The signs take no clicks: a line, a crossing or a signal under one stays selectable.
 */
export function milepostSigns(L, map, group, list, pane) {
  let fit = null, zoom = null, of = null;
  const draw = () => {
    group.clearLayers();
    const all = list();
    if (!all.length) return;
    if (zoom !== map.getZoom() || of !== all) {
      [zoom, of] = [map.getZoom(), all];
      fit = fittingMileposts(all, (m) => map.project([m.lat, m.lon], zoom));
    }
    const view = map.getBounds().pad(0.1);
    for (const m of fit) {
      if (!view.contains([m.lat, m.lon])) continue;
      const icon = L.divIcon({ className: "mp-mk", html: `<i class="mp-sign">${Number(m.mp)}</i>`, iconSize: [0, 0] });
      L.marker([m.lat, m.lon], { icon, pane, interactive: false, keyboard: false }).addTo(group);
    }
  };
  map.on("moveend", draw);
  return draw;
}
