import test from "node:test";
import assert from "node:assert/strict";
import { CROSSING_KEY, crossingName, crossingPopup, crossingsOn, drawCrossings, keepCrossings } from "../static/js/crossings.js";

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
  const L = { canvas: (o) => o, circleMarker: (at, o) => ({ at, o, bindTooltip() { return this; }, bindPopup() { return this; }, addTo(g) { g.layers.push(this); } }) };
  drawCrossings(L, group, [C, { ...C, road: false }], "crossings");
  drawCrossings(L, group, [C], "crossings");
  assert.equal(group.layers.length, 1);
  assert.equal(group.layers[0].o.pane, "crossings");
});

test("the key tells what the two dots are", () => {
  assert.match(CROSSING_KEY, /<i><\/i>Crossing<.*<i class="foot"><\/i>Crossing for people on foot</);
});
