import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import * as S from "../static/js/sources.js";
import { setZone, REASONS, reasonText } from "../static/js/fmt.js";
import * as P from "../static/js/train-model.js";

// Made-up record (railroad "XR", invented numbers, units and mileposts), as /api/trains/{id} sends it.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
setZone("UTC");

const src = (live, bands = {}) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : null }])),
  dpu_bands: bands,
}, NOW));

/** Waysides every 2 mi, falling mileposts, 2.5 min apart (48 mph). The train is 1.6 mi long: the
 *  signal clears 2 min after the front is at the next one, so 4.5 min after the front passed it. */
function waysides() {
  return [120, 118, 116, 114, 112, 110].map((mp, i) => ({
    wiu: `w${i}`, group: 90 - i, name: `Signal ${mp * 10}`, milepost: mp, mp_cont: mp, head_ms: NOW - 40 * MIN + i * 150_000,
    clear_ms: i < 5 ? NOW - 35.5 * MIN + i * 150_000 : null, from: 3, to: 15, from_aspect: "clear", to_aspect: "stop",
    aspect_status: "inferred", signal: 1,
    ...(i ? { leg: { mph: 48, error_mph: 7 } } : { none: { leg: "first_wayside" } }),
    ...(i === 5 ? { none: { clear: "no_block_clear_heard" } } : {}),
  }));
}

const full = () => ({
  id: 289, class: "train", anchor_ms: NOW - 32 * MIN, sources: ["eot", "hot", "itc", "dpu"],
  parts: ["eot:13579:1", "track:999-1:f:w0:1", "visit:1", "dpu:7"],
  line: { railroad: 999, line: 1, rising: "north", falling: "south" },
  at_station: { head_ms: NOW - 32 * MIN, error_s: 18, method: "interpolated", confidence: "estimated", source: "itc", station_milepost: 112.6, station_mp_cont: 112.6 },
  direction: { value: "south", disagree: false, sources: [
    { method: "wayside_sequence", value: "south", confidence: "inferred", source: "itc", waysides: 6 },
    { method: "handover", value: "south", confidence: "probable", source: "itc", radio_id: "49ff01" },
    { method: "base_order", value: "north", confidence: "possible", source: "itc", radio_id: "49ff29" },
  ] },
  waysides: waysides(),
  legs: [{ mph: 48 }],
  locos: [
    { radio_id: "49ff29", railroad: "xr", number: "2291", handover: { from: "48ff11", to: "48ff12", ms: NOW - 27 * MIN, offset_s: 317 }, confidence: "possible" },
    { radio_id: "49ff01", railroad: "xr", number: "4417", handover: { from: "48ff11", to: "48ff12", ms: NOW - 31 * MIN, offset_s: 82 }, confidence: "probable" },
  ],
  speeds: { wayside: { mph: 47.2, error_mph: 4, miles: 3.3, confidence: "estimated", source: "itc" }, doppler: { mph: 61, confidence: "possible", source: "eot" }, compare: { disagree: true } },
  length: { block: { miles: 1.62, error_miles: 0.3, pairs: 2, confidence: "estimated" }, eot: { miles: 1.9, error_miles: 0.6 } },
  unit_addr: 13579, eot_frames: 300, moving_frames: 120, last_pressure: 88,
  eot: { unit_addr: 13579, kind: "train", confidence: "probable", join: "closest_approach", start_ms: NOW - 50 * MIN, end_ms: NOW - 20 * MIN,
    closest: { ms: NOW - 29 * MIN, error_s: 35, method: "rf_peak", confidence: "possible", source: "eot" } },
  transmitters: [{ via: "direct", bursts: 20, frames: 40 }, { via: "repeater", bursts: 18, frames: 130 }],
  bursts: [{ ts_ms: NOW - 45 * MIN, pressure: 90, transmitter: 0, offset_hz: -700 }, { ts_ms: NOW - 30 * MIN, pressure: 80, transmitter: 0, offset_hz: -760 }],
  min_pressure: 73, max_pressure: 90, hot_frames: 12, hot: [{ ts_ms: NOW - 49 * MIN }, { ts_ms: NOW - 21 * MIN }],
  dpu: { train_key: "44", freq_hz: 457_925_000, units: [{ role: "lead", addr: "1a", state: { throttle: "N6", lead_mode: "power", auto_brake_psi: 0 } },
    { role: "remote", addr: "2b", state: { brake_pipe_psi: 88.5, main_reservoir_psi: 135, brake_cylinder_psi: 0 } }], confidence: "probable", source: "dpu" },
  span: { start_ms: NOW - 50 * MIN, end_ms: NOW - 18 * MIN },
  notes: [], join_notes: [{ kind: "loco_ambiguous", radio_id: "49ff61", fits: 2 }],
  none: {},
});

