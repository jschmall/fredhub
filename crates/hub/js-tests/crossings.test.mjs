import test from "node:test";
import assert from "node:assert/strict";
import { CROSSING_KEY, coveredHtml, crossingsUnder, crossingAt, crossingName, crossingPopup, crossingRadius, crossingsOn, drawCrossings, keepCrossings, roadKind, selectCrossings, sizeCrossings } from "../static/js/crossings.js";

const C = { id: "000001A", lat: 40.6, lon: -100.5, street: "Main St", highway: "Local", city: "Example City", railroad: "XR", road: true, estimated: false };

test("the layer is off until the user turns it on", () => {
  const m = new Map(), store = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v) };
  assert.equal(crossingsOn(store), false);
  keepCrossings(true, store);
  assert.equal(crossingsOn(store), true);
  keepCrossings(false, store);
  assert.equal(crossingsOn(store), false);
});

test("the box of a crossing: only what the inventory has, and safe text", () => {
  const h = crossingPopup(C);
  assert.match(h, /<b>Main St<\/b>/);
  assert.match(h, /Town<\/dt><dd>Example City/);
  assert.match(h, /Local road/);
  assert.match(h, /000001A/);
  assert.doesNotMatch(h, /Position/);
  assert.match(crossingPopup({ ...C, estimated: true }), /Position<\/dt><dd>Estimated/);
  const bare = crossingPopup({ ...C, street: null, highway: null, city: null, railroad: null });
  assert.match(bare, /name unknown/);
  assert.doesNotMatch(bare, /Town|Railroad<|null|undefined/);
  assert.equal(crossingName({ ...C, street: null, road: false }), "Crossing for people on foot");
  assert.doesNotMatch(crossingPopup({ ...C, street: "<img src=x>" }), /<img/);
});

test("drawing again replaces the crossings", () => {
  const group = { layers: [], clearLayers() { this.layers = []; } };
  const L = { canvas: (o) => o, circleMarker: (at, o) => ({ at, o, addTo(g) { g.layers.push(this); } }) };
  drawCrossings(L, group, [C, { ...C, road: false }], "crossings");
  drawCrossings(L, group, [C], "crossings");
  assert.equal(group.layers.length, 1);
  assert.equal(group.layers[0].o.pane, "crossings");
});

test("the dots grow when the map zooms in, and do not shrink below their first size", () => {
  assert.equal(crossingRadius(12), 4.5);
  assert.equal(crossingRadius(8), 4.5);
  assert.ok(crossingRadius(16) > crossingRadius(14));
  assert.ok(crossingRadius(19) >= 2 * crossingRadius(12));
  const dots = [{ setRadius(r) { this.r = r; } }];
  sizeCrossings({ eachLayer: (f) => dots.forEach(f) }, 16);
  assert.equal(dots[0].r, crossingRadius(16));
});

test("the key tells what the two dots are", () => {
  assert.match(CROSSING_KEY, /<i><\/i>Crossing Vehicle<.*<i class="foot"><\/i>Crossing Pedestrian</);
});

test("the kind of road in words; no placeholder and no raw code of the inventory", () => {
  for (const s of ["L", "Ls", "LS", "Ls0000", "Ls 0000", "L-"]) assert.equal(roadKind(s), "Local city street", s);
  assert.equal(roadKind("Lr"), "Local road");
  for (const s of ["CR", "Co Rd", "CO RD"]) assert.equal(roadKind(s), "County road", s);
  for (const s of [null, "", "Na", "N/A", "Tbd", "None", "0", "0000", "Not Yet Reported By State", "Not Provided By State"]) assert.equal(roadKind(s), "", String(s));
  for (const s of ["CR 19", "CR 100", "Co Rd 19", "FM1187", "US 90", "City St", "St", "Ls-99"]) assert.equal(roadKind(s), s);
  assert.doesNotMatch(crossingPopup({ ...C, highway: "Na" }), /Road</);
});

test("the nearest crossing in reach is the one at the pointer", () => {
  const list = [{ x: 0, y: 0 }, { x: 8, y: 0 }], to = (c) => c;
  assert.equal(crossingAt(list, { x: 0, y: 0 }, to), list[0]);
  assert.equal(crossingAt(list, { x: 5, y: 0 }, to), list[1]);
  assert.equal(crossingAt(list, { x: 30, y: 0 }, to), null);
});

test("a click on the rail line over a crossing opens the box of the crossing; a marker keeps its click", () => {
  const on = {}, opened = [];
  const box = { setLatLng() { return this; }, setContent(h) { this.html = h; return this; }, addTo() { return this; }, remove() {}, openOn() { opened.push(this.html); } };
  const map = { on: (k, f) => { on[k] = f; }, latLngToContainerPoint: () => ({ x: 50, y: 50 }), getSize: () => ({ x: 900 }), getZoom: () => 12, getContainer: () => ({ classList: { toggle() {} } }) };
  let list = [C];
  selectCrossings({ tooltip: () => ({ ...box, options: {} }), popup: () => ({ ...box }) }, map, () => list);
  const click = (x, inside) => on.click({ containerPoint: { x, y: 50 }, originalEvent: { target: { closest: () => inside } } });
  click(50, null);
  assert.equal(opened.length, 1);
  assert.match(opened[0], /Main St/);
  click(50, {});
  click(80, null);
  // the box of a signal that covers the crossing: its button opens the box of the crossing
  const el = {};
  on.popupopen({ popup: { getElement: () => el } });
  el.onclick({ target: { closest: () => ({ dataset: { crossing: "0" } }) } });
  assert.equal(opened.length, 2);
  assert.match(opened[1], /Main St/);
  el.onclick({ target: { closest: () => null } });
  list = []; // the layer is off
  click(50, null);
  el.onclick({ target: { closest: () => ({ dataset: { crossing: "0" } }) } });
  assert.equal(opened.length, 2);
});

test("a signal finds the crossings that it covers, the nearest first", () => {
  const list = [{ ...C, x: 60 }, { ...C, street: "Oak <St>", x: 52 }, { ...C, x: 90 }];
  const near = crossingsUnder(list, { x: 50, y: 0 }, (c) => ({ x: c.x, y: 0 }));
  assert.deepEqual(near.map((n) => n.i), [1, 0]);
  const h = coveredHtml(near);
  assert.match(h, /data-crossing="1">Oak &lt;St&gt; \(rail crossing\)/);
  assert.equal(coveredHtml([]), "");
});
