import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as W from "../static/js/waysides-model.js";

// A made-up line (railroad 999, line 1): three waysides at MP 100, 101, 102 whose signal 1 faces
// south and signal 2 north, one wayside heard on no milepost, and a northbound train.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const H = 60 * MIN;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : NOW - 3 * H }])),
}, NOW));
const subsets = (list) => list.reduce((a, s) => a.flatMap((x) => [x, [...x, s]]), [[]]);

const T = NOW - 2 * H;
const sig = (code, aspect) => ({ device: "signal", code, aspect, c: "inferred" });
const seg = (a, b, rising, falling, codes = [3, 3]) => ({ start_ms: a, end_ms: b, heard: true, rising, falling, all: rising === "restricting" || falling === "restricting" ? "restricting" : rising, codes });
const both = [{ n: 1, facing: "falling" }, { n: 2, facing: "rising" }];
const head = (k) => T + H + k * 2 * MIN;
const ways = [100, 101, 102].map((mp, k) => ({
  wiu: `79990010${10 + 2 * k}03`, name: k === 1 ? "CP Test" : "intermediate", milepost: mp, mp_cont: mp, group: 10 + 2 * k,
  signals: both, changes: 3, changes_24h: 7 + k,
  segments: [seg(T, head(k), "clear", "clear"), seg(head(k), head(k) + 4 * MIN, "restricting", "clear", [3, 14]),
    seg(head(k) + 4 * MIN, NOW, "clear", "clear")],
}));
const HIST = {
  line: { key: "999:1", railroad: 999, line: 1, label: "Example Sub", rising: "north", falling: "south", line_data: true, station: true, station_mp_cont: 101.5 },
  lines: [{ key: "999:1", label: "Example Sub", waysides: 4, line_data: true, station: true }, { key: "999:2", label: "line 2", waysides: 1, line_data: false }],
  since_ms: T, until_ms: NOW,
  waysides: [...ways, { wiu: "799900101603", name: null, milepost: null, mp_cont: null, signals: [], changes: 0, changes_24h: 0,
    segments: [{ start_ms: T, end_ms: NOW, heard: false, rising: null, falling: null, all: null, codes: [] }] }],
  passages: ways.map((w, k) => ({
    record_id: 7, wiu: w.wiu, signal: 2, head_ms: head(k), clear_ms: k === 2 ? head(k) + 50 * MIN : head(k) + 4 * MIN,
    clear_after_s: k === 2 ? 3000 : 240, late: k === 2, from: 3, to: 14, from_aspect: "clear", to_aspect: "restricting",
  })),
  trains: [{ id: 7, anchor_ms: head(1) + MIN, direction: "north", lead: { radio_id: "aa0001", number: "4417", railroad: "xr" }, locos: 2, unit_addr: 12345, sources: ["itc", "eot"], late_after_s: 720 }],
};
const LIST = [
  ...ways.map((w, k) => ({ wiu: w.wiu, railroad: 999, line: 1, name: w.name, milepost: w.milepost, lat: 45 + k / 100, lon: -120,
    last_ms: NOW - 5 * MIN, since_ms: k === 0 ? NOW - MIN : NOW - 3 * H, changes: 30,
    devices: k === 1 ? [{ device: "switch", state: "normal" }, { device: "switch", state: "reverse" }, sig(15, "stop"), sig(22, null)] : [sig(3, "clear"), sig(14, "restricting")],
    layout: { switches: k === 1 ? 2 : 0, signals: 2 }, layout_c: k === 1 ? "mismatch" : "inferred" })),
  { wiu: "799900101603", railroad: 999, line: 1, name: null, milepost: null, lat: null, last_ms: NOW - 30 * H, since_ms: NOW - 30 * H, devices: [], layout: null },
  { wiu: "799900202003", railroad: 999, line: 2, name: "Other", milepost: 50, last_ms: NOW, devices: [] },
];

