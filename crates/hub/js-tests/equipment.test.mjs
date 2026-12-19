import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as E from "../static/js/equipment-model.js";

// Made-up locomotives (railroad "XR", invented numbers, radios and bases) and EOT units.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const H = 60 * MIN;
const D = 24 * H;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : null }])),
}, NOW));

const subsets = () => {
  const out = [];
  for (let m = 0; m < 16; m++) out.push(S.ALL.filter((_, i) => m & (1 << i)));
  return out;
};

const train = (id, anchor, dir = "north") => ({ id, anchor_ms: anchor, direction: dir, class: "train", span: { start_ms: anchor - 20 * MIN, end_ms: anchor + 20 * MIN } });
const visit = (id, start, len, link, extra = {}) => ({
  id, radio_id: "49ff12", start_ms: start, end_ms: start + len, sightings: 20,
  bases: [{ base_id: "48ff10" }, { base_id: "48ff11" }], link, ...extra,
});

/** A locomotive's detail as /api/itc/locos/{radio} sends it. */
const detail = () => {
  const a = train(41, NOW - 2 * H), b = train(42, NOW - 26 * H, "south");
  const c1 = train(51, NOW - 30 * H), c2 = train(52, NOW - 31 * H);
  return {
    radio_id: "49ff12",
    bindings: [{ railroad: "xr", number: "4417", address: "l.xr.xr+4417", first_ms: NOW - 16 * D, last_ms: NOW - H, source: "import,live" }],
    number_history: [{ radio_id: "49ff99", railroad: "xr", number: "4417", first_ms: NOW - 400 * D, last_ms: NOW - 300 * D, source: "import" }],
    visits: [
      visit(1, NOW - 150 * MIN, 30 * MIN, "joined", { train: a }),
      visit(2, NOW - 200 * MIN, 15 * MIN, "fragment", { train: a, gap_s: 900 }), // before the train
      visit(3, NOW - 95 * MIN, 10 * MIN, "fragment", { train: a, gap_s: 1500 }), // after it
      visit(4, NOW - 26 * H, 20 * MIN, "joined", { train: b }),
      visit(5, NOW - 32 * H, 40 * MIN, "fits", { fits: { n: 11, records: [c1, c2] } }),
      visit(6, NOW - 31 * H, 40 * MIN, "fits", { fits: { n: 4, records: [c2] } }),
      visit(7, NOW - 40 * H, 12 * MIN, null),
    ],
    trains: [a, b], fits: { n: 11, records: 2 },
    now: null, first_ms: NOW - 16 * D, packets: 1204, sightings_total: 9812,
  };
};

test("number from: live handshake, import, both", () => {
  assert.equal(E.numberFrom("live"), "live handshake");
  assert.equal(E.numberFrom("import"), "import");
  assert.equal(E.numberFrom("import,live"), "live handshake · import agrees");
  assert.equal(E.numberFrom(""), null);
});

test("binding history: this radio's numbers and the number on other radios, newest first", () => {
  const h = E.bindingHistory(detail());
  assert.equal(h.length, 2);
  assert.match(h[0].text, /^this radio is XR 4417 since /);
  assert.match(h[0].text, /live handshake · import agrees/);
  assert.match(h[1].text, /^XR 4417 was on radio 49ff99 from .* \(import\)$/);

  // a radio that changed number: the old binding has an end, the new one "since"
  const d = detail();
  d.number_history = [];
  d.bindings.unshift({ railroad: "xr", number: "3307", first_ms: NOW - 90 * D, last_ms: NOW - 20 * D, source: "live" });
  const h2 = E.bindingHistory(d);
  assert.deepEqual(h2.map((x) => x.text.split(" ").slice(0, 5).join(" ")), ["this radio is XR 4417", "this radio was XR 3307"]);

  // one binding, nothing before
  d.bindings = d.bindings.slice(1);
  assert.match(E.bindingHistory(d).at(-1).text, /^before: not heard/);
  // no number at all
  assert.match(E.bindingHistory({ bindings: [], number_history: [] })[0].text, /no road number/);
});