/** Only what the decoders of `subset` gave; the rest missing with the API's reasons. */
function only(subset) {
  const r = full();
  r.sources = r.sources.filter((s) => subset.includes(s));
  if (!subset.includes("itc")) {
    delete r.at_station; r.waysides = []; r.legs = []; r.direction = null; r.locos = []; r.speeds.wayside = undefined; r.speeds.compare = undefined; r.length = {};
    Object.assign(r.none, { at_station: "no_wayside_track", waysides: "no_wayside_track", speed_wayside: "no_wayside_track", length: "no_wayside_track", locos: "not_heard", direction: "not_measured" });
  }
  if (!subset.includes("eot") && !subset.includes("hot")) {
    r.unit_addr = null; delete r.eot; delete r.min_pressure; delete r.max_pressure; r.hot_frames = 0; r.hot = []; r.transmitters = []; r.bursts = []; r.speeds.doppler = undefined;
    if (r.length) delete r.length.eot;
    for (const k of ["eot", "rear", "doppler", "brake_pipe", "transmitters", "hot", "length_eot"]) r.none[k] = "no_eot_presence_fits";
  } else if (!subset.includes("eot")) {
    r.class = r.waysides.length ? "train" : "polling"; r.eot.kind = "polling"; delete r.eot.closest; r.eot_frames = 0; delete r.min_pressure; delete r.max_pressure; r.transmitters = []; r.speeds.doppler = undefined;
    Object.assign(r.none, { doppler: "no_eot_frames", brake_pipe: "no_eot_frames", rear: "no_eot_frames", transmitters: "no_eot_frames" });
  } else if (!subset.includes("hot")) {
    r.hot_frames = 0; r.hot = []; r.none.hot = "no_hot_command";
  }
  if (!subset.includes("dpu")) { r.dpu = null; r.none.dpu = "no_dpu"; }
  return r;
}

const subsets = (list) => list.reduce((a, s) => a.flatMap((x) => [x, [...x, s]]), [[]]);

const has = (html, s) => html.includes(s);
const SECTIONS = { itc: ["Movement of the train", ">Locomotives<", "How fredhub knows the direction", "Signal sites passed<"], eot: ['data-fold="eot"'], hot: ["<dt>Front device"], dpu: ["<dt>Remote locomotives"] };

test("each section is shown or hidden for every live subset, past and active", () => {
  for (const live of subsets(S.ALL)) {
    for (const rec of subsets(S.ALL)) {
      for (const active of [false, true]) {
        const r = only(rec);
        if (active) r.active = { state: "passing" };
        const store = src(live);
        const html = P.pageHtml(r, store, { now: NOW });
        for (const s of S.ALL) {
          const recorded = P.recorded(r, s);
          const want = live.includes(s) || (!active && recorded);
          for (const label of SECTIONS[s]) {
            // the chart and the waysides table need a track; the list is never empty when shown
            if (s === "itc" && label.startsWith("Signal sites") && !r.waysides.length) continue;
            assert.equal(has(html, label), want, `${label} live=${live} rec=${rec} active=${active}`);
          }
          // a decoder down now but recorded on a past record: its chip is dashed
          if (want && !live.includes(s) && s !== "hot") assert.ok(has(html, `class="s ${s} off"`), `dashed ${s} chip live=${live} rec=${rec}`);
        }
      }
    }
  }
});