test("labels: own names, generic intermediate signals by milepost, WIU parts", () => {
  assert.deepEqual(W.label({ name: "CP Test", milepost: 101 }), { text: "CP Test", kind: null, own: true });
  assert.deepEqual(W.label({ name: "intermediate", milepost: 123.4 }), { text: "Mile 123.4", kind: "intermediate", own: false });
  assert.deepEqual(W.label({ name: "Intermediate signal", milepost: 3 }), { text: "Mile 3", kind: "intermediate", own: false });
  assert.equal(W.label({ name: "", milepost: 12.34 }).text, "Mile 12.3");
  assert.equal(W.label({ name: null, wiu: "799900101603" }).text, "Signal site 16");
  assert.equal(W.wiuText("799900101203"), "7 999 001 012 03");
  assert.equal(W.wiuText("x"), "x");
});

test("lanes: one per wayside, highest milepost on top, parts at the segments' times", () => {
  const m = W.lanesModel(HIST, { now: NOW });
  // highest milepost on top, the wayside without a milepost at the bottom
  assert.deepEqual(m.lanes.map((l) => l.milepost), [102, 101, 100, null]);
  for (const ln of m.lanes) {
    const w = HIST.waysides.find((x) => x.wiu === ln.wiu);
    if (!ln.split) {
      assert.equal(ln.parts.length, w.segments.length);
      assert.equal(ln.parts[0].cls, "none"); // not heard
      continue;
    }
    // split lanes: two halves per segment, rising on top, the segment's classes
    assert.equal(ln.parts.length, 2 * w.segments.length);
    w.segments.forEach((s, i) => {
      const [up, down] = [ln.parts[2 * i], ln.parts[2 * i + 1]];
      assert.equal(up.x, m.sx(s.start_ms));
      assert.equal(+(up.x + up.w).toFixed(1), m.sx(s.end_ms));
      assert.deepEqual([up.side, up.cls, down.side, down.cls], ["rising", s.rising, "falling", s.falling]);
      assert.ok(up.y < down.y);
    });
  }
  // contiguous: each part starts where the one before ended
  const ln = m.lanes[1];
  for (let i = 2; i < ln.parts.length; i += 2) assert.equal(ln.parts[i].x, +(ln.parts[i - 2].x + ln.parts[i - 2].w).toFixed(1));
  // the station between MP 102 and 101
  assert.ok(m.station.y > m.lanes[0].top && m.station.y < m.lanes[1].top);
  // without line data: no halves, the most restrictive of all signals
  const one = W.lanesModel({ ...HIST, waysides: [{ ...ways[0], signals: [{ n: 1, facing: null }, { n: 2, facing: null }] }] }, { now: NOW });
  assert.equal(one.lanes[0].split, false);
  assert.deepEqual(one.lanes[0].parts.map((p) => p.cls), ["clear", "restricting", "clear"]);
});