test("timeline: a train with its fragments is one item, fits N trains is one item, others alone", () => {
  const items = E.timeline(detail());
  assert.deepEqual(items.map((i) => i.kind), ["train", "train", "fits", "visit"]);
  const [a, b, f, v] = items;
  assert.equal(a.train.id, 41);
  assert.deepEqual(a.visits.map((x) => x.id), [2, 1, 3]);
  assert.equal(a.start_ms, NOW - 200 * MIN);
  assert.equal(a.end_ms, NOW - 85 * MIN);
  assert.equal(b.train.id, 42);
  // two visits that fit several trains: once, with the largest N and the union of records
  assert.equal(f.n, 11);
  assert.deepEqual(f.records.map((r) => r.id).sort(), [51, 52]);
  assert.equal(f.visits.length, 2);
  assert.equal(v.visits[0].id, 7);

  const html = E.itemHtml(a, { now: NOW });
  assert.match(html, /\+ 2 more visits of this presence/);
  assert.match(html, /href="#\/train\/41\?t=/);
  assert.match(html, /train ▶ /);
  const fh = E.itemHtml(f, { now: NOW });
  assert.match(fh, /fits 11 trains/);
  assert.match(fh, /near all day/);
  assert.match(E.itemHtml(v, { now: NOW }), /not on a train/);
  // a run of visits on no train at the same bases is one item; another base starts a new one
  const runs = E.timeline({ visits: [
    visit(20, NOW - 5 * H, 5 * MIN, null), visit(21, NOW - 4 * H, 5 * MIN, null),
    visit(22, NOW - 3 * H, 5 * MIN, null, { bases: [{ base_id: "48ff30" }] }), visit(23, NOW - 2 * H, 5 * MIN, null, { bases: [{ base_id: "48ff30" }] }),
  ] });
  assert.deepEqual(runs.map((i) => i.visits.map((x) => x.id)), [[22, 23], [20, 21]]);
  assert.match(E.itemHtml(runs[0], { now: NOW }), /2 visits/);
  // a train reached only by time (no joined visit kept in the window) says so
  const only = E.timeline({ visits: [visit(3, NOW - H, 5 * MIN, "fragment", { train: train(41, NOW - 2 * H) })] });
  assert.match(E.itemHtml(only[0], { now: NOW }), /by time/);
});

test("timeline by day, newest first", () => {
  const days = E.byDay(E.timeline(detail()), NOW);
  assert.equal(days[0].label.startsWith("Today"), true);
  assert.deepEqual(days.map((d) => d.items.length), [1, 2, 1]);
  assert.equal(days[1].label.startsWith("Yesterday"), true);
});

test("loco rows: one per radio (latest binding), radios without a number last, filters", () => {
  const resp = {
    locos: [
      { radio_id: "49ff12", railroad: "xr", number: "4417", first_ms: NOW - 9 * D, last_ms: NOW - H, last_sighting_ms: NOW - H, source: "live", visits: 9, trains: 7 },
      { radio_id: "49ff12", railroad: "xr", number: "3307", first_ms: NOW - 90 * D, last_ms: NOW - 20 * D, source: "live", visits: 9, trains: 7 },
      { radio_id: "83ff02", railroad: "xa", number: "0142", first_ms: NOW - 9 * D, last_ms: NOW - 9 * D, last_sighting_ms: NOW - 30 * H, source: "import", visits: 6, trains: 6 },
      { radio_id: "49ff40", railroad: "xr", number: "6021", first_ms: NOW - 9 * D, last_ms: NOW - 9 * D, last_sighting_ms: null, source: "import", visits: 0, trains: 0 },
    ],
    without_number: [{ radio_id: "49ff9c", last_sighting_ms: NOW - 2 * H, visits: 2, trains: 1 }],
  };
  const rows = E.locoRows(resp);
  assert.deepEqual(rows.map((r) => r.radio_id), ["49ff12", "49ff9c", "83ff02", "49ff40"]);
  assert.equal(rows[0].number, "4417");
  assert.equal(rows[0].bindings, 2);
  assert.equal(rows[1].number, null);
  assert.deepEqual(E.filterLocos(rows, { f: "24h" }, NOW).map((r) => r.radio_id), ["49ff12", "49ff9c"]);
  assert.deepEqual(E.filterLocos(rows, { f: "imported" }, NOW).map((r) => r.radio_id), ["49ff40"]);
  assert.deepEqual(E.filterLocos(rows, { f: "all", rr: "xa" }, NOW).map((r) => r.radio_id), ["83ff02"]);
  assert.deepEqual(E.filterLocos(rows, { f: "all", q: "XR 4417" }, NOW).map((r) => r.radio_id), ["49ff12"]);
  assert.deepEqual(E.filterLocos(rows, { f: "all", q: "ff9c" }, NOW).map((r) => r.radio_id), ["49ff9c"]);
  assert.deepEqual(E.railroads(rows), ["xa", "xr"]);
  const html = E.locoTableHtml(rows, E.view(src(S.ALL)), "49ff12", NOW);
  assert.match(html, /no number yet/);
  // heard now on no train: a dot, not the "now" of a train
  assert.match(E.locoTableHtml([{ ...rows[0], now: { visit_id: 3 } }], E.view(src(S.ALL)), null, NOW), /class="live-dot"/);
  assert.match(html, /class="row sel" data-radio="49ff12"/);
});

test("hidden groups for each of the 16 decoder subsets", () => {
  const units = [
    { unit_addr: 13579, last_ms: NOW - H, first_ms: NOW - D, passes: 3, frames: 99, trains: 2, hot_frames: 0, last_polling_ms: null, min_pressure: 80, max_pressure: 90 },
  ];
  const polled = [{ ...units[0], hot_frames: 4, last_polling_ms: NOW - 2 * H }];
  const loco = { radio_id: "49ff12", number: "4417", railroad: "xr", heard_ms: NOW - MIN, now: { visit_id: 1, train: { id: 41 } }, visits: 1, trains: 1 };
  for (const live of subsets()) {
    const s = src(live);
    const on = (k) => live.includes(k);
    const v = E.view(s, { units });
    // every tab stays (history); its chip is dashed while its decoder is down
    assert.deepEqual(v.tabs.map((t) => t.key), ["locos", "eot", "dpu"], `${live}`);
    for (const t of v.tabs) assert.equal(t.live, on(t.src), `${live} ${t.key}`);
    const tabs = E.tabsHtml(v, "locos", { locos: 1, eot: 1 });
    assert.equal((tabs.match(/not live now<\/span>/g) || []).length, 3 - ["itc", "eot", "dpu"].filter(on).length, `${live}`);
    // "now" follows ITC strictly
    assert.equal(v.nowBadges, on("itc"));
    assert.equal(E.locoTableHtml([loco], v, null, NOW).includes(">now</span>"), on("itc"), `${live}`);
    // HOT polling: shown while HOT is live; left out when down and nothing was polled
    assert.equal(E.unitTableHtml(units, v, null, NOW).includes("Polled by HOT"), on("hot"), `${live}`);
    assert.deepEqual(v.hidden, on("hot") ? [] : ["hot"]);
    // ... and shown with a dashed chip when a listed unit was polled
    const vp = E.view(s, { units: polled });
    const ph = E.unitTableHtml(polled, vp, null, NOW);
    assert.match(ph, /Polled by HOT/);
    assert.equal(ph.includes('class="s hot off"'), !on("hot"), `${live}`);
    assert.deepEqual(vp.hidden, []);
  }
});

test("EOT unit detail: train records link to the Train page", () => {
  const v = E.view(src(S.ALL), { units: [] });
  const u = { unit_addr: 13579, first_ms: NOW - D, last_ms: NOW - H, passes: 2, frames: 40, min_pressure: 80, max_pressure: 90 };
  const d = { unit_addr: 13579, trains: [train(41, NOW - 2 * H), { ...train(43, NOW - 5 * H), class: "idle" }], passes: [{ id: 9, start_ms: NOW - 2 * H, frames: 20, hot_frames: 2, min_pressure: 80, max_pressure: 90 }], last_polling_ms: NOW - 2 * H, hot_frames: 2 };
  const html = E.unitDetailHtml(u, d, v, { now: NOW });
  assert.match(html, /href="#\/train\/41\?t=/);
  assert.match(html, /1 other record \(idle, polling\)/);
  assert.match(html, /Polled by HOT/);
  assert.match(html, /href="#\/raw\/eot\?pass=9"/);
});

test("locomotive detail: bindings, now only while ITC is live, timeline", () => {
  const d = { ...detail(), now: { visit_id: 1, base_id: "48ff11", train: train(41, NOW - 2 * H) } };
  const live = E.locoDetailHtml(d, E.view(src(S.ALL)), { now: NOW });
  assert.match(live, /<dt>Now<\/dt>/);
  assert.match(live, /2 trains · fits 11 trains on 2 records/);
  assert.match(live, /XR 4417 was on radio 49ff99/);
  const down = E.locoDetailHtml(d, E.view(src(["eot", "hot"])), { now: NOW });
  assert.doesNotMatch(down, /<dt>Now<\/dt>/);
  assert.match(down, /href="#\/train\/41/); // history stays
});
