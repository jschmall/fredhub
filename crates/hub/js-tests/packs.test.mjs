import { test } from "node:test";
import assert from "node:assert/strict";
import * as P from "../static/js/packs.js";
import { exportRows } from "../static/js/line-export.js";
import { detailHtml, mileText } from "../static/js/waysides-model.js";

// Made-up pack with markup in each text: the hub refuses < and >, and the page must not need that.
const X = `<img src=x onerror="a()">`;
const PACK = {
  railroad: 999, line: 1, name: X, revision: 2, directions: "inferred", imported_ms: 1_796_944_675_479, sites: 1,
  license: X, attribution: [X], sources: { s1: X },
  differences: [
    { wiu: "799900101003", name: X, value: "name", local: X, pack: X },
    { wiu: "799900101003", name: null, value: "layout", local: "0,2", pack: "1,3" },
    { wiu: null, name: null, value: "rising", local: "east", pack: "north" },
  ],
};
const CHECK = { ...PACK, replaces: 1, values: 5, not_used: 1, changes: { new: 3, changed: 1, removed: 0 } };

test("the text of a pack is escaped everywhere", () => {
  for (const h of [P.packsHtml({ import: true, packs: [PACK] }), P.checkHtml(CHECK)]) {
    assert.ok(h.includes("&lt;"));
    assert.ok(!/<img|onerror="/i.test(h), h);
  }
});

test("the differences: what is used, and both values", () => {
  const h = P.differencesHtml(PACK.differences);
  assert.match(h, /3 values of yours are different\. fredhub uses yours\./);
  assert.match(h, /Site 799900101003, number of switches and signals: yours is 0 switches, 2 signals, the pack has 1 switch, 3 signals/);
  assert.match(h, /<li>direction of rising numbers: yours is east, the pack has north/);
  assert.match(P.differencesHtml([{ wiu: "799900101003", name: null, value: "signal_directions", local: "2=falling", pack: "" }]),
    /signals with a direction of their own: yours is 2=falling, the pack has none/);
  assert.equal(P.differencesHtml([]), "");
  assert.match(P.differencesHtml(Array(25).fill(PACK.differences[1])), /And 5 more/);
  assert.equal(P.valueText("position", [40.1, -100.25]), "40.1, -100.25");
  assert.equal(P.valueText("equations", ""), "none");
});

test("a check says what changes", () => {
  const h = P.checkHtml(CHECK);
  assert.match(h, /in place of revision 1/);
  assert.match(h, /3 new, 1 changed\. It builds the trains again/);
  assert.match(h, /1 value marked “unknown”/);
  assert.match(P.checkHtml({ ...CHECK, changes: { new: 0, changed: 0, removed: 0 } }), /No value that fredhub uses changes/);
});

test("without a token on the hub there is no form", () => {
  assert.ok(!P.packsHtml({ import: false, packs: [PACK] }).includes("<form"));
  assert.ok(!P.packsHtml({ import: false, packs: [PACK] }).includes("data-pack-remove"));
  assert.match(P.packsHtml({ import: true, packs: [PACK] }), /data-pack-remove="999:1"/);
  assert.match(P.packsHtml({ import: false, packs: [] }), /No pack is installed/);
});

test("the values of a pack are not in the export", () => {
  const w = { railroad: 999, line: 1, subdivision: "Example", name: "CP", lat: 1, lon: 2, position_confidence: "inferred", layout_override: {} };
  const from_pack = { subdivision: "inferred", name: "confirmed", position: "inferred", layout: "inferred" };
  const line = { key: "999:1", railroad: 999, line: 1, label: "x", line_data: true, line_pack: true };
  assert.deepEqual(exportRows([{ ...w, from_pack }], [line]), []);
  assert.equal(exportRows([{ ...w, from_pack: { ...from_pack, name: undefined } }], [line])[0].sites, true);
  // one signal with its own direction: from the pack, or the user's own
  const one = { railroad: 999, line: 1, signal_directions: [{ n: 2, facing: "falling" }] };
  assert.deepEqual(exportRows([{ ...one, from_pack: { signal_directions: "inferred" } }], [line]), []);
  assert.equal(exportRows([{ ...one, from_pack: null }], [line])[0].sites, true);
  assert.equal(exportRows([w], [{ ...line, line_pack: false }])[0].directions, true);
});

test("an approximate mile marker has ~, and the detail names the pack", () => {
  assert.equal(mileText({ milepost: 100.2, milepost_c: "inferred" }, 1), "~100.2");
  assert.equal(mileText({ milepost: 100.2, milepost_c: null }, 1), "100.2");
  const w = { wiu: "799900101003", milepost: 100.2, milepost_c: "inferred", lat: 1, lon: 2, position_error_m: 60, position_source: X, from_pack: { position: "inferred" }, devices: [] };
  const h = detailHtml(w, null, null, { itcLive: true, now: true });
  assert.match(h, /~100\.2/);
  assert.match(h, /Estimated, ±60 m \(data pack\)/);
  assert.ok(!h.includes("<img"));
});
