import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as F from "../static/js/fit.js";
import { diagramSvg, xOf } from "../static/js/line-view.js";
import { lanesSize } from "../static/js/waysides-model.js";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("the width of a box, not smaller than the minimum", () => {
  assert.equal(F.widthFor({ clientWidth: 820.4 }), 820);
  assert.equal(F.widthFor({ clientWidth: 820 }, { pad: 30 }), 790);
  assert.equal(F.widthFor({ clientWidth: 320 }, { min: 540 }), 540);
  assert.equal(F.widthFor({ clientWidth: 0 }, { min: 540 }), 1000, "a box that is not on screen has no width");
  assert.equal(F.widthFor(null, { other: 700 }), 700);
});

test("labels that are too near to the one before are left out", () => {
  const at = (...x) => x.map((v) => ({ x: v }));
  assert.deepEqual(F.thin(at(0, 30, 60, 90, 130), 58).map((k) => k.x), [0, 60, 130]);
  assert.deepEqual(F.thin([], 58), []);
});

test("a new width draws again one time, a new height does not", async () => {
  const win = Object.assign(new EventTarget(), { innerWidth: 390 });
  let n = 0;
  const stop = F.onWidth(() => { n++; }, win);
  const size = (w) => { win.innerWidth = w; win.dispatchEvent(new Event("resize")); };
  size(390);
  await sleep(160);
  assert.equal(n, 0);
  size(600); size(844);
  await sleep(160);
  assert.equal(n, 1);
  size(390);
  stop();
  size(500);
  await sleep(160);
  assert.equal(n, 1, "no draw after the page stopped");
});

test("the track diagram uses all of its width, and one unit is one pixel", () => {
  const l = { line: { rising: "north", falling: "south" }, waysides: [0, 10, 20].map((c) => ({ wiu: String(c), milepost: c, mp_cont: c, signals: [] })) };
  for (const w of [540, 1300]) assert.match(diagramSvg(l, [], { w }), new RegExp(`viewBox="0 0 ${w} `));
  const r = { from: 0, to: 20 };
  assert.equal(xOf(r, 20, false, 540), 540 - 46);
  assert.equal(xOf(r, 20, true, 540), 46);
});

test("the label of a train at the end of the diagram stays in the picture", () => {
  const l = { line: { rising: "north", falling: "south" }, waysides: [0, 10, 20].map((c) => ({ wiu: String(c), milepost: c, mp_cont: c, signals: [] })) };
  const w = 540;
  for (const [mp, dir, flip] of [[0.5, "north", false], [19.5, "south", false], [0.5, "north", true], [19.5, "south", true]]) {
    const t = { id: 1, state: "passing", direction: { value: dir }, position: { mp_cont: mp }, length: null };
    const svg = diagramSvg(l, [t], { w, flip, label: () => "ABCD 1234, 95 cars" });
    const m = svg.match(/class="ld-lbl" x="([\d.]+)" y="[\d.]+" text-anchor="(\w+)"/);
    assert.ok(m, `a label for ${mp} ${dir}`);
    const len = 18 * 6.6, x = +m[1];
    assert.ok(m[2] === "end" ? x - len >= 0 : x + len <= w, `${mp} ${dir} ${flip}: ${m[0]}`);
  }
});

test("a small screen gives the signal history a narrow column for the names", () => {
  assert.ok(lanesSize(340).l < lanesSize(1200).l);
  assert.equal(lanesSize(340).w, 340);
});

test("no letters smaller than 11 px in the styles", () => {
  for (const f of ["fredhub.css", "playback.css"]) {
    const css = readFileSync(new URL(`../static/css/${f}`, import.meta.url), "utf8");
    const small = [...css.matchAll(/font-size:\s*([\d.]+)px/g)].map((m) => +m[1]).filter((n) => n < 11);
    assert.deepEqual(small, [], f);
  }
});