test("a shown section with no value says why", () => {
  const all = src(S.ALL);
  const r = only(["itc"]);
  const html = P.pageHtml(r, all, { now: NOW });
  assert.ok(has(html, 'data-fold="eot"'));
  assert.ok(has(html, `data-tip="${REASONS.no_eot_presence_fits}"`));
  assert.ok(has(html, REASONS.no_dpu));
  const e = only(["eot"]);
  const h2 = P.pageHtml(e, all, { now: NOW });
  assert.ok(has(h2, `data-tip="${REASONS.no_wayside_track}"`), "front passed: no signal changes");
  assert.ok(!has(h2, "tp-hd"), "no chart points without a track");
});

test("the hero, tiles and locomotives follow the mockup", () => {
  const all = src(S.ALL);
  const html = P.pageHtml(full(), all, { now: NOW });
  // locomotives in handover order: 4417 handed over first, so it is the large one
  assert.match(html, /class="who">Southbound train<.*Locomotives: <span class="road"><span class="rr">XR<\/span>4417/);
  assert.ok(html.indexOf("4417</span>") < html.indexOf("2291</span>"));
  assert.ok(has(html, "Opposite direction"), "2291's visit runs the other way");
  assert.ok(has(html, "2 of 3 results agree"));
  assert.ok(has(html, "±18 seconds. Estimated between two signal sites."));
  assert.ok(has(html, "The rear device gives 61 mph"), "two methods disagree");
  assert.ok(has(html, "The rear device gives 1.9 miles"));
  assert.ok(has(html, "±35 seconds. Time of the strongest signal from the rear device."));
  assert.ok(has(html, "◀"), "falling mileposts");
  assert.ok(has(html, "12 messages to rear device 13579"));
  assert.ok(has(html, "Power level 6 of 8."));
  // the 452/457 band note while the record's band is down
  const noBand = src(S.ALL, { 457: { live: false, last_ms: null } });
  assert.ok(has(P.pageHtml(full(), noBand, { now: NOW }), "The 457 MHz receiver does not report."));
});

test("a polling record says what it is; chips of a down decoder are dashed", () => {
  const r = only(["hot"]);
  const html = P.pageHtml(r, src([]), { now: NOW });
  assert.match(html, /class="who">Front device/);
  assert.match(html, /<dt>Front device <span class="s hot off"/);
});

test("chart scales and points", () => {
  const r = full();
  const m = P.chartModel(r, { now: NOW });
  const { w, h, l, r: R, t: T, b: B } = m.size;
  assert.equal(m.head.length, 6);
  assert.equal(m.rear.length, 5);
  for (const p of [...m.head, ...m.rear]) {
    assert.ok(p.x >= l && p.x <= w - R && p.y >= T && p.y <= h - B, JSON.stringify(p));
  }
  // time to the right, rising mileposts upwards
  assert.ok(m.head.every((p, i) => i === 0 || p.x > m.head[i - 1].x));
  assert.ok(m.head.every((p, i) => i === 0 || p.y > m.head[i - 1].y), "falling mileposts go down");
  assert.ok(Math.abs(m.sx(m.x0) - l) < 1e-9 && Math.abs(m.sx(m.x1) - (w - R)) < 1e-9);
  assert.ok(Math.abs(m.sy(m.y1) - T) < 1e-9 && Math.abs(m.sy(m.y0) - (h - B)) < 1e-9);
  // the station line and the EOT on it, with its error
  assert.equal(m.station.mp, 112.6);
  assert.equal(m.eot.y, m.station.y);
  assert.ok(m.eot.xa < m.eot.x && m.eot.x < m.eot.xb);
  assert.ok(Math.abs((m.eot.xb - m.eot.xa) - 2 * (m.sx(NOW) - m.sx(NOW - 35_000))) < 0.2);
  assert.equal(m.now, null, "no now line for a past record");
  assert.deepEqual(Object.keys(m.ext), []);
  // ticks
  assert.deepEqual(P.timeTicks(0, 3_600_000), [0, 600_000, 1_200_000, 1_800_000, 2_400_000, 3_000_000, 3_600_000]);
  assert.deepEqual(P.mpTicks(109.4, 120.6), [110, 112, 114, 116, 118, 120]);
  // without EOT shown: no diamond
  assert.equal(P.chartModel(r, { now: NOW, withEot: false }).eot, null);
  assert.equal(P.chartModel(only(["eot"]), { now: NOW }), null);
});

