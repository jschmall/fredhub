import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import * as V from "../static/js/line-view.js";
import * as L from "../static/js/live-model.js";
import { setZone } from "../static/js/fmt.js";

// A made-up line (railroad 802, line 999): waysides every 2 mi from continuous MP 100 to 120,
// one without a position, an equation 104 = 110 (continuous 106 is signed 112), station at 107.
setZone("UTC");
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const lat = (c) => 40 + (c - 100) * 0.0145;
const line = () => ({
  line: { railroad: 802, line: 999, rising: "north", falling: "south", first_signal: "falling", equations: [{ back: 104, ahead: 110 }] },
  station: { milepost: 113, mp_cont: 107, off_m: 300 },
  approach_max_mi: 15,
  waysides: [100, 102, 104, 106, 108, 110, 112, 114, 116, 118, 120].map((c, i) => ({
    wiu: `7802999${String(10 + i).padStart(3, "0")}03`, name: c === 106 ? "CP Made Up" : null, group: 10 + i,
    milepost: c >= 104 ? c + 6 : c, mp_cont: c, lat: c === 110 ? null : lat(c), lon: c === 110 ? null : -122,
    signals: [{ n: 1, facing: "falling", code: 3, aspect: "clear" }, { n: 2, facing: "rising", code: c === 104 ? 15 : 3, aspect: c === 104 ? "stop" : "clear" }],
    switches: [],
  })),
});
const src = (live, at = NOW) => S.createStore(S.fromConfig({
  now_ms: at, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? at - MIN : null }])),
}, at));
const train = (o = {}) => ({
  id: 7, state: "approaching", last_ms: NOW - 10_000,
  position: { milepost: 105, mp_cont: 105, rising_mileposts: true, error_mi: 0.3, method: "extrapolated" },
  locos: [{ radio_id: "49ff01", railroad: "xr", number: "4417", handover: { ms: 1 } }, { radio_id: "49ff02", railroad: "xr", number: "4402", handover: { ms: 2 } }],
  speeds: { wayside: { mph: 46.6 } }, direction: { value: "north" },
  ...o,
});

test("line points: positioned waysides in milepost order", () => {
  const p = V.linePoints(line());
  assert.equal(p.length, 10); // MP 110 has no position
  assert.deepEqual(p.map((x) => x.c).slice(0, 3), [100, 102, 104]);
  assert.deepEqual(V.latLonAt(p, 101), [lat(101), -122]);
  assert.deepEqual(V.latLonAt(p, 90), [lat(100), -122]); // held at the ends
  // across the wayside without a position: linear between 108 and 112
  const [a] = V.latLonAt(p, 110);
  assert.ok(Math.abs(a - lat(110)) < 1e-9);
});

test("band: rear to head along the line, a stub while the length is not known", () => {
  const p = V.linePoints(line());
  // northbound, head at 105, rear from the length: 1.6 mi behind
  const s = V.trainSpan(train({ rear_position: { mp_cont: 103.4 } }));
  assert.deepEqual([s.head, s.rear, s.stub, s.rising], [105, 103.4, false, true]);
  const b = V.bandPoints(p, s);
  assert.equal(b.length, 3); // rear, the wayside at 104, head
  assert.ok(Math.abs(b[0][0] - lat(103.4)) < 1e-9 && Math.abs(b[2][0] - lat(105)) < 1e-9);
  assert.equal(b[1][0], lat(104));
  // southbound with no length: a short stub behind the head (higher mileposts), drawn dashed
  const sb = V.trainSpan(train({ position: { mp_cont: 109, rising_mileposts: false } }));
  assert.equal(sb.stub, true);
  assert.equal(sb.rear, 109 + V.STUB_MI);
  const bs = V.bandPoints(p, sb);
  assert.ok(bs[0][0] > bs[bs.length - 1][0], "from the rear (north) to the head (south)");
  // the arrow points the way the train moves: north = 0°, south = 180°
  assert.ok(Math.abs(V.headBearing(p, s)) < 1 || Math.abs(V.headBearing(p, s) - 360) < 1);
  assert.ok(Math.abs(V.headBearing(p, sb) - 180) < 1);
  assert.equal(V.trainSpan({ position: {} }), null);
});

