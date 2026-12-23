import { test } from "node:test";
import assert from "node:assert/strict";
import * as R from "../static/js/rail-info.js";

// Made-up lines: 999:1 complete, 999:2 with gaps, 998:7 imported but never heard.
const sig = (code, aspect) => ({ device: "signal", code, aspect });
const site = (wiu, line, o = {}) => ({ wiu, railroad: 999, line, last_ms: 1, name: null, milepost: null, lat: null, lon: null, devices: [], ...o });
const full = { milepost: 100.5, lat: 40, lon: -100, devices: [sig(3, "clear")] };
const SITES = [
  site("799900101003", 1, full),
  site("799900201003", 2, { devices: [sig(4), sig(9)] }),
  site("799900201203", 2, { milepost: 12, name: "CP\tTest", devices: [{ device: "switch", state: "normal" }] }),
  site("799900201403", 2, { ...full, devices: [] }),
  site("799900201603", 2, { last_ms: null }), // imported, not heard
  { ...site("799800701003", 7), railroad: 998, last_ms: null },
];
const LINES = [
  { railroad: 999, line: 1, label: "Example <Sub>", line_data: true },
  { railroad: 999, line: 2, label: "line 2", line_data: false },
  { railroad: 998, line: 7, label: "line 7", line_data: false },
];
const rows = R.railRows(SITES, LINES);

test("a row counts only heard sites, and a line that was not heard has no row", () => {
  assert.deepEqual(rows.map((r) => [r.line, r.heard, r.miles, r.positions, r.directions, r.codes]), [[1, 1, 1, 1, true, "known"], [2, 3, 2, 1, false, "unknown"]]);
  assert.deepEqual(rows[1].missing.map((w) => w.wiu), ["799900201003", "799900201203"]);
  assert.deepEqual(R.railRows(null, null), []);
});

test("signal codes: known, some, unknown, none heard", () => {
  assert.equal(R.codesState([{ devices: [sig(3, "clear"), sig(4)] }]), "part");
  assert.equal(R.codesState([{ devices: [sig(null)] }, { devices: null }]), "none");
});

test("the title names what is missing, and only that", () => {
  assert.equal(R.railSummary(rows.slice(0, 1), true), "Complete");
  assert.equal(R.railSummary(rows.slice(0, 1), false), "Missing: position of the receiver");
  assert.equal(R.railSummary(rows, true), "Missing: mile markers, positions, directions, signal codes");
  assert.equal(R.railSummary([], true), "No signal site heard");
});

test("the files to copy: the columns of the import, no tab inside a name, known values kept", () => {
  assert.equal(R.sitesTsv(rows), "wiu\tname\tmilepost\n799900201003\t\t\n799900201203\tCP Test\t12");
  assert.equal(R.linesTsv(rows), "railroad\tline\trising\tfalling\tfirst_signal\n999\t2\t\t\t");
});

test("the card: steps only for what is missing, and names are escaped", () => {
  const ok = R.railHtml(rows.slice(0, 1), true);
  assert.match(ok, /Example &lt;Sub&gt;/);
  assert.doesNotMatch(ok, /<h3>|data-copy/);
  const h = R.railHtml(rows, false);
  for (const t of ["Position of the receiver", "Mile markers and positions", "Directions", "Signal codes"]) assert.ok(h.includes(`<h3>${t}</h3>`), t);
  assert.match(h, /2 signal sites without a mile marker or a position/);
  assert.match(R.railHtml([], true), /heard no signal site/);
});
