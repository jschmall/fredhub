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

/** Half the size of a signal icon with its border, half the height of a sign, and the space between the two, pixels. */
const SIGNAL = { w: 8, h: 14 }, SIGN_H = 9, GAP = 2;
const signW = (mp) => (11 + 7 * String(Number(mp)).length) / 2;
const covers = (a, b) => Math.abs(a.x - b.x) < a.w + b.w && Math.abs(a.y - b.y) < a.h + b.h;

/**
 * Where each sign of `fit` goes, so that no signal icon covers it: at its milepost, else beside the signal. First the two places
 * across the line, then the two along it. Returns [{ m, dx, dy }], the move in pixels. A sign without a free place is left out.
 * `signals`: the places of the icons in pixels, as `toPoint(m)`.
 */
export function placeSigns(fit, signals, toPoint) {
  const icons = signals.map((s) => ({ x: s.x, y: s.y, ...SIGNAL }));
  const all = fit.map((m) => ({ m, ...toPoint(m), w: signW(m.mp), h: SIGN_H }));
  const hidden = (b) => icons.some((s) => covers(s, b));
  const placed = all.filter((b) => !hidden(b));
  const out = placed.map((b) => ({ m: b.m, dx: 0, dy: 0 }));
  const near = (b, list) => list.map((o) => [Math.hypot(o.x - b.x, o.y - b.y), o]).sort((p, q) => p[0] - q[0]).map(([, o]) => o);
  for (const b of all.filter(hidden)) {
    const s = near(b, icons.filter((i) => covers(i, b)))[0], n = near(b, all.filter((o) => o !== b))[0];
    const x = s.w + b.w + GAP, y = s.h + b.h + GAP;
    const sides = near(b, [{ ...b, x: s.x - x }, { ...b, x: s.x + x }]), ends = near(b, [{ ...b, y: s.y - y }, { ...b, y: s.y + y }]);
    const flat = n && Math.abs(n.x - b.x) > Math.abs(n.y - b.y); // the line goes from left to right here
    const spot = (flat ? [...ends, ...sides] : [...sides, ...ends]).find((c) => !hidden(c) && !placed.some((o) => covers(o, c)));
    if (!spot) continue;
    placed.push(spot);
    out.push({ m: b.m, dx: Math.round(spot.x - b.x), dy: Math.round(spot.y - b.y) });
  }
  return out;
}

/**
 * Keep the signs in `group` right for the part of the map that shows. `list()` gives the mileposts, empty while the layer is off.
 * `signals()` gives the [lat, lon] of each signal icon on the map.
 * Returns the function that draws them. The signs take no clicks: a line, a crossing or a signal under one stays selectable.
 */
export function milepostSigns(L, map, group, list, signals, pane) {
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
    const toPoint = (m) => map.project([m.lat, m.lon], zoom);
    const shown = fit.filter((m) => view.contains([m.lat, m.lon]));
    for (const { m, dx, dy } of placeSigns(shown, signals().map((p) => map.project(p, zoom)), toPoint)) {
      const icon = L.divIcon({ className: "mp-mk", html: `<i class="mp-sign">${Number(m.mp)}</i>`, iconSize: [0, 0], iconAnchor: [-dx, -dy] });
      L.marker([m.lat, m.lon], { icon, pane, interactive: false, keyboard: false }).addTo(group);
    }
  };
  map.on("moveend", draw);
  return draw;
}