test("signed mileposts across the equation", () => {
  const l = line();
  assert.equal(V.signedMp(l, 103), 103);
  assert.equal(V.signedMp(l, 106), 112);
  assert.equal(V.signedMp(l, 107), 113);
});

test("aspects: class per signal, the most restrictive per side", () => {
  assert.equal(V.aspectClass({ code: 3, aspect: "clear" }), "clear");
  assert.equal(V.aspectClass({ code: 6, aspect: "middle" }), "approach");
  assert.equal(V.aspectClass({ code: 22 }), "unknown");
  assert.equal(V.aspectClass({ code: null }), "none");
  const w = line().waysides[2]; // MP 104: rising-facing signal at stop
  assert.equal(V.sideAspect(w, "rising"), "stop");
  assert.equal(V.sideAspect(w, "falling"), "clear");
  assert.equal(V.sideAspect({ signals: [] }, "rising"), null);
  // a wayside event changes the codes in device order
  const l = line();
  assert.ok(V.applyWayside(l, { wiu: l.waysides[0].wiu, ms: NOW, devices: [{ device: "signal", code: 15, aspect: "stop" }, { device: "signal", code: 8, aspect: "approach" }] }));
  assert.equal(V.sideAspect(l.waysides[0], "falling"), "stop");
  assert.equal(V.sideAspect(l.waysides[0], "rising"), "approach");
  assert.equal(V.applyWayside(l, { wiu: "nope", devices: [] }), false);
  // a site without signals until now: the rule of the line, and the signals with a direction of their own
  const two = [15, 8, 3].map((code) => ({ device: "signal", code }));
  const facing = (first_signal, signal_directions) => {
    const x = { line: { first_signal }, waysides: [{ wiu: "w", signals: [], signal_directions }] };
    V.applyWayside(x, { wiu: "w", ms: NOW, devices: two });
    return x.waysides[0].signals.map((s) => s.facing);
  };
  assert.deepEqual(facing("falling", null), ["falling", "rising", "rising"]);
  assert.deepEqual(facing("rising", null), ["rising", "falling", "falling"]);
  assert.deepEqual(facing("falling", [{ n: 2, facing: "falling" }]), ["falling", "falling", "rising"]);
});

test("line diagram: mileposts left to right, signals above and below, trains as bars", () => {
  const l = line();
  const r = V.diagramRange(l);
  assert.deepEqual(r, { from: 100, to: 120 }); // station ± 15 mi, within the waysides
  assert.ok(V.xOf(r, 100) < V.xOf(r, 120));
  assert.ok(V.xOf(r, 100, true) > V.xOf(r, 120, true)); // flipped
  const s = src(["itc"]);
  const nb = train({ rear_position: { mp_cont: 103.4 } });
  const sb = train({ id: 8, state: "passing", position: { mp_cont: 109, rising_mileposts: false, error_mi: 0.2 }, locos: [], unit_addr: 13579, eot: {} });
  const svg = V.diagramSvg(l, [nb, sb], { label: (t) => L.diagramLabel(t, s) });
  assert.match(svg, /^<svg class="ld"/);
  assert.equal((svg.match(/class="ld-wayside"/g) || []).length, 11);
  assert.match(svg, /class="a-stop"/); // MP 104 facing north
  assert.match(svg, /◀ South/);
  assert.match(svg, /North ▶/);
  assert.match(svg, /Mile 100/);
  assert.match(svg, />111</); // signed milepost past the equation (continuous 105)
  assert.match(svg, /class="ld-station"/);
  assert.match(svg, /XR 4417 · 47 mph/);
  assert.match(svg, /class="ld-train st-approaching"/);
  assert.match(svg, /class="ld-train st-passing stub"/);
  // the northbound bar: from x(103.4) to x(105), above the track; arrow pointing right
  const g = svg.match(/<g class="ld-train st-approaching"[^]*?<\/g>/)[0];
  const x = (c) => V.xOf(r, c).toFixed(1);
  assert.match(g, new RegExp(`<rect x="${x(103.4)}" y="72"`));
  assert.match(g, new RegExp(`M${x(105)} 69 l10 8`));
  // the southbound bar below the track, arrow to the left
  const g2 = svg.match(/<g class="ld-train st-passing stub"[^]*?<\/g>/)[0];
  assert.match(g2, /y="94"/);
  assert.match(g2, / l-10 8 /);
  assert.match(V.diagramSub(l), /^Mile 100 to mile 126\. The dashed line is the receiver\.$/);
  assert.equal(V.diagramSides(l), "Upper signals: for northbound trains. Lower signals: for southbound trains.");
  assert.equal(V.diagramSvg({ waysides: [] }, []), "");
});

