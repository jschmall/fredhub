import test from "node:test";
import assert from "node:assert/strict";
import { MILEPOST_KEY, fittingMileposts, keepMileposts, milepostSigns, milepostsOn } from "../static/js/mileposts.js";

const line = Array.from({ length: 41 }, (_, i) => ({ mp: 80 + i, lat: 40 + i / 70, lon: -100.5 }));
const at = (pxPerMile) => (m) => ({ x: 0, y: (m.mp - 80) * pxPerMile });

test("the layer is off until the user turns it on", () => {
  const m = new Map(), store = { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v) };
  assert.equal(milepostsOn(store), false);
  keepMileposts(true, store);
  assert.equal(milepostsOn(store), true);
  assert.match(MILEPOST_KEY, /Mile marker</);
});

test("near: each milepost. Far: the round numbers stay", () => {
  assert.equal(fittingMileposts(line, at(30)).length, 41);
  assert.deepEqual(fittingMileposts(line, at(5)).map((m) => m.mp).sort((a, b) => a - b), [80, 85, 90, 95, 100, 105, 110, 115, 120]);
  assert.deepEqual(fittingMileposts(line, at(2.5)).map((m) => m.mp).sort((a, b) => a - b), [80, 90, 100, 110, 120]);
});

test("signs never cover each other, also with the same number twice", () => {
  const list = Array.from({ length: 400 }, (_, i) => ({ mp: i % 37, x: (i * 97) % 500 - 250, y: (i * 61) % 300 - 150 }));
  const fit = fittingMileposts(list, (m) => m);
  assert.ok(fit.length > 20);
  fit.forEach((a, i) => fit.slice(i + 1).forEach((b) => assert.ok(Math.abs(a.x - b.x) >= 44 || Math.abs(a.y - b.y) >= 24)));
});

test("only the part of the map that shows gets signs, and none while the layer is off", () => {
  const made = [], group = { clearLayers: () => { made.length = 0; } };
  const L = { divIcon: (o) => o, marker: (p, o) => ({ addTo: () => made.push(o) }) };
  let list = line, moved;
  const map = {
    on: (_, f) => { moved = f; }, getZoom: () => 12, project: ([lat]) => ({ x: 0, y: lat * 5000 }),
    getBounds: () => ({ pad: () => ({ contains: ([lat]) => lat < 40.1 }) }),
  };
  milepostSigns(L, map, group, () => list, "mileposts")();
  assert.equal(made.length, 7);
  assert.ok(made.every((o) => o.interactive === false));
  assert.match(made[0].icon.html, />\d+</);
  list = [];
  moved();
  assert.equal(made.length, 0);
});
