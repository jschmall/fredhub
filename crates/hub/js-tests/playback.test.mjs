import { test } from "node:test";
import assert from "node:assert/strict";
import * as P from "../static/js/playback-model.js";
import { linePoints } from "../static/js/line-view.js";
import { setZone } from "../static/js/fmt.js";

setZone("UTC");
const T0 = 1_800_000_000_000, MIN = 60_000;
// a made-up line: 4 sites with miles, the last one without a position
const site = (n, more = {}) => ({ wiu: `W${n}`, name: n === 2 ? "CP Hilltop" : "intermediate", milepost: 100 + 2 * n, mp_cont: 100 + 2 * n, group: 10 + n,
  lat: 40 + n / 100, lon: -100, last_ms: T0 + 60 * MIN, states: [[T0 - 5 * MIN, "clear", "clear", "clear"]], ...more });
const pt = (n, min, sure = true) => ({ ms: T0 + min * MIN, wiu: `W${n}`, sure });
const NORTH = { id: 1, class: "train", direction: { value: "north" }, lead: { number: "4417", railroad: "xr", confidence: "probable" }, locos: 2, unit_addr: null,
  heard: [{ source: "itc", start_ms: T0, end_ms: T0 + 12 * MIN }], points: [pt(0, 0), pt(1, 4), pt(2, 8, false), pt(3, 12)],
  rear: [{ ms: T0 + 6 * MIN, wiu: "W1" }, { ms: T0 + 10 * MIN, wiu: "W2" }] };
const EOT = { id: 2, class: "train", direction: { value: null }, lead: null, locos: 0, unit_addr: 12345,
  heard: [{ source: "eot", start_ms: T0 + 5 * MIN, end_ms: T0 + 20 * MIN }], points: [], rear: [] };
const answer = (o = {}) => ({ since_ms: T0 - 10 * MIN, until_ms: T0 + 60 * MIN, data_from_ms: T0 - 99 * MIN,
  line: { key: "802:999", label: "Example Subdivision", line_data: true, rising: "north", falling: "south", equations: [], station_mp_cont: 103 }, lines: [],
  waysides: [site(0), site(1), site(2), site(3, { lat: null, lon: null })], trains: [NORTH, EOT], other_lines: [], others: {}, itc_gaps: [], truncated: {}, ...o });
const at = (p, min, i = 0) => P.placeAt(p.trains[i], T0 + min * MIN);

test("a place is measured at a site and estimated between two", () => {
  const p = P.prepare(answer());
  assert.deepEqual([at(p, 0).head, at(p, 0).sure], [100, true]);
  assert.deepEqual([at(p, 1).head, at(p, 1).sure], [100.5, false]);
  // within the time error of the site it is still the site; after that, an estimate
  assert.equal(P.placeAt(p.trains[0], T0 + 4 * MIN + P.AT_SITE_MS).sure, true);
  assert.equal(P.placeAt(p.trains[0], T0 + 4 * MIN + P.AT_SITE_MS + 1).sure, false);
  // a time that the hub estimated is never measured, also at the site
  assert.deepEqual([at(p, 8).head, at(p, 8).sure], [104, false]);
});

test("no place before the first evidence or after the last", () => {
  const p = P.prepare(answer());
  assert.equal(P.placeAt(p.trains[0], T0 - 1), null);
  assert.equal(at(p, 12).head, 106);
  assert.equal(P.placeAt(p.trains[0], T0 + 12 * MIN + 1), null);
  assert.equal(at(p, 6, 1), null, "a rear device alone has no place");
});

test("the rear only between two rear times, and never before the front", () => {
  const p = P.prepare(answer());
  assert.equal(at(p, 5).rear, null);
  assert.equal(at(p, 6).rear, 102);
  assert.equal(at(p, 8).rear, 103);
  assert.equal(at(p, 11).rear, null);
  const bad = P.prepare(answer({ trains: [{ ...NORTH, rear: [{ ms: T0 + MIN, wiu: "W2" }, { ms: T0 + 2 * MIN, wiu: "W3" }] }] }));
  assert.equal(at(bad, 1.5).rear, null);
});

