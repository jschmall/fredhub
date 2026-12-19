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
  ["#/train/65914/1797651730636", "#/train/65914/1797651730636", "train-lookup"],
  ["#/record/297", "#/train/297", "train"],
  ["#/eot", "#/raw/eot", "raw"],
  ["#/hot", "#/raw/hot", "raw"],
  ["#/dpu", "#/trains?kind=dpu", "trains"],
  ["#/dpu/12915", "#/dpu/12915", "train-lookup"],
  ["#/passes", "#/raw/eot?by=pass", "raw"],
  ["#/pass/1932", "#/raw/eot?pass=1932", "raw"],
  ["#/units", "#/equipment/eot", "equipment"],
  ["#/unit/65914", "#/eot/65914", "eot-unit"],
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
    "#/": ["live", {}], "#/trains?kind=dpu": ["trains", {}], "#/train/12?t=1797640125460": ["train", { id: "12" }],
    "#/equipment/locos": ["equipment", { tab: "locos" }], "#/equipment/eot": ["equipment", { tab: "eot" }],
    "#/equipment/dpu": ["equipment", { tab: "dpu" }], "#/loco/49129c": ["loco", { radio: "49129c" }],
    "#/eot/65914": ["eot-unit", { addr: "65914" }], "#/waysides": ["waysides", {}], "#/wayside/780233507203": ["wayside", { wiu: "780233507203" }],
    "#/itc": ["itc", {}], "#/decoders": ["decoders", {}],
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
  const eot = resolve("#/train/65914/1797651730636");
  assert.deepEqual([eot.params.part, eot.params.t, eot.params.fallback], ["eot:65914:1797651730636", 1797651730636, null]);
  const dpu = resolve("#/dpu/12915");
  assert.deepEqual([dpu.params.part, dpu.params.fallback], ["dpu:12915", "#/raw/dpu?train=12915"]);
});

test("parse splits path and query", () => {
  assert.deepEqual(parse("#/raw/eot?pass=12&by=x"), { parts: ["raw", "eot"], query: { pass: "12", by: "x" } });
  assert.deepEqual(parse("#/eot/a%20b"), { parts: ["eot", "a b"], query: {} });
  assert.deepEqual(parse(""), { parts: [], query: {} });
});
