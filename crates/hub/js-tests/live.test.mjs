import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as L from "../static/js/live-model.js";

// Made-up trains (railroad "XR", invented numbers), as /api/trains/active sends them.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
setZone("UTC");
Date.now = () => NOW; // the card tells what is recent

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
  unit_addr: 13579, eot: { unit_addr: 13579, confidence: "probable", start_ms: NOW - 30 * MIN, first_ms: NOW - 29 * MIN, heard_ms: NOW - 10_000, motion: true }, last_pressure: 88, moving_frames: 100, hot_frames: 4,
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

test("card: first what happens, then the technical details in a fold", () => {
  const h = L.cardHtml(passing(), src(ALL4));
  const [plain, tech] = h.split("<details");
  assert.match(plain, /Southbound train/);
  assert.match(plain, /state passing">Here now|state passing"[^>]*>Here now/);
  assert.match(plain, /The front passed the receiver at 7:58 AM\./); // NOW = 2027-01-15T08:00Z, front 2 min before (UTC)
  assert.match(plain, /XR<\/span>4417.*likely.*and 2 more/s);
  assert.match(plain, /about <span [^>]*>47 mph <span class="err">\(±4\)<\/span>/);
  assert.match(plain, /≠ 61/);
  assert.match(plain, /about 1\.6 miles <span class="err">\(±0\.3\)<\/span>/);
  assert.match(plain, /The rear of the train moves\./);
  assert.doesNotMatch(plain.replace(/data-tip="[^"]*"/g, ""), /EOT|HOT|DPU|ITC|psi|13579|49ff/);
  assert.ok(tech.indexOf("4417") < tech.indexOf("4402"), "tower change order");
  assert.match(tech, /number unknown, radio<\/span> <span class="mono">49ff03/);
  assert.match(tech, /88 psi/);
  assert.match(tech, /Speaks to rear device 13579/);
  assert.match(tech, /Power level 6 of 8/);
  assert.match(tech, /Signal sites passed<\/dt><dd>6/);
  assert.match(h, /href="#\/train\/41\?t=/);
  assert.match(L.cardHtml(passing(), src(ALL4), { tech: true }), /<details[^>]* open/);
});

test("card: a train on the way says when it arrives, and why values are missing", () => {
  const h = L.cardHtml(approaching(), src(ALL4));
  assert.match(h, />On the way</);
  assert.match(h, /2\.7 miles from the receiver\. The front arrives in about 3 minutes <span class="err">\(2 to 4 minutes\)<\/span>\./);
  assert.match(h, /fredhub measures the length when the train passes the receiver\./);
  assert.match(h, /data-tip="Not heard yet\."/);
  assert.match(h, /data-tip="fredhub heard no remote locomotives for this train\."/);
  // no locomotive number yet: never the time in its place
  const bare = { ...approaching(), locos: [], unit_addr: null, dpu: null };
  for (const x of [L.cardHtml(bare, src(ALL4)), L.tableHtml([bare], src(["eot", "itc"]))]) {
    assert.match(x, /data-tip="Not heard yet\."/);
    assert.doesNotMatch(x, /class="road[^"]*">\d+:\d\d/);
  }
});

test("a train that goes away and did not pass: Moves away, not On the way", () => {
  L.setPlace({ mp: 112, cont: 112 });
  // the hub says "passing" for a position past the receiver, also when it first heard the train there
  const t = { ...passing(), at_station: null, eot: null, waysides: [{ milepost: 110, head_ms: NOW - MIN }], position: { milepost: 109, rising_mileposts: false } };
  assert.equal(L.stateOf(t), "away");
  assert.match(L.cardHtml(t, src(ALL4)), />Moves away</);
  // a signal site before the receiver, or a time at the receiver: it passed
  assert.equal(L.stateOf({ ...t, waysides: [{ milepost: 114, head_ms: NOW - 9 * MIN }, ...t.waysides] }), "passing");
  assert.equal(L.stateOf({ ...t, at_station: { head_ms: NOW - 2 * MIN } }), "passing");
  L.setPlace(null); // no place on the line: the state of the hub
  assert.equal(L.stateOf(t), "passing");
});

test("a train that stopped after it passed: Still nearby, with the times", () => {
  const t = { ...passing(), state: "heard", position: null, waysides: [], leave_ms: null, nearby: { stopped_ms: NOW - 9 * MIN, last_ms: NOW - MIN } };
  assert.equal(L.stateOf(t), "nearby");
  const p = L.stateParts(t, src(["eot"]));
  assert.match(p.badge, /Still nearby/);
  assert.match(p.line, /The rear passed .* at .*, then the train stopped at .*\. Last heard nearby: /);
});

test("a parked train: its state, last on the list, hidden with the button, back when it moves", () => {
  const t = { ...passing(), id: 77, state: "heard", unit_addr: 24680, last_ms: NOW, parked: { since_ms: NOW - 42 * MIN, last_ms: NOW } };
  assert.equal(L.stateOf(t), "parked");
  assert.equal(L.stateOf({ ...t, nearby: { stopped_ms: NOW, last_ms: NOW } }), "parked");
  const p = L.stateParts(t, src(ALL4));
  assert.match(p.badge, />Parked</);
  assert.match(p.line, /The rear device reports no motion since \d+:\d\d [AP]M\./);
  assert.doesNotMatch(L.stateParts(t, src(["itc"])).line, /rear device/);
  assert.doesNotMatch(L.cardHtml(t, src(ALL4)), /The rear of the train (moves|does not move)/);
  assert.match(L.tableHtml([t], src(["eot"])), />Parked</);
  // the speed is from before it stopped
  for (const h of [L.cardHtml(t, src(ALL4)), L.tableHtml([t], src(ALL4)), L.diagramLabel(t, src(ALL4))]) assert.doesNotMatch(h, /mph/);
  const s = L.fromActive({ trains: [t, { ...passing(), last_ms: NOW - 5 * MIN }] });
  assert.equal(L.counts(s).parked, 1);
  assert.deepEqual(L.trainList(s).map((x) => x.id), [41, 77]); // last, also with the newest message
  assert.deepEqual(L.trainList(s, { parked: false }).map((x) => x.id), [41]);
  assert.equal(L.parkedButton(s, true), "Hide 1 parked train");
  assert.equal(L.parkedButton(s, false), "Show 1 parked train");
  const eot = (motion) => ({ ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 24680, motion, pressure_psig: 88 } } });
  L.applyLive(s, eot(false));
  assert.equal(L.stateOf(s.trains.get(77)), "parked");
  L.applyLive(s, eot(true));
  assert.equal(L.stateOf(s.trains.get(77)), "away"); // it had passed the station
  assert.equal(L.trainList(s, { parked: false }).length, 2);
  assert.equal(L.parkedButton(s, false), "");
});

