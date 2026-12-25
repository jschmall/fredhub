// Two quick taps with a finger zoom the map in (js/double-tap.js).
import test from "node:test";
import assert from "node:assert/strict";
import { doubleTaps } from "../static/js/double-tap.js";

/** Taps as [time of the finger down, x, y, how long]; gives the place of each double tap. */
const run = (...list) => {
  const d = doubleTaps();
  return list.map(([t, x, y = 0, long = 60]) => { d.down({ x, y, t }); return d.up({ x, y, t: t + long }); }).filter(Boolean).map((p) => p.x);
};

test("two quick taps at one place are a double tap, also slower than the 200 ms of Leaflet", () => {
  assert.deepEqual(run([0, 100], [150, 104]), [104]);
  assert.deepEqual(run([0, 100], [400, 104]), [104]);
});

test("slow taps, taps far apart and long presses are not", () => {
  assert.deepEqual(run([0, 100], [900, 100]), []);
  assert.deepEqual(run([0, 100], [200, 200]), []);
  assert.deepEqual(run([0, 100], [200, 100, 0, 600]), []);
});

test("three taps are one double tap, four are two", () => {
  assert.deepEqual(run([0, 1], [200, 2], [400, 3]), [2]);
  assert.deepEqual(run([0, 1], [200, 2], [400, 3], [600, 4]), [2, 4]);
});

test("a drag or a second finger is not a tap", () => {
  const d = doubleTaps();
  d.down({ x: 0, y: 0, t: 0 }); d.up({ x: 0, y: 0, t: 50 });
  d.down({ x: 0, y: 0, t: 150 }); assert.equal(d.up({ x: 30, y: 0, t: 200 }), null);
  d.down({ x: 0, y: 0, t: 300 }); d.up({ x: 0, y: 0, t: 350 });
  d.cancel();
  d.down({ x: 0, y: 0, t: 400 }); assert.equal(d.up({ x: 0, y: 0, t: 450 }), null);
});
