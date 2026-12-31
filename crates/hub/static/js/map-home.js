// The button "Go to receiver" under the zoom buttons of the Live map: back to the view that the map opens with.
// There is no map without the position of the receiver, so the button always has a place to go to.

/** The zoom of the Live map when it opens. */
export const HOME_ZOOM = 12;

const HOME_SVG = '<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M3 9.5 10 3.5l7 6M5 8.2V16h3.6v-4.5h2.8V16H15V8.2"/></svg>';

/** Add the button to a Leaflet map. `place()`: [lat, lon] of the receiver; `animate()`: false for a jump without movement. */
export function addHomeButton(L, map, place, animate = () => true) {
  const c = L.control({ position: "topleft" });
  c.onAdd = () => {
    const div = L.DomUtil.create("div", "leaflet-bar"), a = L.DomUtil.create("a", "map-home", div);
    a.href = "#"; a.title = "Go to receiver"; a.setAttribute("role", "button"); a.setAttribute("aria-label", a.title);
    a.innerHTML = HOME_SVG;
    L.DomEvent.disableClickPropagation(div);
    L.DomEvent.on(a, "click", (e) => {
      L.DomEvent.preventDefault(e);
      map.closePopup();
      map.setView(place(), HOME_ZOOM, { animate: animate() });
    });
    return div;
  };
  c.addTo(map);
  return c;
}