test("falling miles, one point, and two points at one time", () => {
  const south = { ...NORTH, points: [pt(2, 0), pt(1, 4)], rear: [] };
  assert.deepEqual([at(P.prepare(answer({ trains: [south] })), 2).head, at(P.prepare(answer({ trains: [south] })), 2).rising], [103, false]);
  const one = P.prepare(answer({ trains: [{ ...NORTH, points: [pt(1, 4)], rear: [] }] }));
  assert.equal(at(one, 4).head, 102);
  assert.equal(P.placeAt(one.trains[0], T0 + 4 * MIN + 1), null);
  const same = P.prepare(answer({ trains: [{ ...NORTH, points: [pt(1, 4), pt(2, 4)], rear: [] }] }));
  assert.ok(Number.isFinite(at(same, 4).head));
});

test("trains without a place are in the list only while they are heard", () => {
  const p = P.prepare(answer());
  const ids = (min) => { const x = P.trainsAt(p, T0 + min * MIN); return [x.placed.map((y) => y.train.id), x.listed.map((y) => y.id)]; };
  assert.deepEqual(ids(-1), [[], []]);
  assert.deepEqual(ids(5), [[1], [2]]);
  assert.deepEqual(ids(13), [[], [2]]);
  assert.deepEqual(ids(20), [[], [2]]);
  assert.deepEqual(ids(20.1), [[], []]);
  const h = P.listHtml(p, P.trainsAt(p, T0 + 5 * MIN), T0 + 5 * MIN);
  assert.match(h, /XR 4417<\/a>.*likely, 2 locomotives, Northbound.*Estimated.*Between Mile 102 and CP Hilltop\./);
  assert.match(h, /Rear device 12345<\/a>.*No place.*No signal shows where this train was\. Heard by: Rear device\./);
  assert.match(P.listHtml(p, P.trainsAt(p, T0), T0), /Measured.*At Mile 100\./);
  assert.match(P.listHtml(p, P.trainsAt(p, T0 + 30 * MIN), T0 + 30 * MIN), /No train at this time/);
});

test("text from outside is escaped", () => {
  const p = P.prepare(answer({ trains: [{ ...NORTH, lead: { number: "<b>1", railroad: "x" } }], waysides: [site(0), site(1), site(2, { name: "<i>x" }), site(3)] }));
  const now = P.trainsAt(p, T0 + 5 * MIN);
  for (const h of [P.listHtml(p, now, T0 + 5 * MIN), P.diagramSvg(p, now, T0 + 5 * MIN)]) assert.doesNotMatch(h, /<b>1|<i>x/);
});

test("a line without miles: the sites in words, no place", () => {
  const bare = [0, 1, 2, 3].map((n) => site(n, { mp_cont: null, milepost: null, name: null, lat: null, lon: null }));
  const p = P.prepare(answer({ waysides: bare, line: { key: "802:1", label: "line 1", line_data: false } }));
  const now = P.trainsAt(p, T0 + 5 * MIN);
  assert.deepEqual([now.placed.length, now.listed.length], [0, 2]);
  assert.match(P.listHtml(p, now, T0 + 5 * MIN), /Between Signal site W1 and Signal site W2\. fredhub does not know the mile markers/);
  assert.equal(P.diagramSvg(p, now, T0 + 5 * MIN), "");
  assert.match(P.noMapWhy(p, { map: true }), /no rail information/);
  // one site of the train without miles: no place for the whole train
  const part = P.prepare(answer({ waysides: [site(0), site(1), site(2, { mp_cont: null }), site(3)] }));
  assert.equal(at(part, 1), null);
});

test("why there is no map", () => {
  const p = P.prepare(answer());
  assert.equal(P.noMapWhy(p, { map: true }), null);
  assert.match(P.noMapWhy(p, { map: false, map_off: true }), /off in the settings/);
  assert.match(P.noMapWhy(p, { map: false }), /position of the receiver/);
  assert.match(P.noMapWhy(P.prepare(answer({ line: null, waysides: [] })), { map: true }), /did not hear a signal site/);
  assert.match(P.noMapWhy(P.prepare(answer({ waysides: [site(0), site(3, { lat: null })] })), { map: true }), /positions of the signal sites/);
});

test("the map shows no place past the last site with a position", () => {
  const p = P.prepare(answer()), pts = linePoints({ waysides: p.waysides });
  assert.deepEqual(P.onMap(pts, at(p, 1)).at.map((x) => +x.toFixed(4)), [40.0025, -100]);
  assert.equal(P.onMap(pts, at(p, 11)), null);
  assert.equal(P.onMap(pts, at(p, 7)).band.length > 1, true);
  assert.deepEqual(P.onMap(pts, at(p, 1)).band, []);
  assert.match(P.listHtml(p, P.trainsAt(p, T0 + 11 * MIN), T0 + 11 * MIN, { mapped: (x) => !!P.onMap(pts, x) }), /The map does not have the position/);
});

