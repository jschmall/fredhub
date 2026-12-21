import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as L from "../static/js/live-model.js";

// Made-up trains (railroad "XR", invented numbers), as /api/trains/active sends them.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : null }])),
}, NOW));
const ALL4 = ["eot", "hot", "dpu", "itc"];

const passing = () => ({
  id: 41, kind: "train", state: "passing", anchor_ms: NOW - 2 * MIN, head_ms: NOW - 2 * MIN, last_ms: NOW - 10_000,
  clear_ms: NOW + MIN, leave_ms: NOW + 6 * MIN, sources: ["eot", "hot", "itc", "dpu"],
  parts: ["eot:13579:1", "track:999-1:f:x:1", "visit:1", "visit:2", "dpu:7"],
  locos: [
    { radio_id: "49ff02", railroad: "xr", number: "4402", handover: { ms: NOW - 60_000 }, confidence: "probable", source: "itc" },
    { radio_id: "49ff01", railroad: "xr", number: "4417", handover: { ms: NOW - 90_000 }, confidence: "probable", source: "itc" },
    { radio_id: "49ff03", railroad: null, number: null, handover: null, confidence: "possible", source: "itc" },
  ],
  direction: { value: "south", disagree: false, sources: [] },
  position: { milepost: 112.1, rising_mileposts: false, wiu: "780299901203" },
  speeds: { wayside: { mph: 47.2, error_mph: 4, source: "itc", confidence: "estimated", method: "waysides" },
    doppler: { mph: 61.3 }, compare: { disagree: true } },
  length: { block: { miles: 1.62, error_miles: 0.3, source: "itc", confidence: "estimated" } },
  unit_addr: 13579, eot: { unit_addr: 13579, confidence: "probable", start_ms: NOW - 30 * MIN }, last_pressure: 88, moving_frames: 100, hot_frames: 4,
  dpu: { train_key: "44", confidence: "probable", source: "dpu", units: [{ role: "lead", state: { throttle: "N6" } }, { role: "remote", state: {} }] },
  waysides: [{}, {}, {}, {}, {}, {}],
  none: {},
});
const approaching = () => ({
  id: 42, kind: "itc", state: "approaching", anchor_ms: NOW + 3 * MIN, last_ms: NOW - 20_000, sources: ["itc"],
  parts: ["track:999-1:r:y:1"], locos: [{ radio_id: "49ff04", railroad: "xr", number: "7035", handover: null }],
  direction: { value: "north", disagree: false }, position: { rising_mileposts: true },
  distance_mi: 2.7, eta_s: 170, eta_error_s: 70,
  speeds: { wayside: { mph: 52, error_mph: 6 } }, length: {}, unit_addr: null, eot: null, waysides: [{}, {}, {}],
  none: { length: "measured_at_station", eot: "not_heard_yet" },
});

