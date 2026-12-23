import { test } from "node:test";
import assert from "node:assert/strict";
import * as E from "../static/js/line-export.js";

// Made-up lines: 999:1 with everything, 999:2 only heard, 998:7 with sites only.
const site = (railroad, line, o = {}) => ({ railroad, line, last_ms: 1, name: null, milepost: null, lat: null, lon: null, layout_override: null, ...o });
const SITES = [site(999, 1, { milepost: 0 }), site(999, 2), site(998, 7, { name: "CP Test", last_ms: null })];
const LINES = [
  { key: "999:1", railroad: 999, line: 1, label: "Example <Sub>", line_data: true },
  { key: "999:2", railroad: 999, line: 2, label: "line 2", line_data: false },
  { key: "998:7", railroad: 998, line: 7, label: "line 7", line_data: false },
];
const rows = E.exportRows(SITES, LINES);

test("only lines with imported data have an export", () => {
  assert.deepEqual(rows.map((r) => [r.key, r.sites, r.directions]), [["999:1", true, true], ["998:7", true, false]]);
  assert.deepEqual(E.exportRows(null, null), []);
  assert.equal(E.exportHtml([]), "");
});

test("the links: the note only in its own file, names escaped", () => {
  const h = E.exportHtml(rows);
  assert.match(h, /Example &lt;Sub&gt;/);
  assert.deepEqual([...h.matchAll(/href="([^"]+)"/g)].map((m) => m[1]), [
    "api/itc/waysides/export?line=999%3A1", "api/itc/lines/export?line=999%3A1", "api/itc/lines/export?line=999%3A1&amp;notes=1",
    "api/itc/waysides/export?line=998%3A7",
  ]);
});