test("signals: the last state, but not in a gap, after a long silence, or before the first state", () => {
  const states = [[T0, "clear", "stop", "stop"], [T0 + 10 * MIN, "unknown", "clear", "unknown"]];
  const p = P.prepare(answer({ itc_gaps: [[T0 + 20 * MIN, T0 + 30 * MIN]] }));
  const s = (min, w = site(0, { states, last_ms: T0 + 40 * MIN })) => P.signalsAt(p, w, T0 + min * MIN).all;
  assert.equal(s(-1), "none");
  assert.equal(s(0), "stop");
  assert.equal(s(10), "unknown", "an unknown code stays unknown");
  assert.equal(s(20), "none");
  assert.equal(s(30), "unknown");
  assert.equal(s(70), "unknown");
  assert.equal(s(71), "none");
  assert.equal(s(5, site(0, { states, last_ms: null })), "none");
});

test("time: the range, a new hub, an empty hub, and steps", () => {
  const p = P.prepare(answer());
  assert.deepEqual([p.from, p.to], [T0 - 10 * MIN, T0 + 60 * MIN]);
  const young = P.prepare(answer({ data_from_ms: T0 }));
  assert.equal(young.from, T0);
  assert.match(P.notes(young).join(" "), /data only from/);
  const empty = P.prepare(answer({ data_from_ms: null, trains: [], waysides: [], line: null }));
  assert.equal(empty.from, empty.to);
  assert.equal(P.clampTime(empty, NaN), empty.to);
  assert.match(P.stripSvg(empty), /^<svg/);
  assert.equal(P.clampTime(p, NaN), p.from);
  assert.equal(P.step(p, T0, 100, 60), T0 + 6000);
  assert.equal(P.step(p, T0, 50_000, 10), T0 + 10_000, "a tab that was asleep does not jump");
  assert.equal(P.step(p, p.to - 5, 100, 300), p.to);
});

test("time strip and notes", () => {
  const second = { ...NORTH, id: 3, points: [pt(0, 10), pt(1, 14)] };
  const p = P.prepare(answer({ trains: [NORTH, second, EOT], itc_gaps: [[T0 + 20 * MIN, T0 + 30 * MIN]], others: { idle: 1, locos_only: 2 },
    other_lines: [{ key: "802:1", label: "line 1", trains: 1 }], truncated: { trains: true, signals: true } }));
  assert.deepEqual(P.busy(p), [[T0, T0 + 14 * MIN]]);
  assert.equal(P.stripSvg(p).match(/class="gap"/g).length, 1);
  const n = P.notes(p).join(" ");
  for (const re of [/shaded parts/, /line 1 \(1 train\)/, /3 records without a moving train are/, /too many trains/, /too many signal changes/]) assert.match(n, re);
  assert.deepEqual(P.notes(P.prepare(answer())), []);
});

test("the track diagram marks estimates", () => {
  const p = P.prepare(answer());
  const d = (min) => P.diagramSvg(p, P.trainsAt(p, T0 + min * MIN), T0 + min * MIN);
  assert.match(d(1), /class="pb-train est".*XR 4417 \(estimated\)/);
  assert.match(d(0), /class="pb-train sure"/);
  assert.doesNotMatch(d(0), /\(estimated\)/);
  assert.match(d(7), /pb-tail/);
  assert.match(d(1), /4 signal sites and 1 train\./);
});

test("the diagram does not cut off a name at its ends", () => {
  const anchor = (trains, min) => {
    const p = P.prepare(answer({ trains }));
    return /class="ld-lbl"[^>]*text-anchor="(\w+)"/.exec(P.diagramSvg(p, P.trainsAt(p, T0 + min * MIN), T0 + min * MIN))[1];
  };
  assert.deepEqual([anchor([NORTH], 0), anchor([NORTH], 7)], ["start", "end"]);
  const south = { ...NORTH, points: [pt(3, 0), pt(1, 8)], rear: [] };
  assert.deepEqual([anchor([south], 0), anchor([south], 6)], ["end", "start"]);
});
