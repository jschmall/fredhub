import test from "node:test";
import assert from "node:assert/strict";
import { MILEPOST_KEY, fittingMileposts, keepMileposts, milepostSigns, milepostsOn, placeSigns } from "../static/js/mileposts.js";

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

test("a sign that a signal would cover goes beside it, across the line", () => {
  const down = [0, 1, 2].map((i) => ({ mp: 100 + i, x: 200, y: 100 + i * 60 })), across = [0, 1, 2].map((i) => ({ mp: 100 + i, x: 100 + i * 60, y: 200 }));
  const at1 = (list, signals) => placeSigns(list, signals, (m) => m).find((s) => s.m.mp === 101);
  assert.deepEqual(at1(down, [{ x: 200, y: 400 }]), { m: down[1], dx: 0, dy: 0 });
  // to the side that is nearer, clear of the icon (12 by 24 pixels)
  let s = at1(down, [{ x: 196, y: 165 }]);
  assert.ok(s.dx > 18 && s.dx < 30 && s.dy === 0, JSON.stringify(s));
  s = at1(across, [{ x: 160, y: 196 }]);
  assert.ok(s.dy > 18 && s.dy < 30 && s.dx === 0, JSON.stringify(s));
  // the other side, when a second signal is there; none, when nothing is free
  assert.ok(at1(down, [{ x: 196, y: 165 }, { x: 225, y: 160 }]).dx < -18);
  const ring = [-30, 0, 30].flatMap((x) => [-30, 0, 30].map((y) => ({ x: 200 + x, y: 160 + y })));
  assert.equal(at1(down, ring), undefined);
});

test("only the part of the map that shows gets signs, and none while the layer is off", () => {
  const made = [], group = { clearLayers: () => { made.length = 0; } };
  const L = { divIcon: (o) => o, marker: (p, o) => ({ addTo: () => made.push(o) }) };
  let list = line, moved;
  const map = {
    on: (_, f) => { moved = f; }, getZoom: () => 12, project: ([lat]) => ({ x: 0, y: lat * 5000 }),
    getBounds: () => ({ pad: () => ({ contains: ([lat]) => lat < 40.1 }) }),
  };
  milepostSigns(L, map, group, () => list, () => [], "mileposts")();
  assert.equal(made.length, 7);
  assert.ok(made.every((o) => o.interactive === false));
  assert.match(made[0].icon.html, />\d+</);
  list = [];
  moved();
  assert.equal(made.length, 0);
});
