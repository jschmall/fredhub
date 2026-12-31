import { test } from "node:test";
import assert from "node:assert/strict";
import { addHomeButton, HOME_ZOOM } from "../static/js/map-home.js";

test("Go to receiver: the opening view again, at the position of now", () => {
  const made = [], calls = [];
  let control;
  const L = {
    control: (o) => (control = { o, addTo(m) { this.onAdd(m); } }),
    DomUtil: { create: (tag, cls) => { const e = { tag, cls, attrs: {}, setAttribute(k, v) { this.attrs[k] = v; } }; made.push(e); return e; } },
    DomEvent: { disableClickPropagation: () => {}, preventDefault: () => calls.push("prevented"), on: (e, k, f) => { e[k] = f; } },
  };
  const map = { closePopup: () => calls.push("closed"), setView: (...a) => calls.push(a) };
  let place = [44, -99.6], animate = true;
  addHomeButton(L, map, () => place, () => animate);
  assert.equal(control.o.position, "topleft");
  const a = made.find((e) => e.cls === "map-home");
  assert.equal(a.title, "Go to receiver");
  assert.equal(a.attrs["aria-label"], "Go to receiver");
  assert.equal(a.attrs.role, "button");
  a.click({});
  assert.deepEqual(calls, ["prevented", "closed", [[44, -99.6], HOME_ZOOM, { animate: true }]]);
  // reduced motion, and a position that changed since the map was made
  place = [45, -98]; animate = false; calls.length = 0;
  a.click({});
  assert.deepEqual(calls[2], [[45, -98], HOME_ZOOM, { animate: false }]);
});