test("a train that was parked and moves again stays, and says until when it was parked", () => {
  const was = { since_ms: NOW - 60 * MIN, last_ms: NOW - 20 * MIN };
  const t = { ...passing(), state: "heard", was_parked: was, clear_ms: NOW - 70 * MIN, head_ms: NOW - 72 * MIN,
    position: { ...passing().position, mp_cont: 130 } };
  L.setPlace({ mp: 112, cont: 112 });
  const p = L.stateParts(t, src(ALL4));
  L.setPlace(null);
  assert.equal(p.key, "away"); // it can be many miles away: a repeater carries its rear device
  assert.match(p.badge, />Moves away</);
  assert.match(p.line, /^It is 18 miles from .*passed .* at \d+:\d\d [AP]M\. The train was parked until \d+:\d\d [AP]M\.$/);
  assert.doesNotMatch(p.line, /did not hear it pass/);
  assert.doesNotMatch(L.stateParts(t, src(["itc"])).line, /parked/);
  // without the signals, or when they do not place it: no place, but the time when it passed
  for (const q of [L.stateParts({ ...t, eot: { ...t.eot, closest: { ms: t.clear_ms } } }, src(["eot"])), L.stateParts({ ...t, position: null, none: { position: "front_without_rear" } }, src(ALL4))]) {
    assert.equal(q.key, "heard");
    assert.match(q.line, /passed .* at \d+:\d\d [AP]M\..*parked until/);
    assert.doesNotMatch(q.line, /It is|mile marker/);
  }
  // it had not passed: it is on its way, or its place is not known
  const on = { ...t, state: "approaching", clear_ms: null, head_ms: null, at_station: null, eot: { ...t.eot, closest: null } };
  assert.equal(L.stateOf(on), "approaching");
  assert.match(L.stateParts(on, src(ALL4)).line, /was parked until/);
  assert.equal(L.stateOf({ ...on, state: "heard", position: null }), "heard");
  // the message with motion comes before the hub's update
  const s = L.fromActive({ trains: [{ ...t, was_parked: undefined, unit_addr: 24680, parked: was }] });
  L.applyLive(s, { ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 24680, motion: true, pressure_psig: 88 } } });
  assert.equal(L.stateOf([...s.trains.values()][0]), "away");
});

