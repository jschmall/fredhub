// Two taps with a finger zoom a Leaflet map in, at the place of the taps. Leaflet does this itself with the
// `dblclick` event. Not every phone browser sends that event for a touch, and without it Leaflet needs the
// two taps within 200 ms, which is too fast for most people. A mouse keeps the double click of Leaflet.

/** Finds two quick taps at one place. `up` gives the place of the second tap, else null. Times in ms, places in pixels. */
export function doubleTaps({ wait = 400, hold = 300, move = 12, reach = 40 } = {}) {
  const far = (a, b, d) => Math.hypot(a.x - b.x, a.y - b.y) > d;
  let down = null, last = null;
  return {
    down(p) { down = p; },
    /** Not a tap: a second finger, or the browser took the gesture. */
    cancel() { down = last = null; },
    up(p) {
      const tap = down && p.t - down.t <= hold && !far(p, down, move);
      const second = tap && last && down.t - last.t <= wait && !far(p, last, reach);
      down = null;
      last = tap && !second ? p : null;
      return second ? p : null;
    },
  };
}

export function doubleTapZoom(L, map) {
  const box = map.getContainer(), taps = doubleTaps();
  let zoomed = -Infinity;
  const at = (e) => ({ x: e.clientX, y: e.clientY, t: e.timeStamp });
  // buttons, boxes and markers have taps of their own
  const own = (e) => e.target?.closest?.(".leaflet-control, .leaflet-popup, .leaflet-marker-icon");
  const on = (type, f) => box.addEventListener(type, (e) => { if (e.pointerType === "touch") f(e); });
  on("pointerdown", (e) => { if (e.isPrimary && !own(e)) taps.down(at(e)); else taps.cancel(); });
  on("pointercancel", () => taps.cancel());
  on("pointerup", (e) => {
    const p = e.isPrimary ? taps.up(at(e)) : null;
    if (!p) return;
    zoomed = p.t;
    map.closePopup(); // the first tap can have opened a box
    const r = box.getBoundingClientRect();
    map.setZoomAround(L.point(p.x - r.left - box.clientLeft, p.y - r.top - box.clientTop), map.getZoom() + map.options.zoomDelta);
  });
  // the browser also sends a click and perhaps a double click for the second tap: no second zoom, and no box
  for (const type of ["click", "dblclick"]) {
    box.addEventListener(type, (e) => { if (e.timeStamp - zoomed < 500) e.stopImmediatePropagation(); }, true);
  }
}