test("a block clear long after the head is not the rear", () => {
  const r = full();
  r.waysides[1].clear_ms = r.waysides[1].head_ms + 3 * 3_600_000; // held for 3 h
  const m = P.chartModel(r, { now: NOW });
  assert.equal(m.rear.length, 4);
  assert.equal(m.late.length, 1);
  assert.equal(m.late[0].wiu, "w1");
  assert.equal(m.late[0].mp, 118, "at its own signal");
  assert.equal(m.late_s, 810, "3 × the 4.5 min median");
  assert.equal(P.lateClearS([120, 120]), 600, "at least 10 min");
  assert.ok(m.late[0].x <= m.size.w - m.size.r, "drawn at the right edge");
  assert.ok(m.x1 < r.waysides[1].clear_ms, "the late clear does not stretch the time axis");
  const svg = P.chartSvg(m);
  assert.equal((svg.match(/class="tp-late"/g) || []).length, 1);
  assert.ok(!svg.match(/<polyline class="tp-rear" points="([^"]+)"/)[1].includes(`${m.late[0].x},`));
  assert.match(P.chartLegend(m), /1 late signal change<?[^>]*, not used/);
});

test("signal sites passed: a change that is not the rear keeps its time and says so", () => {
  const r = full();
  const rows = () => P.waysidesHtml(r).split("<tr class=").slice(1);
  assert.doesNotMatch(rows().join(""), /Not the rear/, "a record without clear_rear");
  r.waysides.forEach((w, i) => { w.clear_rear = w.clear_ms == null ? null : i !== 1; });
  assert.deepEqual(rows().map((x) => x.includes("Not the rear of this train")), [false, true, false, false, false, false]);
  assert.match(rows()[1], /data-l="Signal changed back">\d[^<]* <span class="muted">Not the rear of this train<\/span>/);
  assert.match(P.waysidesHtml(r), /at the next signal site, unless the table says that it is not the rear\./);
});

/** Miles between the front line and the rear line at the time `ms`. */
function drawnLength(m, ms) {
  const at = (pts) => {
    const i = pts.findIndex((p, k) => k > 0 && pts[k - 1].ms <= ms && ms <= p.ms);
    return i < 1 ? null : pts[i - 1].mp + (pts[i].mp - pts[i - 1].mp) * (ms - pts[i - 1].ms) / (pts[i].ms - pts[i - 1].ms);
  };
  const h = at(m.head), r = at(m.rear);
  return h == null || r == null ? null : Math.abs(h - r);
}