test("a rear device that is silent for 10 minutes: its last values have their time, and there is no motion", () => {
  const eot = { unit_addr: 13579, confidence: "confirmed", start_ms: NOW - 26 * 60 * MIN, first_ms: NOW - 25 * 60 * MIN, heard_ms: NOW - 3 * MIN, motion: true };
  const t = { ...passing(), state: "heard", position: null, head_ms: null, clear_ms: null, eot };
  // heard now: the first message of the device itself (not a command to it), with the date of yesterday
  let h = L.cardHtml(t, src(ALL4));
  assert.match(h, /fredhub hears the rear device of this train\. First heard: 7:00 AM on Jan 14\./);
  assert.match(h, /The rear of the train moves\./);
  assert.match(h, /88 psi at 7:57 AM</);
  // the newest message says that it stands, whatever it did before
  assert.match(L.cardHtml({ ...t, eot: { ...eot, motion: false } }, src(ALL4)), /The rear of the train does not move\./);
  // signals keep the train on the page, but the device is silent
  h = L.cardHtml({ ...t, eot: { ...eot, heard_ms: NOW - 10 * MIN } }, src(ALL4));
  assert.match(h, /Rear device last heard: 7:50 AM\./);
  assert.match(h, /88 psi at 7:50 AM</);
  assert.doesNotMatch(h, /hears the rear device|The rear of the train/);
  // a new message counts at once
  const s = L.fromActive({ trains: [{ ...t, eot: { ...eot, heard_ms: NOW - 10 * MIN } }] });
  L.applyLive(s, { ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 13579, pressure_psig: 72, motion: true } } });
  assert.match(L.cardHtml(L.trainList(s)[0], src(ALL4)), /The rear of the train moves\..*72 psi at 8:00 AM</s);
});

test("a length that is too long for a train is not reliable", () => {
  const t = (miles, error_miles) => L.lengthHtml({ ...passing(), length: { block: { miles, error_miles, source: "itc", confidence: "estimated" } } });
  assert.match(t(7.2, 0.5), /Not reliable/);
  assert.match(t(1.2, 0.9), /less than 2\.1 miles/);
});

test("card: fields of a decoder that is not live are hidden, not empty", () => {
  const noHot = L.cardHtml(passing(), src(["eot", "dpu", "itc"]));
  assert.doesNotMatch(noHot, /Front device/);
  assert.match(noHot, /Remote locomotives/);
  const noItc = L.cardHtml(passing(), src(["eot", "hot", "dpu"]));
  assert.doesNotMatch(noItc, /4417|Southbound|Speed|Length|Signal sites passed|The front passed/);
  const noEot = L.cardHtml(passing(), src(["hot", "dpu", "itc"]));
  assert.doesNotMatch(noEot, /88 psi|≠/); // the ≠ needs the speed from the rear device (EOT)
  assert.match(noEot, /about <span [^>]*>47 mph <span class="err">/);
  const itcOnly = L.cardHtml(passing(), src(["itc"]));
  assert.doesNotMatch(itcOnly, /Rear device|Front device|Remote locomotives|Power level/);
  assert.doesNotMatch(L.cardHtml(passing(), src([])), /<details/);
});