test("labels: map band and diagram", () => {
  const s = src(["eot", "hot", "itc"]);
  assert.equal(L.bandLabel(train(), s), "XR 4417 +1 ▶");
  assert.equal(L.bandLabel(train({ position: { mp_cont: 1, rising_mileposts: false } }), s), "◀ XR 4417 +1");
  assert.equal(L.diagramLabel(train({ speeds: {} }), s), "XR 4417");
  // without ITC no locomotive numbers
  assert.equal(L.diagramLabel(train({ unit_addr: 13579, eot: {} }), src(["eot", "hot"])), "Rear device 13579 · 47 mph");
});

test("labels: two trains without a locomotive number have different names", () => {
  const s = src(["eot", "hot", "itc"]), bare = { locos: [], unit_addr: null, eot: null, direction: { value: "south" } };
  assert.equal(L.bandLabel(train({ ...bare, id: 5271 }), s), "Southbound #5271 ▶");
  assert.equal(L.bandLabel(train({ ...bare, id: 5272 }), s), "Southbound #5272 ▶");
  assert.equal(L.trainName(train({ ...bare, id: 5273, direction: null }), s), "Train #5273");
  assert.equal(L.trainName(train({ ...bare, id: 5274, unit_addr: 13579 }), s), "Rear device 13579");
  assert.equal(L.trainName(train({ ...bare, id: 5274, unit_addr: 13579 }), src(["itc"])), "Southbound #5274", "EOT off");
  // the first locomotive has no number yet: the one with a number names the train
  const locos = [{ radio_id: "49ff03", number: null, handover: { ms: 1 } }, { radio_id: "49ff01", railroad: "xr", number: "4417", handover: { ms: 2 } }];
  assert.equal(L.trainName(train({ locos }), s), "XR 4417 +1");
});

test("full view and table view follow the sources in place (simulated stats gap)", () => {
  const l = line();
  let st = S.fromConfig({
    now_ms: NOW, source_live_ms: 5 * MIN,
    sources: Object.fromEntries(S.ALL.map((k) => [k, { live: true, last_ms: NOW - 10_000 }])),
  }, NOW);
  const store = S.createStore(st);
  const lay = () => V.layout(store, l);
  assert.deepEqual(lay(), { full: true, map: true, diagram: true, note: null });
  // HOT stops sending stats; ITC and EOT go on. A short gap does not switch the view...
  for (let t = NOW + 30_000; t <= NOW + 4 * MIN; t += 30_000) {
    st = S.applyDecoder(st, { received_ms: t, stats: { channel: "itc" } }, t);
    st = S.applyDecoder(st, { received_ms: t, stats: { channel: "eot" } }, t);
  }
  store.set(S.tick(st, NOW + 4 * MIN));
  assert.equal(lay().full, true);
  // ...past the 5-minute window it does: table view, no map, the diagram stays (ITC live)
  for (let t = NOW + 4.5 * MIN; t <= NOW + 6 * MIN; t += 30_000) {
    st = S.applyDecoder(st, { received_ms: t, stats: { channel: "itc" } }, t);
    st = S.applyDecoder(st, { received_ms: t, stats: { channel: "eot" } }, t);
  }
  store.set(S.tick(st, NOW + 6 * MIN));
  assert.equal(store.get().mode, "table");
  assert.deepEqual(lay(), { full: false, map: false, diagram: true, note: null });
  // HOT back: full view again
  st = S.applyDecoder(st, { received_ms: NOW + 7 * MIN, stats: { channel: "hot" } }, NOW + 7 * MIN);
  store.set(st);
  assert.equal(lay().full, true);
  // ITC gone too long: no diagram, no map
  store.set(S.tick(st, NOW + 13 * MIN));
  assert.deepEqual(lay(), { full: false, map: false, diagram: false, note: null });
});