test("the rear line is one train length behind the front line, in both directions", () => {
  for (const dir of ["south", "north"]) {
    const r = full();
    if (dir === "north") r.waysides.forEach((w, i) => Object.assign(w, { milepost: 110 + 2 * i, mp_cont: 110 + 2 * i, group: 85 + i }));
    const m = P.chartModel(r, { now: NOW });
    const both = [m.rear[0].ms, (m.rear[0].ms + m.head.at(-1).ms) / 2, m.head.at(-1).ms];
    for (const t of both) assert.ok(Math.abs(drawnLength(m, t) - 1.6) < 1e-6, `${dir}: ${drawnLength(m, t)} miles`);
    // each clear is the rear at the next site, not at its own signal
    assert.deepEqual(m.rear.map((p) => [p.ms, p.mp]), r.waysides.slice(0, 5).map((w, i) => [w.clear_ms, r.waysides[i + 1].mp_cont]));
  }
  // 1.6 miles at 48 mph: the rear is at the station 2 min after the front
  const r = full();
  r.at_station.head_ms = NOW - 40 * MIN + (120 - 112.6) / 0.8 * MIN;
  const m = P.chartModel(r, { now: NOW });
  const [a, b] = [m.rear.find((p) => p.mp === 114), m.rear.find((p) => p.mp === 112)];
  assert.ok(Math.abs(a.ms + (114 - 112.6) / 2 * (b.ms - a.ms) - r.at_station.head_ms - 2 * MIN) < 1);
  assert.match(P.chartSvg(m), /Mile 114: the rear passed at [^<]*\. The signal behind the train, at mile 116, changed back/);
});

test("the shaded area covers only the time when the rear is known", () => {
  const r = full();
  for (const i of [0, 1]) r.waysides[i].clear_ms = null; // the first rear point is at the site 3
  const m = P.chartModel(r, { now: NOW });
  const band = P.chartSvg(m).match(/class="tp-band" points="([^"]+)"/)[1].split(" ").map((p) => p.split(",").map(Number));
  assert.equal(Math.min(...band.map((p) => p[0])), m.rear[0].x);
  assert.equal(band.filter((p) => p[0] === m.rear[0].x).length, 2, "front and rear at the same time");
  for (const w of r.waysides.slice(0, 4)) w.clear_ms = null;
  assert.doesNotMatch(P.chartSvg(P.chartModel(r, { now: NOW })), /tp-band/, "one rear point: no area");
});

test("no rear point where the rear is not known", () => {
  // the last site: no next site in the record
  const last = full();
  last.waysides[5].clear_ms = last.waysides[5].head_ms + 4.5 * MIN;
  assert.equal(P.chartModel(last, { now: NOW }).rear.length, 5);
  // a site between two others is missing: the clear before it is the rear at a site not in the record
  const gap = full();
  gap.waysides.splice(2, 1);
  assert.deepEqual(P.chartModel(gap, { now: NOW }).rear.map((p) => p.mp), [118, 112, 110]);
  // the same for a site without a mile marker
  const noMp = full();
  Object.assign(noMp.waysides[2], { milepost: null, mp_cont: null });
  assert.deepEqual(P.chartModel(noMp, { now: NOW }).rear.map((p) => p.mp), [118, 112, 110]);
  // the hub says that a clear is not the rear (a control point's next route): not on the line, and not late
  const cp = full();
  cp.waysides.forEach((w, i) => { if (w.clear_ms != null) w.clear_rear = i !== 1; });
  const m = P.chartModel(cp, { now: NOW });
  assert.deepEqual([m.rear.map((p) => p.mp), m.late.length], [[118, 114, 112, 110], 0]);
  // it has a mark at its own signal and time, and the key says so in words
  const w = cp.waysides[1];
  assert.deepEqual(m.notRear.map((p) => [p.wiu, p.ms, p.mp]), [[w.wiu, w.clear_ms, w.mp_cont]]);
  const svg = P.chartSvg(m);
  assert.equal((svg.match(/class="tp-notrear"/g) || []).length, 1);
  assert.match(svg, /Mile 118: the signal changed back at [^<]*\. This is not the rear of this train\./);
  assert.match(P.chartLegend(m), /✕<\/b> 1 signal change, not the rear of the train, not used/);
  // held by something else, but not late: the rear was at the site after it before that
  const held = full();
  held.waysides[1].clear_ms = held.waysides[2].clear_ms + 30_000;
  assert.deepEqual(P.chartModel(held, { now: NOW }).rear.map((p) => p.mp), [118, 114, 112, 110]);
  // the rear cannot be at a site before the front
  const early = full();
  early.waysides[1].clear_ms = early.waysides[2].head_ms - 1000;
  assert.equal(P.chartModel(early, { now: NOW }).rear.length, 4);
});