test("list view: columns of a decoder that is not live are left out", () => {
  const s = src(["eot", "dpu", "itc"]);
  const h = L.tableHtml([passing(), approaching()], s);
  for (const c of ["Train", "Position", "Locomotives", "Speed", "Length"]) assert.match(h, new RegExp(`<th>${c}</th>`));
  assert.match(h, /Southbound train/);
  assert.match(h, /Northbound train/);
  assert.match(h, /XR<\/span>4417.*and 2 more/s);
  assert.deepEqual(L.hiddenNow(s), ["front device"]);
  const noItc = L.tableHtml([passing()], src(["eot", "hot"]));
  assert.doesNotMatch(noItc, /<th>(Locomotives|Speed|Length)<|4417|Southbound/);
});

test("reducer: new, update, leave, loco numbers and EOT frames", () => {
  const st = L.fromActive({ now_ms: NOW, trains: [approaching()], locos: [{ radio_id: "49ff09", number: null, last_ms: NOW - MIN }] });
  assert.equal(L.trainList(st).length, 1);
  assert.equal(L.applyLive(st, { kind: "train", event: "new", id: 41, record: passing() }), true);
  assert.ok(st.fresh.has(41));
  assert.deepEqual(L.trainList(st).map((t) => t.id), [41, 42]); // newest evidence first
  assert.deepEqual(L.counts(st), Object.assign({ approaching: 1, passing: 1, leaving: 0, nearby: 0, parked: 0, away: 0, heard: 0 }));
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
  assert.match(L.cardHtml(st.trains.get(41), src(ALL4)), /72 psi/);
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
  assert.match(h, /7:58 AM/);
  assert.match(h, /XR<\/span>4417.*and 2 more/s);
  assert.match(L.emptyText(passing(), src(ALL4)), /No trains near the receiver now\..*7:58 AM \(locomotive XR 4417\)\./);
  // no locomotive heard: "—" in the Locomotives column, never the time again
  const bare = L.earlierHtml([{ id: 6, kind: "itc", anchor_ms: NOW - 30 * MIN, parts: ["track:a"], direction: { value: "north" } }], src(ALL4));
  assert.match(bare, /data-tip="Not heard\."/);
  assert.equal((bare.match(/7:30 AM/g) || []).length, 1);
});