test("no line: the full view falls back to the table view and says why", () => {
  const s = src(["eot", "hot", "itc"]);
  const lay = V.layout(s, { line: null, reason: "no_line_data", waysides: [] });
  assert.equal(lay.full, false);
  assert.equal(lay.map, false);
  assert.equal(lay.diagram, false);
  assert.match(lay.note, /^No map and no track diagram\. /);
  // in the table view anyway: no note needed
  assert.equal(V.layout(src(["eot", "itc"]), { line: null, reason: "no_line_data" }).note, null);
});

test("trains the hub holds back stay off the Live page, with the reason", () => {
  const s = L.fromActive({ trains: [train(), train({ id: 9, hidden: "too_far", distance_mi: 28.2, direction: { value: "south" } })] });
  assert.deepEqual(L.trainList(s).map((t) => t.id), [7]);
  assert.equal(L.counts(s).held, 1);
  const h = L.heldHtml(L.heldList(s), src(["itc"]));
  assert.match(h, /Not shown: a southbound train 28 miles from the receiver\. This page shows trains up to 15 miles away\./);
  assert.equal(L.heldHtml(L.heldList(s), src(["eot"])), "");
});

test("wayside labels: a control point's name, else the milepost", () => {
  assert.equal(V.waysideLabel({ name: "CP Made Up", milepost: 112 }), "CP Made Up");
  assert.equal(V.waysideLabel({ name: "intermediate", milepost: 103.25 }), "103.3");
  assert.equal(V.waysideLabel({ milepost: 100 }), "100");
});

test("map key: one line, plain words, issue #7 order", () => {
  assert.deepEqual([...V.MAP_KEY.map(([, t]) => t), V.MAP_KEY_BASE], ["Clear", "Caution", "Very slow", "Stop", "No light", "Unknown", "Radio tower"]);
});

// #5: the line follows the OSM rail between waysides. Made-up geometry near 45 N: a rail that runs
// 2 km north, then 2 km east (an L); waysides at both ends, continuous MP 10 and 12.
const N = (m) => m / 111_320, E = (m) => m / (111_320 * Math.cos((45 * Math.PI) / 180));
const P = (n, e) => [45 + N(n), -100 + E(e)];
const wy = (c, n, e) => { const [lat, lon] = P(n, e); return { c, lat, lon }; };

test("railPoints: the line follows the rail through the corner, mileposts by distance", () => {
  const rail = [{ coords: [P(0, 0), P(1000, 0), P(2000, 0)] }, { coords: [P(2000, 0), P(2000, 2000)] }];
  const out = V.railPoints([wy(10, 0, 0), wy(12, 2000, 2000)], rail);
  assert.equal(out.length, 4);
  assert.deepEqual(out.map((p) => +p.c.toFixed(2)), [10, 10.5, 11, 12]);
  const corner = out[2];
  assert.ok(V.distM([corner.lat, corner.lon], P(2000, 0)) < 1);
  // a train band between MP 10.8 and 11.2 bends round the corner
  assert.equal(V.bandPoints(out, { head: 11.2, rear: 10.8 }).length, 3);
});