test("each signal change that the train model rejected has one mark, late or not", () => {
  const r = full();
  r.waysides.forEach((w) => { if (w.clear_ms != null) w.clear_rear = true; });
  const none = P.chartModel(r, { now: NOW });
  assert.equal(none.notRear.length, 0);
  assert.doesNotMatch(P.chartSvg(none) + P.chartLegend(none), /notrear/);
  r.waysides[1].clear_ms = r.waysides[1].head_ms + 3 * 3_600_000; // late
  for (const i of [1, 4]) r.waysides[i].clear_rear = false;
  const m = P.chartModel(r, { now: NOW });
  assert.deepEqual([m.late.map((p) => p.wiu), m.notRear.map((p) => p.wiu)], [[r.waysides[1].wiu], [r.waysides[4].wiu]]);
  const inside = ({ x, y }) => x >= m.size.l && x <= m.size.w - m.size.r && y >= m.size.t && y <= m.size.h - m.size.b;
  assert.ok(m.notRear.every(inside));
  // the last signal of the train: no point after it, so the time axis must have room for the mark
  const last = full();
  Object.assign(last.waysides[5], { clear_ms: last.waysides[5].head_ms + 9 * MIN, clear_rear: false });
  const l = P.chartModel(last, { now: NOW });
  assert.equal(l.notRear.length, 1);
  assert.ok(l.x1 > last.waysides[5].clear_ms);
  // an old record without clear_rear: as before
  assert.equal(P.chartModel(full(), { now: NOW }).notRear.length, 0);
});

test("extrapolated parts are drawn apart, with their error", () => {
  const r = full();
  r.active = { state: "passing", position: { mp_cont: 108.9, error_mi: 0.4, method: "extrapolated", ms: NOW }, rear_position: { mp_cont: 110.5, error_mi: 0.7 } };
  const m = P.chartModel(r, { now: NOW });
  assert.ok(m.now && Math.abs(m.now.x - m.sx(NOW)) < 0.1);
  assert.deepEqual([m.ext.head.from.ms, m.ext.head.to.ms, m.ext.head.to.mp], [r.waysides[5].head_ms, NOW, 108.9]);
  assert.ok(Math.abs((m.ext.head.yb - m.ext.head.ya) - (m.sy(108.5) - m.sy(109.3))) < 0.2, "± 0.4 mi bar");
  assert.equal(m.ext.rear.from.ms, r.waysides[4].clear_ms);
  const svg = P.chartSvg(m);
  assert.match(svg, /class="tp-ext tp-ext-head"/);
  assert.match(svg, /class="tp-ext tp-ext-rear"/);
  assert.equal((svg.match(/class="tp-errbar"/g) || []).length, 2);
  // a past record whose head at the station was extrapolated past the end waysides
  const p = full();
  p.at_station = { ...p.at_station, method: "extrapolated", head_ms: NOW - 24 * MIN, error_s: 40, station_mp_cont: 108.0, station_milepost: 108.0 };
  const pm = P.chartModel(p, { now: NOW });
  assert.equal(pm.ext.station.from.ms, p.waysides[5].head_ms);
  assert.ok(pm.ext.station.xa < pm.ext.station.to.x && pm.ext.station.to.x < pm.ext.station.xb);
  assert.match(P.chartSvg(pm), /tp-ext-station/);
});