test("train passages: heads joined into a path, late signal changes drawn apart", () => {
  const m = W.lanesModel(HIST, { now: NOW });
  assert.equal(m.paths.length, 1);
  const p = m.paths[0];
  assert.equal(p.heads.length, 3);
  assert.deepEqual(p.heads.map((h) => h.ms), [head(0), head(1), head(2)]);
  // northbound: climbs (y falls) from MP 100 to 102; the north-facing signal: the upper half
  assert.ok(p.heads[0].y > p.heads[2].y);
  assert.equal(p.heads[1].y, +(m.lanes[1].top + 14 / 4).toFixed(1));
  // a head at a wayside without a milepost: a dot, not on the path
  const off = W.lanesModel({ ...HIST, passages: [...HIST.passages, { ...HIST.passages[0], wiu: "799900101603", head_ms: head(3) }] }, { now: NOW });
  assert.deepEqual([off.paths[0].heads.length, off.paths[0].loose.length], [3, 1]);
  assert.equal(p.clears.length, 2);
  assert.deepEqual(p.notRear.map((q) => q.p.wiu), [ways[2].wiu]);
  const svg = W.lanesSvg(m, { names: { rising: "north", falling: "south" } });
  assert.equal((svg.match(/class="ln-late"/g) || []).length, 1);
  assert.equal((svg.match(/class="ln-clr"/g) || []).length, 2);
  assert.match(svg, /The signal changed 50 minutes after the front passed\. This is too late for the rear of this train\./);
  assert.match(svg, /href="#\/train\/7\?t=/);
  assert.match(svg, /XR 4417, rear device 12345/);
  const legend = W.lanesLegend(m, { rising: "north", falling: "south" });
  assert.match(legend, /Late signal change, not used/);
  assert.match(legend, /Upper half: signals for northbound trains\. Lower half: signals for southbound trains\./);
  // without direction names: by the mile markers
  assert.match(W.lanesLegend(m), /Upper half: signals for trains to the higher mile markers/);
  // no now line when not asked (ITC not live)
  assert.doesNotMatch(W.lanesSvg(m, { nowLine: false }), /ln-now/);
  assert.match(W.lanesSvg(m, { nowLine: true }), /ln-now/);
});

/** HIST with other fields on the block clear of the passage `k` (0 and 1 are not late, 2 is late). */
const withClear = (k, f) => ({ ...HIST, passages: HIST.passages.map((p, i) => (i === k ? { ...p, ...f } : p)) });
const drawn = (h) => {
  const m = W.lanesModel(h, { now: NOW });
  const [p] = m.paths;
  return { rear: p.clears.map((q) => q.p.wiu), not: p.notRear.map((q) => q.p.wiu), svg: W.lanesSvg(m), legend: W.lanesLegend(m) };
};
const cell = (h, k) => W.passedHtml(W.passedTrains(h, ways[k].wiu), W.view(src(S.ALL), h), { now: NOW });

test("a clear that the model rejects, but is not late: apart, and without a reason", () => {
  const h = withClear(1, { clear_rear: false });
  const d = drawn(h);
  assert.deepEqual([d.rear, d.not], [[ways[0].wiu], [ways[1].wiu, ways[2].wiu]]);
  assert.doesNotMatch(d.svg, /class="ln-rear"/, "one rear point: no line");
  assert.equal((d.svg.match(/class="ln-late"/g) || []).length, 2);
  assert.match(d.svg, /The signal changed 4 minutes after the front passed\. This is not the rear of this train\./);
  assert.match(d.svg, /This is too late for the rear of this train\./, "the late one keeps its text");
  // the legend is right for both kinds
  assert.match(d.legend, /Not the rear of the train, not used/);
  assert.doesNotMatch(d.legend, /Late signal change/);
  // the table keeps the time
  const t = cell(h, 1);
  assert.match(t, /\(4 minutes later\)<\/span> <span class="term late"[^>]*>Not the rear of this train, not used</);
  assert.doesNotMatch(t, /too late|Late signal change/);
});

test("late clears: the model wins, and an old record without clear_rear uses the delay", () => {
  // late and not the rear
  let d = drawn(withClear(2, { clear_rear: false }));
  assert.deepEqual([d.rear.length, d.not], [2, [ways[2].wiu]]);
  assert.match(d.legend, /Late signal change, not used/);
  assert.match(cell(withClear(2, { clear_rear: false }), 2), />Late signal change, not used</);
  // late, but the model takes it as the rear
  const h = withClear(2, { clear_rear: true });
  d = drawn(h);
  assert.deepEqual([d.rear.length, d.not.length], [3, 0]);
  assert.doesNotMatch(d.legend, /not used/);
  assert.doesNotMatch(cell(h, 2), /not used/);
  // the field missing or null
  for (const f of [{}, { clear_rear: null }]) assert.deepEqual(drawn(withClear(2, f)).not, [ways[2].wiu]);
  assert.equal(W.isRear({ clear_ms: null, clear_rear: null, late: null }), false);
});

test("table: the line's waysides by milepost, filters and cells", () => {
  const rows = W.tableRows(LIST, HIST);
  assert.deepEqual(rows.map((r) => r.milepost), [102, 101, 100, null]); // line 2 left out
  assert.equal(rows[0].changes_24h, 9);
  const v = W.view(src(S.ALL), HIST);
  const f = (o) => W.filterRows(rows, o, NOW, v).map((r) => r.wiu);
  assert.equal(f({ f: "24h" }).length, 3);
  assert.equal(f({ f: "all" }).length, 4);
  assert.deepEqual(f({ f: "now" }), [ways[0].wiu]);
  assert.deepEqual(f({ f: "mismatch" }), [ways[1].wiu]);
  assert.deepEqual(f({ f: "nopos" }), ["799900101603"]);
  assert.deepEqual(f({ f: "all", q: "cp t" }), [ways[1].wiu]);
  assert.deepEqual(f({ f: "all", q: "7 999 001 012" }), [ways[1].wiu]);
  assert.deepEqual(f({ f: "all", q: "102" }), [ways[2].wiu]);
  assert.deepEqual(W.filterCounts(rows), { mismatch: 1, nopos: 1 });
  // "Changed in the last 10 minutes" needs ITC live
  assert.equal(W.filterRows(rows, { f: "now" }, NOW, { now: false }).length, 4);
  const html = W.tableHtml(rows, v, ways[1].wiu, NOW);
  assert.match(html, /<tr class="row sel" data-wiu="799900101203">/);
  assert.match(html, /<span class="sw"[^>]*>Main route<\/span><span class="sw r"[^>]*>Other route</);
  assert.match(W.layoutHtml(LIST[1]), /2 switches, 2 signals <span class="dis"[^>]*>does not agree with the list</);
  assert.match(html, /data-tip="Unknown\. [^"]*Signal code: 22\."/); // code not in the table
  assert.match(html, /<span class="muted">Signal<\/span>/);
  assert.match(html, /just now/);
  assert.doesNotMatch(W.tableHtml(rows, { ...v, now: false, itcLive: false }, null, NOW), /just now/);
  assert.match(W.tableHtml(rows, { ...v, itcLive: false }, null, NOW), /row stale/);
});

test("detail: signals with their facing, trains that passed with the late clear, changes", () => {
  const v = W.view(src(S.ALL), HIST);
  const w = LIST[2];
  const h = { ...ways[2], history: [
    { ts_ms: head(2) + 50 * MIN, devices: w.devices, changed: [{ device: "signal", i: 1, from: 14, from_name: "restricting", to: 8, to_name: "approach" }] },
    { ts_ms: head(2), devices: w.devices, changed: [{ device: "signal", i: 1, from: 3, from_name: "clear", to: 14, to_name: "restricting" }] },
    { ts_ms: T, devices: w.devices, changed: [] },
  ] };
  const html = W.detailHtml(w, h, HIST, v, { names: { rising: "north", falling: "south" }, now: NOW, rangeLabel: "last 24 h" });
  assert.match(html, /Signal 1<\/td><td>For southbound trains/);
  assert.match(html, /Signal 2<\/td><td>For northbound trains/);
  assert.match(html, /<b>Mile 102<\/b>/);
  assert.match(html, /class="term late"[^>]*>Late signal change, not used</);
  assert.match(html, /Signal 2: Clear, then Very slow/);
  assert.match(html, /Signal 2: Very slow, then Caution/);
  assert.match(html, /First report/);
  assert.match(html, /href="#\/train\/7\?t=/);
  assert.equal(W.passedTrains(HIST, ways[0].wiu)[0].late, false);
  assert.match(W.detailHtml(null, null, HIST, v), /Select a signal site/);
});

test("hidden groups for each of the 16 decoder subsets", () => {
  const noUnit = { ...HIST, trains: HIST.trains.map((t) => ({ ...t, unit_addr: null })) };
  const none = { ...HIST, passages: [], trains: [] };
  for (const live of subsets(S.ALL)) {
    const s = src(live);
    const itc = live.includes("itc"), eot = live.includes("eot");
    // recorded on a train: always shown, the chip dashed when not live
    const v = W.view(s, HIST);
    assert.deepEqual([v.road, v.eot], [{ live: itc }, { live: eot }], live.join());
    assert.equal(v.now, itc);
    assert.equal(W.notLiveText(v) == null, itc);
    if (!itc) assert.match(W.notLiveText(v), /sent no report after .*last known signals/);
    // no EOT unit recorded: the EOT group only while EOT is live
    const v2 = W.view(s, noUnit);
    assert.equal(v2.eot != null, eot);
    assert.equal(v2.hidden.includes("eot"), !eot);
    const ph = W.passedHtml(W.passedTrains(noUnit, ways[0].wiu), v2);
    assert.equal(/Rear device/.test(ph), eot);
    assert.match(ph, /<th>Locomotives</);
    // no trains at all: the road number group follows ITC
    const v3 = W.view(s, none);
    assert.equal(v3.road != null, itc);
    // the history itself never hides: lanes and table are drawn for every subset
    assert.equal(W.lanesModel(HIST, { now: NOW }).lanes.length, 4);
  }
});
