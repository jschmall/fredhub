// Map credits (the tile providers' attribution: OpenStreetMap, Esri, CARTO) behind an (i) button
// at the bottom right of a Leaflet map: one click shows them, with their links, another hides
// them. The providers' terms want them on the map, so they stay one click away. Leaflet rewrites
// its attribution control's content when the layers change, so the button is a control of its
// own and the credits are shown or hidden by a class on the map container (css/fredhub.css).

export const OPEN = "credits-open";

/** Show (true) or hide (false) the credits of a map; no `open` flips them. Returns the new state. */
export function setCredits(mapEl, btn, open) {
  const next = open ?? !mapEl.classList.contains(OPEN);
  mapEl.classList.toggle(OPEN, next);
  if (btn) {
    btn.setAttribute("aria-expanded", String(next));
    btn.setAttribute("aria-label", next ? "Hide map credits" : "Show map credits");
    btn.title = next ? "Hide map credits" : "Show map credits";
  }
  return next;
}

let seq = 0;

/** Add the (i) button to a Leaflet map (`L` passed in, so this module needs no browser globals). */
export function addCreditsToggle(map, L) {
  const c = L.control({ position: "bottomright" });
  c.onAdd = () => {
    const btn = L.DomUtil.create("button", "credits-btn leaflet-control");
    btn.type = "button";
    btn.textContent = "i";
    const credits = map.attributionControl?.getContainer?.();
    if (credits) {
      credits.id ||= `map-credits-${++seq}`;
      btn.setAttribute("aria-controls", credits.id);
    }
    L.DomEvent.disableClickPropagation(btn);
    btn.addEventListener("click", () => setCredits(map.getContainer(), btn));
    setCredits(map.getContainer(), btn, false);
    return btn;
  };
  c.addTo(map);
  return c;
}