test("card: road numbers in handover order, no lead label, every field with its source", () => {
  const h = L.cardHtml(passing(), src(ALL4));
  assert.match(h, /<span class="road big"><span class="rr">XR<\/span>4417<\/span>/);
  assert.ok(h.indexOf("4417") < h.indexOf("4402"), "handover order");
  assert.match(h, /radio<\/span><span class="mono">49ff03/);
  assert.doesNotMatch(h, /lead/i);
  assert.match(h, /state passing">Passing/);
  assert.match(h, /head at station 07:58:00/); // NOW = 2027-01-15T08:00Z, head 2 min before (UTC)
  assert.match(h, /47 <span class="err">±4<\/span> mph/);
  assert.match(h, /≠ 61/);
  assert.match(h, /1\.6 <span class="err">±0\.3<\/span> mi/);
  assert.match(h, /13579/);
  assert.match(h, /88 psi · moving/);
  assert.match(h, /polling 13579/);
  assert.match(h, /N6/);
  assert.match(h, /1 remote/);
  assert.match(h, /6 waysides passed/);
  for (const s of ["itc", "eot", "hot", "dpu"]) assert.match(h, new RegExp(`class="s ${s}"`));
  assert.match(h, /href="#\/train\/41\?t=/);
});

test("card: an approaching train says why values are missing", () => {
  const h = L.cardHtml(approaching(), src(ALL4));
  assert.match(h, /state approaching">Approaching/);
  assert.match(h, /2\.7 mi out · ~3 min <span class="err">±1<\/span>/);
  assert.match(h, /not heard yet/);
  assert.match(h, /title="measured when the train clears the blocks at the station"/);
  assert.match(h, /title="no HOT command heard for this EOT unit"/);
  assert.match(h, /title="no DPU messages for this train"/);
  // no road number, EOT or DPU yet: "—" with its reason, never the time
  const bare = { ...approaching(), locos: [], unit_addr: null, dpu: null };
  for (const x of [L.cardHtml(bare, src(ALL4)), L.tableHtml([bare], src(["eot", "itc"]))]) {
    assert.match(x, /class="none" title="not heard yet"/);
    assert.doesNotMatch(x, /class="road[^"]*">\d\d:\d\d/);
  }
});

test("card: fields of a decoder that is not live are hidden, not empty", () => {
  const noHot = L.cardHtml(passing(), src(["eot", "dpu", "itc"]));
  assert.doesNotMatch(noHot, /Head-end link|polling/);
  assert.match(noHot, /Distributed power/);
  const noItc = L.cardHtml(passing(), src(["eot", "hot", "dpu"]));
  assert.doesNotMatch(noItc, /4417|Direction|Speed|Length|waysides passed|head at station|dirbig/);
  assert.match(noItc, /road big">EOT 13579/); // named by the EOT unit
  const noEot = L.cardHtml(passing(), src(["hot", "dpu", "itc"]));
  assert.doesNotMatch(noEot, /88 psi|≠/); // the ≠ needs the Doppler speed (EOT)
  assert.match(noEot, /47 <span class="err">/);
  const itcOnly = L.cardHtml(passing(), src(["itc"]));
  assert.doesNotMatch(itcOnly, /EOT|HOT|DPU|N6/);
  const none = L.cardHtml(passing(), src([]));
  assert.doesNotMatch(none, /class="facts"/);
});

test("table view: columns of a decoder that is not live are left out; Hidden now lists them", () => {
  const s = src(["eot", "dpu", "itc"]);
  const h = L.tableHtml([passing(), approaching()], s);
  assert.match(h, /<th>Locomotives<\/th>/);
  assert.doesNotMatch(h, /Head-end link/);
  assert.match(h, /<th class="num">Brake pipe<\/th>/);
  assert.match(h, /road mid"><span class="rr">XR<\/span>4417<\/span> <span class="more">XR 4402 · radio 49ff03/);
  assert.match(h, /◀ South/);
  assert.match(h, /▶ North/);
  assert.match(h, /data-l="speed"><span class="cf estimated"[^>]*>47/);
  assert.deepEqual(L.hiddenNow(s), ["head-end link"]);
  const noItc = L.tableHtml([passing()], src(["eot", "hot"]));
  assert.doesNotMatch(noItc, /Direction|>Speed<|>Length<|Waysides|4417/);
  assert.match(noItc, /EOT 13579/);
});

test("reducer: new, update, leave, loco numbers and EOT frames", () => {
  const st = L.fromActive({ now_ms: NOW, trains: [approaching()], locos: [{ radio_id: "49ff09", number: null, last_ms: NOW - MIN }] });
  assert.equal(L.trainList(st).length, 1);
  assert.equal(L.applyLive(st, { kind: "train", event: "new", id: 41, record: passing() }), true);
  assert.ok(st.fresh.has(41));
  assert.deepEqual(L.trainList(st).map((t) => t.id), [41, 42]); // newest evidence first
  assert.deepEqual(L.counts(st), { approaching: 1, passing: 1, leaving: 0, heard: 0 });
  const upd = { ...approaching(), state: "passing", last_ms: NOW };
  L.applyLive(st, { kind: "train", event: "update", id: 42, record: upd });
  assert.equal(st.trains.get(42).state, "passing");
  // a handshake names a radio: the card shows the number at once
  assert.equal(L.applyLive(st, { kind: "loco", event: "binding", radio_id: "49ff03", railroad: "xr", number: "2291", ms: NOW }), true);
  assert.equal(st.trains.get(41).locos[2].number, "2291");
  L.applyLive(st, { kind: "loco", event: "handover", radio_id: "49ff09", railroad: "xr", number: "5120", base: "48ff12", ms: NOW });
  assert.equal(st.locos[0].number, "5120");
  assert.equal(st.locos[0].base, "48ff12");
  // an EOT frame updates the brake pipe of the train with that unit
  assert.equal(L.applyLive(st, { ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 13579, pressure_psig: 72, motion: false } } }), true);
  assert.equal(st.trains.get(41).last_pressure, 72);
  assert.match(L.cardHtml(st.trains.get(41), src(ALL4)), /72 psi · stopped/);
  assert.equal(L.applyLive(st, { ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 99999 } } }), false);
  // leave: gone from the list, first of the trains that left
  L.applyLive(st, { kind: "train", event: "leave", id: 41, record: passing() });
  assert.deepEqual([...st.trains.keys()], [42]);
  assert.equal(st.gone[0].id, 41);
  assert.equal(L.applyLive(st, { kind: "wayside", wiu: "x" }), false);
});

test("earlier today: trains of the day only, not active, not locomotive visits or polling", () => {
  const recs = [
    { id: 1, kind: "train", anchor_ms: NOW - 3 * 3_600_000, parts: ["eot:1:1"] },
    { id: 2, kind: "itc", anchor_ms: NOW - 2 * 3_600_000, parts: ["visit:9"] },
    { id: 3, kind: "polling", anchor_ms: NOW - 3_600_000, parts: ["eot:2:2"] },
    { id: 4, kind: "itc", anchor_ms: NOW - 30 * MIN, parts: ["track:a"] },
    { id: 5, kind: "itc", anchor_ms: NOW - 9 * 3_600_000, parts: ["track:b"] }, // yesterday (UTC)
    { id: 41, kind: "train", anchor_ms: NOW - 2 * MIN, parts: ["track:c"] },
  ];
  const e = L.earlierToday(recs, new Set([41]), NOW);
  assert.deepEqual(e.map((r) => r.id), [4, 1]);
  const h = L.earlierHtml([passing()], src(["eot", "itc"]));
  // past records keep what was recorded; the chip of a decoder down now is dashed
  assert.match(h, /class="s hot off"/);
  assert.match(h, /XR<\/span>4417<\/span> <span class="more">\+2/);
  assert.match(L.emptyText(passing(), src(ALL4)), /No trains near the station\. Last: XR 4417 southbound at 07:58\./);
  // no locomotive heard: "—" in the Locomotives column, never the time again
  const bare = L.earlierHtml([{ id: 6, kind: "itc", anchor_ms: NOW - 30 * MIN, parts: ["track:a"], direction: { value: "north" } }], src(ALL4));
  assert.match(bare, /<\/td><td><span class="none" title="not heard"/);
  assert.equal((bare.match(/07:30/g) || []).length, 1);
});

test("locomotives on no train: parked ones say since when", () => {
  const h = L.locosHtml([
    { radio_id: "49ff31", railroad: "xr", number: "5120", base: "48ff12", start_ms: NOW - 20 * MIN, last_ms: NOW - 6 * MIN, parked: false },
    { radio_id: "49ff07", railroad: "xr", number: "3307", base: "48ff10", start_ms: NOW - 5 * 3_600_000, last_ms: NOW - MIN, parked: true },
  ], NOW);
  assert.match(h, /5120.*49ff31.*48ff12.*6 min ago/s);
  assert.match(h, /3307<\/span> <span class="cf possible"[^>]*>parked<\/span>.*since 03:00/s);
});

test("liveTitle: distance and name of the nearest main line", () => {
  const main = { distance_m: 850, line_id: 1, name: "Example Subdivision", usage: "main" };
  const spur = { distance_m: 120, line_id: 2, name: "Example Spur", usage: null };
  assert.equal(L.liveTitle({ nearest: spur, nearest_main: main }), "Live - Nearest Line 850m (0.53 mi) - Example Subdivision");
  // no main line: the nearest track
  assert.equal(L.liveTitle({ nearest: spur, nearest_main: null }), "Live - Nearest Line 120m (0.07 mi) - Example Spur");
  // from 1 km on in km
  assert.equal(L.liveTitle({ nearest_main: { ...main, distance_m: 2345 } }), "Live - Nearest Line 2.35km (1.46 mi) - Example Subdivision");
});

test("liveTitle: parts without data are left out", () => {
  for (const name of [null, undefined, "", " "]) {
    assert.equal(L.liveTitle({ nearest_main: { distance_m: 850, name } }), "Live - Nearest Line 850m (0.53 mi)");
  }
  // not loaded, no line within the radius, no distance
  for (const t of [null, undefined, {}, { nearest: null, nearest_main: null, lines: [] }, { nearest: { distance_m: null, name: "Example Spur" } }]) {
    assert.equal(L.liveTitle(t), "Live");
  }
});