test("reasons and join notes in words", () => {
  const all = src(S.ALL);
  const r = only(["itc", "eot"]);
  r.none.length_eot = "eot_joined_early";
  r.join_notes = [
    { kind: "loco_ambiguous", radio_id: "49ff61", fits: 2 },
    { kind: "eot_possible", unit: 13579, start_ms: NOW - 50 * MIN, end_ms: NOW - 20 * MIN, confidence: "possible" },
    { kind: "eot_ambiguous", unit: 777, fits: 3 },
    { kind: "note", text: "something new" },
  ];
  const vis = P.visibility(r, all);
  const list = P.reasonsList(r, vis);
  assert.ok(list.some((x) => x.label === "Front device" && x.text === REASONS.no_hot_command));
  assert.ok(list.some((x) => x.label === "Remote locomotives" && x.text === REASONS.no_dpu));
  assert.ok(list.some((x) => x.label === "Length from the rear device" && x.text === reasonText("eot_joined_early")));
  assert.ok(list.every((x) => x.text && !x.text.includes("_")), "every code has words");
  // a hidden decoder's reasons are left out
  assert.ok(!P.reasonsList(r, P.visibility(r, src(["itc", "eot"]))).some((x) => x.label === "Front device"));
  assert.equal(P.noteText(r.join_notes[0], r), "Locomotive with radio ID 49ff61 is possible on 2 trains. fredhub did not match it.");
  assert.equal(P.noteText({ kind: "loco_ambiguous", radio_id: "49ff01", fits: 2 }, full()), "XR 4417 is possible on 2 trains. fredhub did not match it.");
  assert.match(P.noteText(r.join_notes[1], r), /^fredhub heard rear device 13579 from 7:10 AM to 7:40 AM, while the train came nearer\. This match is possible/);
  assert.equal(P.noteText(r.join_notes[2], r), "Rear device 777 is possible on 3 trains. fredhub did not match it.");
  assert.equal(P.noteText(r.join_notes[3], r), "something new");
  const html = P.notesHtml(r, vis);
  assert.ok(html.includes("Why some values have no data"));
  assert.ok(!html.includes("?view=old"), "no link to a page that is gone");
  // every A5 key the API sends has a label and a sentence
  for (const k of ["no_wayside_track", "no_closest_approach", "eot_closest_before_head", "no_block_clear_heard", "not_yet", "first_wayside", "no_dpu_state", "eot_joined_early"]) {
    assert.ok(REASONS[k], k);
  }
});

test("aspects: names with their shapes, codes when the table has none", () => {
  assert.match(P.aspectChange({ from_aspect: "clear", to_aspect: "stop", aspect_status: "inferred" }), /<i class="asp clear"><\/i> Clear, then <i class="asp stop"><\/i> Stop/);
  assert.match(P.aspectChange({ from: 3, to: 22 }), /code 3.*code 22/);
});

// The 12-10 replay record (real IDs, private): written to target/ by the Rust test `replay_train`.
// Its chart points must be the record's waysides, and the head and rear lines its stored times.
const here = path.dirname(fileURLToPath(import.meta.url));
const replay = process.env.FREDHUB_TRAIN_RECORD || path.join(here, "../../../target/replay-train-detail.json");

