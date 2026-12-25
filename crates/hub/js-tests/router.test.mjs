import { test } from "node:test";
import assert from "node:assert/strict";
import { parse, redirectFor, resolve, route, NAV_OF } from "../static/js/router.js";

// Every route of the pages before 0.12.0 (app.js and the hub's /map), and where it lands now.
const OLD = [
  ["", "#/", "live"],
  ["#/", "#/", "live"],
  ["#/dashboard", "#/", "live"],
  ["#/live", "#/", "live"],
  ["#/map", "#/", "live"],
  ["#/trains", "#/trains", "trains"],
  ["#/train/13579/1800000000000", "#/train/13579/1800000000000", "train-lookup"],
  ["#/record/297", "#/train/297", "train"],
  ["#/eot", "#/raw/eot", "raw"],
  ["#/hot", "#/raw/hot", "raw"],
  ["#/dpu", "#/raw/dpu?by=train", "raw"],
  ["#/dpu/12915", "#/dpu/12915", "train-lookup"],
  ["#/passes", "#/raw/eot", "raw"],
  ["#/pass/1932", "#/raw/eot?pass=1932", "raw"],
  ["#/units", "#/equipment/eot", "equipment"],
  ["#/unit/13579", "#/eot/13579", "eot-unit"],
  ["#/locos", "#/equipment/locos", "equipment"],
  ["#/waysides", "#/waysides", "waysides"],
  ["#/decoders", "#/decoders", "decoders"],
  ["#/no-such-page", "#/", "live"],
];

test("every old route lands on a page", () => {
  for (const [from, hash, page] of OLD) {
    const r = route(from);
    assert.equal(r.hash, hash, from);
    assert.equal(r.route.page, page, from);
    assert.ok(NAV_OF[r.route.page], `${from}: no nav entry for ${r.route.page}`);
  }
});

test("new routes resolve without a redirect", () => {
  const NEW = {
    "#/": ["live", {}], "#/trains?class=dpu_only": ["trains", {}], "#/raw/dpu?by=train": ["raw", { kind: "dpu" }],
    "#/raw/itc?type=0x05": ["raw", { kind: "itc" }], "#/train/12?t=1797640125460": ["train", { id: "12" }],
    "#/equipment/locos": ["equipment", { tab: "locos" }], "#/equipment/eot": ["equipment", { tab: "eot" }],
    "#/equipment/dpu": ["equipment", { tab: "dpu" }], "#/loco/49129c": ["loco", { radio: "49129c" }],
    "#/eot/13579": ["eot-unit", { addr: "13579" }], "#/waysides": ["waysides", {}], "#/wayside/780299901203": ["wayside", { wiu: "780299901203" }],
    "#/itc": ["itc", {}], "#/words": ["words", {}], "#/words/rear-device": ["words", {}], "#/decoders": ["decoders", {}], "#/coverage": ["coverage", {}], "#/setup": ["setup", {}], "#/playback?line=802:999&t=5": ["playback", {}],
    "#/raw/eot": ["raw", { kind: "eot" }], "#/raw/hot": ["raw", { kind: "hot" }], "#/raw/dpu": ["raw", { kind: "dpu" }],
    "#/raw/itc": ["raw", { kind: "itc" }], "#/raw/probe": ["raw", { kind: "probe" }],
  };
  for (const [h, [page, params]] of Object.entries(NEW)) {
    assert.equal(redirectFor(h), null, h);
    const r = resolve(h);
    assert.equal(r.page, page, h);
    for (const [k, v] of Object.entries(params)) assert.equal(r.params[k], v, `${h} ${k}`);
  }
});

test("redirects keep what the old link pointed at", () => {
  assert.equal(redirectFor("#/record/12?t=99"), "#/train/12?t=99");
  assert.equal(redirectFor("#/unit/a%20b"), "#/eot/a%20b");
  assert.equal(redirectFor("#/equipment"), "#/equipment/locos");
  assert.equal(redirectFor("#/equipment/nope"), "#/equipment/locos");
  assert.equal(redirectFor("#/raw"), "#/raw/eot");
  assert.equal(redirectFor("#/raw/nope"), "#/raw/eot");
  assert.equal(redirectFor("#/train"), "#/trains");
});

test("old links to part of a record ask the hub which record holds it", () => {
  const eot = resolve("#/train/13579/1800000000000");
  assert.deepEqual([eot.params.part, eot.params.t, eot.params.fallback], ["eot:13579:1800000000000", 1800000000000, "#/eot/13579"]);
  const dpu = resolve("#/dpu/12915");
  assert.deepEqual([dpu.params.part, dpu.params.fallback], ["dpu:12915", "#/raw/dpu?train=12915"]);
});

// Routes of the pages kept until 0.20.0 (?view=old, the old DPU and passes lists): each lands
// on the new page for the same thing.
const REMOVED = [
  ["#/trains?view=old", "#/trains", "trains"],
  ["#/trains?kind=dpu", "#/raw/dpu?by=train", "raw"],
  ["#/train/297?view=old", "#/train/297", "train"],
  ["#/train/297?view=old&t=1800000000000", "#/train/297?t=1800000000000", "train"],
  ["#/equipment/eot?view=old", "#/equipment/eot", "equipment"],
  ["#/equipment/locos?view=old", "#/equipment/locos", "equipment"],
  ["#/eot/13579?view=old", "#/eot/13579", "eot-unit"],
  ["#/waysides?view=old", "#/waysides", "waysides"],
  ["#/raw/eot?by=pass", "#/raw/eot", "raw"],
  ["#/raw/eot?pass=1932", "#/raw/eot?pass=1932", "raw"],
  ["#/raw/dpu?train=12915", "#/raw/dpu?train=12915", "raw"],
  ["#/view?view=old", "#/", "live"],
];

test("routes of the removed pages land on the new page", () => {
  for (const [from, hash, page] of REMOVED) {
    const r = route(from);
    assert.equal(r.hash, hash, from);
    assert.equal(r.route.page, page, from);
  }
});

test("parse splits path and query", () => {
  assert.deepEqual(parse("#/raw/eot?pass=12&by=x"), { parts: ["raw", "eot"], query: { pass: "12", by: "x" } });
  assert.deepEqual(parse("#/eot/a%20b"), { parts: ["eot", "a b"], query: {} });
  assert.deepEqual(parse(""), { parts: [], query: {} });
});