test("locomotives on no train: parked ones say since when", () => {
  const h = L.locosHtml([
    { radio_id: "49ff31", railroad: "xr", number: "5120", base: "48ff12", start_ms: NOW - 20 * MIN, last_ms: NOW - 6 * MIN, parked: false },
    { radio_id: "49ff07", railroad: "xr", number: "3307", base: "48ff10", start_ms: NOW - 5 * 3_600_000, last_ms: NOW - MIN, parked: true },
  ], NOW);
  assert.match(h, /5120.*6 minutes ago/s);
  assert.match(h, /3307.*Possibly parked.*First heard: 3:00 AM/s);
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

const EVIL = '<img src=x onerror="x()">';

test("brake air pressure from a message: only a number goes on the page", () => {
  const s = L.fromActive({ now_ms: NOW, trains: [passing()], locos: [] });
  const eot = (pressure_psig) => L.applyLive(s, { kind: "frame", ts_ms: NOW, msg: { type: "eot", eot: { unit_addr: 13579, pressure_psig, motion: 1 } } });
  assert.equal(eot(86), true);
  assert.match(L.cardHtml(L.trainList(s)[0], src(ALL4)), /86 psi/);
  for (const bad of [EVIL, "85", {}, [EVIL], true, null, NaN]) {
    eot(bad);
    const h = L.cardHtml(L.trainList(s)[0], src(ALL4));
    assert.match(h, /86 psi/, String(bad)); // the last good value stays
    assert.doesNotMatch(h, /<img/);
    // the same value in the hub's own record
    const r = L.cardHtml({ ...passing(), last_pressure: bad }, src(ALL4));
    assert.doesNotMatch(r, /<img|psi/, String(bad));
  }
});

test("locomotive numbers are escaped on the page", () => {
  const t = passing();
  t.locos = [EVIL, EVIL, null].map((number, i) => ({ radio_id: `${EVIL}${i}`, railroad: EVIL, number, handover: { ms: NOW + i }, source: "itc" }));
  assert.doesNotMatch(L.cardHtml(t, src(ALL4), { tech: true }), /<img/i);
  assert.doesNotMatch(L.emptyText(t, src(ALL4)), /<img/i);
});

test("a train on a line without line data: towards a signal site, no compass, no promise of a speed", () => {
  const t = {
    id: 51, kind: "itc", state: "approaching", anchor_ms: NOW - 9 * MIN, last_ms: NOW - MIN, sources: ["itc"], parts: ["track:999-2:r:x:1"],
    locos: [], speeds: {}, length: {}, line: { railroad: 999, line: 2, learned: true, minutes_left: 6 },
    direction: { value: null, disagree: false, towards: { wiu: "799900204003", name: "CP <Hilltop>" }, sources: [{ value: null, method: "learned_order" }] },
    waysides: [{ wiu: "799900201003", name: null, head_ms: NOW - 9 * MIN }, { wiu: "799900202003", name: null, head_ms: NOW - 2 * MIN }],
    none: { direction: "no_compass", speed_wayside: "no_mileposts", length: "no_mileposts" },
  };
  for (const h of [L.cardHtml(t, src(ALL4)), L.tableHtml([t], src(["eot", "itc"]))]) {
    assert.match(h, /Train towards CP &lt;Hilltop&gt;/);
    assert.match(h, /It passed site 20 at/);
    assert.doesNotMatch(h, /undefined|NaN|nullbound|measures|arrives/);
  }
  // with an estimate of the hub
  assert.match(L.cardHtml({ ...t, eta_s: 360, eta_error_s: 210, eta_ms: NOW + 6 * MIN }, src(ALL4)), /The front arrives in about 6 minutes.*3 to 10 minutes/);
  assert.match(L.directionHtml(t), /Towards CP &lt;Hilltop&gt;/);
  assert.match(L.directionHtml({ direction: null }), /Unknown/);
  assert.match(L.heldHtml([{ ...t, hidden: "too_far_time" }], src(ALL4)), /Not shown: a train towards CP &lt;Hilltop&gt;\. This page shows trains that are about 20 minutes away/);
});

test("the street at the front of a train", () => {
  const all = src(ALL4), line = (t, st = all) => L.stateParts(t, st).line;
  const now = { street: "Main St", city: "Example City", crossing: "000001A", ms: null };
  const past = { ...now, ms: NOW - 5 * MIN };
  assert.match(line({ ...approaching(), near: now }), /The front is near Main St\./);
  assert.match(line({ ...approaching(), near: past }), /The front was near Main St at [\d:]+ [AP]M\./);
  assert.doesNotMatch(line(approaching()), /near/);
  assert.match(line({ ...approaching(), near: { ...now, street: "A <b> St" } }), /A &lt;b&gt; St/);
  // from before the train passed the receiver: old news
  assert.doesNotMatch(line({ ...passing(), near: past }), /near/);
  assert.match(line({ ...passing(), near: now }), /The front passed .* near Main St\./);
  // parked: one sentence with the mile marker
  const p = { ...passing(), state: "heard", parked: { since_ms: NOW - 42 * MIN, last_ms: NOW } };
  assert.match(line({ ...p, near: now }), /The front is near Main St, at about mile marker 112\./);
  assert.match(line(p), /The front is near mile marker 112\./);
  assert.doesNotMatch(line({ ...p, near: now }, src(["eot"])), /Main St/);
  assert.match(L.tableHtml([{ ...approaching(), near: now }], all), /near Main St/);
});

test("short list: from three trains that fredhub hears; parked, silent and held trains do not count", () => {
  const t = (id, more) => ({ ...approaching(), id, ...more });
  const count = (...trains) => L.heardCount(L.fromActive({ trains }), NOW);
  assert.equal(count(t(1), t(2), t(3)), 3);
  assert.equal(count(t(1), t(2), t(3, { parked: { since_ms: NOW - MIN } })), 2);
  assert.equal(count(t(1), t(2), t(3, { last_ms: NOW - 11 * MIN })), 2);
  assert.equal(count(t(1), t(2), t(3, { last_ms: NOW - 11 * MIN, live_eot_ms: NOW - MIN })), 3, "a new EOT message");
  assert.equal(count(t(1), t(2), t(3, { hidden: "far" })), 2);
});

test("short list: it stays for two minutes after the number goes below three", () => {
  let st = L.shortList(null, 2, NOW);
  assert.equal(st.short, false);
  st = L.shortList(st, 3, NOW);
  assert.equal(st.short, true);
  st = L.shortList(st, 2, NOW + MIN);
  assert.equal(st.short, true);
  st = L.shortList(st, 3, NOW + 2 * MIN); // back at three: the time starts again
  st = L.shortList(st, 2, NOW + 3 * MIN);
  assert.equal(L.shortList(st, 2, NOW + 4.9 * MIN).short, true);
  assert.equal(L.shortList(st, 2, NOW + 5 * MIN).short, false);
});

test("short list: one line for each train, and the open one has its full card", () => {
  const bare = { ...approaching(), id: 43, locos: [], direction: { value: "south" } };
  const h = L.shortHtml([passing(), approaching(), bare], src(ALL4), { open: new Set([42]) });
  assert.equal(h.match(/<summary class="hd">/g).length, 3);
  assert.deepEqual([...h.matchAll(/<details class="tc[^>]*data-id="(\d+)" open>/g)].map((m) => m[1]), ["42"]);
  assert.match(h, /XR 4417 \+2<small>Southbound · front passed at 7:58 AM</);
  assert.match(h, /XR 7035<small>Northbound · 2\.7 mi · in 3 min</);
  assert.match(h, /Southbound #43<small>2\.7 mi · in 3 min</);
  assert.match(h, /Train details →/);
  const parked = { ...passing(), parked: { since_ms: NOW - 30 * MIN, last_ms: NOW } };
  assert.match(L.shortHtml([parked], src(ALL4)), /Southbound · since 7:30 AM</);
  // without ITC: no number, direction, distance or arrival
  assert.doesNotMatch(L.shortHtml([approaching()], src(["eot"])), /<summary[^]*?(7035|Northbound| mi | min)[^]*?<\/summary>/);
});

test("card and table: a train without a locomotive number shows the name that the map has", () => {
  const bare = { ...approaching(), id: 43, locos: [] };
  assert.match(L.cardHtml(bare, src(ALL4)), /Northbound train<small>#43</);
  assert.match(L.tableHtml([bare], src(["itc"])), /#43</);
  assert.doesNotMatch(L.cardHtml(approaching(), src(ALL4)), /#42</);
});

test("an estimated number shows with its mark, but a decoded one names the train", () => {
  const guess = { radio_id: "8339cd", railroad: null, number: null, inferred: { railroad: "xr", number: "13" }, last_ms: NOW - MIN };
  assert.match(L.locosHtml([guess], NOW), /XR<\/span>13<\/span>.*>estimated</);
  assert.match(L.roadHtml(guess), />estimated</);
  assert.equal(L.plainRoad(guess), "XR 13 (estimated)");
  assert.doesNotMatch(L.roadHtml({ ...guess, railroad: "xr", number: "77" }), /estimated/);
});

test("Go to train: only for a train that the map draws and that has a known position", () => {
  const go = />Go to train</;
  for (const fold of [false, true]) {
    const h = L.cardHtml(passing(), src(ALL4), { fold, onMap: true });
    assert.match(h, /<button type="button" class="go" data-id="41" aria-label="Go to train XR 4417 \+2">Go to train</);
    assert.doesNotMatch(L.cardHtml(passing(), src(ALL4), { fold }), go);
  }
  // on a line without the receiver: the page says "Position unknown", so there is no button beside it
  const other = L.cardHtml({ ...passing(), head_ms: null }, src(ALL4), { onMap: true });
  assert.match(other, />Position unknown</);
  assert.doesNotMatch(other, go);
  // the short list: a button for the trains on the map only
  const list = L.shortHtml([passing(), approaching()], src(ALL4), { onMap: new Map([[42, [44, -99.6]]]) });
  assert.deepEqual([...list.matchAll(/class="go" data-id="(\d+)"/g)].map((m) => m[1]), ["42"]);
  assert.doesNotMatch(L.tableHtml([passing()], src(["eot", "itc"])), go); // no map
});