test("the replay_train record renders: chart points match waysides[]", { skip: !fs.existsSync(replay) && !process.env.FREDHUB_TRAIN_RECORD && "no replay record (run replay_train first)" }, () => {
  const r = JSON.parse(fs.readFileSync(replay, "utf8"));
  const store = src(S.ALL);
  const html = P.pageHtml(r, store, { now: Date.now() });
  const svg = html.match(/<svg class="chart tp"[\s\S]*?<\/svg>/)?.[0];
  assert.ok(svg, "a chart");
  const pts = (cls) => [...svg.matchAll(new RegExp(`<circle class="${cls}" cx="([\\d.]+)" cy="([\\d.]+)"[^>]*data-ms="(\\d+)" data-mp="([\\d.]+)"`, "g"))]
    .map((x) => ({ x: +x[1], y: +x[2], ms: +x[3], mp: +x[4] }));
  const ws = r.waysides.filter((w) => w.head_ms != null && (w.mp_cont ?? w.milepost) != null).sort((a, b) => a.head_ms - b.head_ms);
  const head = pts("tp-hd"), rear = pts("tp-rr");
  assert.equal(head.length, ws.length);
  assert.ok(head.length >= 8, `${head.length} waysides`);
  head.forEach((p, i) => { assert.equal(p.ms, ws[i].head_ms); assert.equal(p.mp, ws[i].mp_cont ?? ws[i].milepost); });
  // a clear that is the rear is drawn at the next site; one that came too late, apart at its own
  const late = pts("tp-late");
  const rejected = ws.filter((w) => w.clear_ms != null && w.clear_rear === false).length;
  assert.equal(late.length + (svg.match(/class="tp-notrear"/g) || []).length, rejected, "each rejected change has a mark");
  const cl = ws.filter((w) => w.clear_ms != null);
  const next = (w) => ws[ws.indexOf(w) + 1];
  const onLine = cl.filter((w) => w.clear_rear && next(w) && Math.abs(next(w).group - w.group) === 1 && w.clear_ms >= next(w).head_ms)
    .filter((w, i, all) => all.slice(i + 1).every((x) => x.clear_ms >= w.clear_ms));
  assert.ok(onLine.length > 0, "a rear line");
  assert.equal(rear.length, onLine.length);
  rear.forEach((p, i) => { assert.equal(p.ms, onLine[i].clear_ms); assert.equal(p.mp, next(onLine[i]).mp_cont ?? next(onLine[i]).milepost); });
  late.forEach((p) => assert.ok(cl.some((w) => !w.clear_rear && w.clear_ms === p.ms && (w.mp_cont ?? w.milepost) === p.mp)));
  console.log(`replay record: ${head.length} head points, ${rear.length} rear points, ${late.length} late clears`);
  // the head and rear lines go through exactly those points
  const line = (cls) => svg.match(new RegExp(`<polyline class="${cls}" points="([^"]+)"`))?.[1].split(" ").map((s) => s.split(",").map(Number));
  assert.deepEqual(line("tp-head"), head.map((p) => [p.x, p.y]));
  if (rear.length > 1) assert.deepEqual(line("tp-rear"), rear.map((p) => [p.x, p.y]));
  // the stored positions: x and y of each point from the chart's own scale
  const m = P.chartModel(r, { now: Date.now() });
  head.forEach((p) => { assert.ok(Math.abs(m.sx(p.ms) - p.x) < 0.06 && Math.abs(m.sy(p.mp) - p.y) < 0.06); });
  // the EOT's closest approach on the station line
  if (r.eot?.closest?.ms != null) {
    const e = svg.match(/<rect class="tp-eot"[^>]*data-ms="(\d+)" data-mp="([\d.]+)"/);
    assert.equal(+e[1], r.eot.closest.ms);
    assert.equal(+e[2], r.at_station.station_mp_cont);
  }
  // every A5 value the page shows: a value or a reason, and every wayside row has its aspects
  assert.equal((html.match(/<tr class="row" data-wiu=/g) || []).length, r.waysides.length);
  assert.ok(!/code \d+/.test(html.match(/data-fold="sites"[\s\S]*$/)[0]), "every code named");
});

test("a record on a line without line data: title, direction and reasons", () => {
  const r = full();
  r.direction = { value: null, disagree: false, towards: { wiu: "799900204003", name: null }, sources: [{ value: null, method: "learned_order", confidence: "inferred" }] };
  r.line = { railroad: 999, line: 2, learned: true };
  r.at_station = { head_ms: NOW - 32 * MIN, error_s: 27, method: "learned_place" };
  for (const w of r.waysides) Object.assign(w, { milepost: null, mp_cont: null, name: null, leg: null });
  const h = P.pageHtml(r, src(["eot", "hot", "dpu", "itc"]), { now: NOW });
  assert.match(h, /Train towards site 799900204003/);
  assert.match(h, /fredhub learned the order of the sites from the trains/);
  assert.match(h, /Estimated from the place where the rear devices are nearest/);
  assert.doesNotMatch(h, /undefined|NaN|nullbound/);
});