test("railPoints: main line preferred over a shorter siding; straight when no rail is near", () => {
  // main: a 3200 m detour 600 m east; the 2000 m siding costs double (4000), so the main line wins
  const main = { coords: [P(0, 0), P(0, 600), P(2000, 600), P(2000, 0)] };
  const siding = { service: "siding", coords: [P(0, 0), P(2000, 0)] };
  const out = V.railPoints([wy(1, 0, 0), wy(2, 2000, 0)], [main, siding]);
  assert.equal(out.length, 4, "via the main line's two corners");
  const far = V.railPoints([wy(1, 0, 5000), wy(2, 2000, 5000)], [main]);
  assert.equal(far.length, 2, "no rail within SNAP_M: the straight chord");
  assert.deepEqual(V.railPoints([wy(1, 0, 0), wy(2, 10, 0)], []).length, 2);
});

test("railPoints: two waysides on one long OSM segment are joined directly", () => {
  const rail = [{ coords: [P(-5000, 0), P(5000, 0)] }];
  const out = V.railPoints([wy(1, 0, 10), wy(2, 1000, 10), wy(3, 2000, -10)], rail);
  assert.equal(out.length, 3);
  assert.ok(out.every((p) => Math.abs(p.lon - -100) < 1e-9), "drawn on the rail");
});

test("two lines near the receiver: each train on its own line", () => {
  const one = line();
  const b = { ...line(), line: { ...line().line, line: 888, name: "Demo Branch", rising: "east", falling: "west" } };
  b.station = { milepost: 112, mp_cont: 106, off_m: 1500 };
  const two = { ...line(), more: [b] };
  assert.deepEqual(V.linesOf(one).length, 1);
  assert.deepEqual(V.linesOf(two).map((l) => l.line.line), [999, 888]);
  assert.deepEqual(V.linesOf({ line: null, waysides: [], more: [] }), []);
  assert.deepEqual(V.linesOf(null), []);
  assert.deepEqual([V.lineName(b), V.lineName(two)], ["Demo Branch", "Line 999"]);
  const on = (id, n) => train({ id, line: { railroad: 802, line: n } });
  const trains = [on(1, 999), on(2, 888), on(3, 777)];
  assert.deepEqual(V.linesOf(two).map((l) => V.trainsOn(l, trains).map((t) => t.id)), [[1], [2]]);
  // a train on another line is not drawn at the same mile marker of this one
  assert.equal((V.diagramSvg(one, trains).match(/data-id=/g) || []).length, 1);
  assert.match(V.diagramSvg(b, trains), /data-id="2"/);
});

test("the place of the receiver is the one on the line of the train", () => {
  const cfgLine = { railroad: 802, line: 999, rising: "north", falling: "south", station_milepost: 113 };
  const other = { railroad: 802, line: 888, rising: "east", falling: "west", station_milepost: 14 };
  const far = { railroad: 802, line: 777, rising: "up", falling: "down" };
  const cfg = { line: cfgLine, lines: [other, cfgLine, far] };
  const p = V.stationPlace(cfg, line());
  assert.deepEqual([p.mp, p.cont, p.lines.length], [113, 107, 2]);
  assert.deepEqual(p.lines[1], { railroad: 802, line: 999, mp: 113, cont: 107 });
  // moving to higher mile markers, first heard at mile 20
  const t = (n) => ({ state: "passing", at_station: null, eot: null, line: { railroad: 802, line: n }, waysides: [{ milepost: 20, head_ms: NOW }], position: { mp_cont: 21, rising_mileposts: true } });
  L.setPlace(p);
  assert.equal(L.movesAway(t(888)), true); // past mile 14 of its own line
  assert.equal(L.movesAway(t(999)), false); // before mile 113
  assert.equal(L.movesAway(t(777)), false); // the receiver is not on this line
  L.setPlace(null);
  assert.deepEqual(V.directionNames(cfg), ["south", "north", "west", "east"]);
  assert.deepEqual(V.directionNames({ line: cfgLine, lines: [cfgLine, far] }), ["south", "north"]);
  assert.deepEqual(V.directionNames(null), ["south", "north"]);
});
