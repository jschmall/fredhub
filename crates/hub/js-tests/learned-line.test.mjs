import { test } from "node:test";
import assert from "node:assert/strict";
import * as L from "../static/js/learned-line.js";
import { linesTsv } from "../static/js/rail-info.js";

// Made-up line 999:2.
const way = (g, name, up, down) => ({ wiu: `7999002${g}03`, name, group: +g, minutes: +g, signals: [{ n: 1, facing: down ? "falling" : null, trains: down }, { n: 2, facing: up ? "rising" : null, trains: up }] });
const part = {
  waysides: [way("010", "CP <A>", 9, 8), way("020", "intermediate", 9, 0), way("030", null, 7, 8), way("040", "CP Hilltop", 6, 8)],
  group_order: true, first_signal: "falling", first_signal_exceptions: 0, trains_rising: 9, trains_falling: 8, differs: [],
  trains: [{ direction: "rising", start_ms: 0, end_ms: 1_800_000, from_wiu: "a", to_wiu: "b", waysides: 4 }],
};
const line = { railroad: 999, line: 2, state: "learned", line_data: false, heard: 5, parts: [part], unplaced: [{ wiu: "799900205003", name: null, group: 50, reason: "other_track" }] };
const answer = (...lines) => ({ now_ms: 1, days: 30, status: "inferred", lines });

test("the order, the facing and the trains, with the ends as names and no compass direction", () => {
  const h = L.learnedHtml(answer(line), [{ railroad: 999, line: 2, label: "example sub" }]);
  assert.match(h, /Example sub/);
  assert.match(h, /4 signal sites in order<\/b>, from CP &lt;A&gt; to CP Hilltop\. 17 trains: 9 towards CP Hilltop, 8 towards CP &lt;A&gt;/);
  assert.match(h, /towards CP Hilltop, past 4 signal sites/);
  assert.match(h, /799900202003/); // "intermediate" is not a name
  assert.match(h, /data-l="Direction unknown">1</);
  assert.match(h, /799900205003: it shares almost no trains/);
  assert.doesNotMatch(h, /<A>|bound|undefined|NaN/);
});

test("no trains, no codes, nothing heard, not loaded", () => {
  assert.match(L.learnedHtml(answer({ ...line, state: "too_few_trains", parts: [] })), /Not enough trains yet/);
  assert.doesNotMatch(L.learnedHtml(answer({ ...line, state: "too_few_trains", parts: [] })), /Without a place/);
  assert.match(L.learnedHtml(answer({ ...line, state: "no_codes", parts: [] })), /signal codes is not known/);
  assert.match(L.learnedHtml(answer()), /heard no signal changes/);
  assert.match(L.learnedHtml(null), /Please wait/);
});

test("two parts, and signals that do not agree with the import", () => {
  const h = L.learnedHtml(answer({ ...line, parts: [{ ...part, differs: [{ wiu: "x", name: "CP Hilltop", n: 2, learned: "falling", imported: "rising", trains: 12 }] }, part] }));
  assert.match(h, /how these 2 parts connect/);
  assert.match(h, /fredhub uses the imported ones/);
  assert.match(h, /CP Hilltop, signal 2: the trains show the other direction \(12 trains\)\. To use it: <code>2=falling<\/code>/);
  assert.match(h, /<code>signal_directions<\/code>/);
});

test("the lines file gets first_signal only when it is known", () => {
  const rows = [{ railroad: 999, line: 2, directions: false }, { railroad: 999, line: 3, directions: false }];
  const f = L.firstSignals(answer(line, { ...line, line: 3, parts: [part, part] }));
  assert.deepEqual(f, { "999:2": "falling" });
  assert.equal(linesTsv(rows, f), "railroad\tline\trising\tfalling\tfirst_signal\n999\t2\t\t\tfalling\n999\t3\t\t\t");
});
