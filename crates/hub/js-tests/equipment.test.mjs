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
  assert.equal(E.numberFrom("live"), "Heard by radio");
  assert.equal(E.numberFrom("From a list"), "From a list");
  assert.equal(E.numberFrom("import,live"), "Heard by radio; the list agrees");
  assert.equal(E.numberFrom(""), null);
});

test("binding history: this radio's numbers and the number on other radios, newest first", () => {
  const h = E.bindingHistory(detail());
  assert.equal(h.length, 2);
  assert.match(h[0].text, /^This radio has the number XR 4417 since /);
  assert.match(h[0].text, /Heard by radio; the list agrees/);
  assert.match(h[1].text, /^XR 4417 was on radio 49ff99 from .* to .*\. From a list\.$/);

  // a radio that changed number: the old binding has an end, the new one "since"
  const d = detail();
  d.number_history = [];
  d.bindings.unshift({ railroad: "xr", number: "3307", first_ms: NOW - 90 * D, last_ms: NOW - 20 * D, source: "live" });
  const h2 = E.bindingHistory(d);
  assert.deepEqual(h2.map((x) => x.text.split(" ").slice(0, 8).join(" ")), ["This radio has the number XR 4417 since", "This radio had the number XR 3307 from"]);

  // one binding, nothing before
  d.bindings = d.bindings.slice(1);
  assert.match(E.bindingHistory(d).at(-1).text, /^fredhub heard no other number for this radio\./);
  // no number at all
  assert.match(E.bindingHistory({ bindings: [], number_history: [] })[0].text, /does not know the number/);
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
  assert.match(html, /2 more visits without a tower change/);
  assert.match(html, /href="#\/train\/41\?t=/);
  assert.match(html, /Northbound train, /);
  const fh = E.itemHtml(f, { now: NOW });
  assert.match(fh, /Possible on 11 trains/);
  assert.match(fh, /near all day/);
  assert.match(E.itemHtml(v, { now: NOW }), /No train matched/);
  // a run of visits on no train at the same bases is one item; another base starts a new one
  const runs = E.timeline({ visits: [
    visit(20, NOW - 5 * H, 5 * MIN, null), visit(21, NOW - 4 * H, 5 * MIN, null),
    visit(22, NOW - 3 * H, 5 * MIN, null, { bases: [{ base_id: "48ff30" }] }), visit(23, NOW - 2 * H, 5 * MIN, null, { bases: [{ base_id: "48ff30" }] }),
  ] });
  assert.deepEqual(runs.map((i) => i.visits.map((x) => x.id)), [[22, 23], [20, 21]]);
  assert.match(E.itemHtml(runs[0], { now: NOW }), /2 visits/);
  // a train reached only by time (no joined visit kept in the window) says so
  const only = E.timeline({ visits: [visit(3, NOW - H, 5 * MIN, "fragment", { train: train(41, NOW - 2 * H) })] });
  assert.match(E.itemHtml(only[0], { now: NOW }), /matched this visit only by its time/);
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
  assert.match(html, /Number unknown/);
  // heard now on no train: "Heard now", not "On a train now"
  assert.match(E.locoTableHtml([{ ...rows[0], now: { visit_id: 3 } }], E.view(src(S.ALL)), null, NOW), />Heard now</);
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
    // every tab stays (history); a note tells when its receiver does not report
    assert.deepEqual(v.tabs.map((t) => t.key), ["locos", "eot", "dpu"], `${live}`);
    for (const t of v.tabs) assert.equal(t.live, on(t.src), `${live} ${t.key}`);
    for (const t of v.tabs) assert.equal(E.tabsHtml(v, t.key, { locos: 1, eot: 1 }).includes("This receiver does not report now"), !on(t.src), `${live} ${t.key}`);
    // "now" follows ITC strictly
    assert.equal(v.nowBadges, on("itc"));
    assert.equal(E.locoTableHtml([loco], v, null, NOW).includes(">On a train now</span>"), on("itc"), `${live}`);
    // front device messages: in the detail while HOT is live; left out when down and none was stored
    const front = (us) => E.unitDetailHtml(us[0], { ...us[0], trains: [], passes: [] }, E.view(s, { units: us }), { now: NOW }).includes("<dt>Front device</dt>");
    assert.equal(front(units), on("hot"), `${live}`);
    assert.deepEqual(v.hidden, on("hot") ? [] : ["hot"]);
    assert.equal(front(polled), true);
    assert.deepEqual(E.view(s, { units: polled }).hidden, []);
  }
});

test("EOT unit detail: train records link to the Train page", () => {
  const v = E.view(src(S.ALL), { units: [] });
  const u = { unit_addr: 13579, first_ms: NOW - D, last_ms: NOW - H, passes: 2, frames: 40, min_pressure: 80, max_pressure: 90 };
  const d = { unit_addr: 13579, trains: [train(41, NOW - 2 * H), { ...train(43, NOW - 5 * H), class: "idle" }], passes: [{ id: 9, start_ms: NOW - 2 * H, frames: 20, hot_frames: 2, min_pressure: 80, max_pressure: 90 }], last_polling_ms: NOW - 2 * H, hot_frames: 2 };
  const html = E.unitDetailHtml(u, d, v, { now: NOW });
  assert.match(html, /href="#\/train\/41\?t=/);
  assert.match(html, /Other records: 1\./);
  assert.match(html, /Front device<\/dt><dd>2 messages\. Last: 2 hours ago\./);
  assert.match(html, /href="#\/raw\/eot\?pass=9"/);
});

test("locomotive detail: bindings, now only while ITC is live, timeline", () => {
  const d = { ...detail(), now: { visit_id: 1, base_id: "48ff11", train: train(41, NOW - 2 * H) } };
  const live = E.locoDetailHtml(d, E.view(src(S.ALL)), { now: NOW });
  assert.match(live, /<dt>Now<\/dt>/);
  assert.match(live, /2 trains, possible on 11 more/);
  assert.match(live, /XR 4417 was on radio 49ff99/);
  const down = E.locoDetailHtml(d, E.view(src(["eot", "hot"])), { now: NOW });
  assert.doesNotMatch(down, /<dt>Now<\/dt>/);
  assert.match(down, /href="#\/train\/41/); // history stays
});

test("locomotive detail: numbers and radio IDs are escaped", () => {
  const evil = '<img src=x onerror="x()">';
  const d = { ...detail(), radio_id: evil };
  d.bindings = [1, 2].map((n) => ({ railroad: evil, number: evil, first_ms: NOW - n * D, last_ms: NOW, source: evil }));
  d.number_history = [{ railroad: evil, number: evil, radio_id: evil, first_ms: NOW - D, last_ms: NOW, source: evil }];
  const h = E.locoDetailHtml(d, E.view(src(S.ALL)), { now: NOW });
  assert.match(h, /This radio had the number &lt;IMG/);
  assert.doesNotMatch(h, /<img|&amp;lt;/i);
});

test("an estimated number has its mark, and a decoded number wins", () => {
  const row = { radio_id: "2932ea", last_sighting_ms: NOW - MIN, visits: 1, trains: 0, inferred: { railroad: "xr", number: "10" } };
  const rows = E.locoRows({ locos: [], without_number: [row] });
  const html = E.locoTableHtml(rows, { nowBadges: true }, null, NOW);
  assert.match(html, /XR<\/span>10<\/span>.*>estimated</);
  assert.doesNotMatch(html, /Number unknown/);
  assert.deepEqual(E.railroads(rows), ["xr"]);
  assert.equal(E.filterLocos(rows, { f: "all", q: "XR 10" }, NOW).length, 1);
  assert.equal(E.filterLocos(rows, { f: "all", rr: "xa" }, NOW).length, 0);
  assert.doesNotMatch(E.locoTableHtml([{ ...rows[0], railroad: "xr", number: "77" }], { nowBadges: true }, null, NOW), /estimated/);
});

test("a radio that gives two numbers at the same time: both numbers, in one order", () => {
  const b = (number, first_ms, last_ms) => ({ radio_id: "4900aa", railroad: "xr", number, address: `l.xr.xr+${number}`, first_ms, last_ms, last_sighting_ms: NOW, source: "live", packets: 5 });
  const [old, one, two] = [b("3300", NOW - 90 * H, NOW - 80 * H), b("4401", NOW - 2 * H, NOW - H), b("4402", NOW - 1.9 * H, NOW - 0.5 * H)];
  for (const locos of [[two, one, old], [one, two, old]]) {
    const rows = E.locoRows({ locos, without_number: [] });
    assert.equal(rows.length, 1);
    assert.equal(rows[0].number, "4401");
    assert.deepEqual(rows[0].also.map((x) => x.number), ["4402"]);
    const html = E.locoTableHtml(rows, E.view(src(S.ALL)), null, NOW);
    assert.match(html, /4401.*also.*4402/s);
    assert.doesNotMatch(html, /3300/);
    // each of the two numbers finds it, an old one does not
    assert.equal(E.filterLocos(rows, { q: "XR4402" }, NOW).length, 1);
    assert.equal(E.filterLocos(rows, { q: "3300" }, NOW).length, 0);
  }
  const d = { ...detail(), bindings: [old, one, two], number_history: [] };
  const h = E.bindingHistory(d).map((x) => x.text);
  assert.match(h[0], /^This radio gives 2 numbers at the same time: XR 4401 and XR 4402\. Possibly two locomotives have the same radio ID\.$/);
  assert.match(h[1], /^This radio has the number XR 4402 since /);
  assert.match(h[2], /^This radio has the number XR 4401 since /);
  assert.match(h[3], /^This radio had the number XR 3300 from /);
  assert.match(E.locoDetailHtml(d, E.view(src(S.ALL)), { now: NOW }), /<header>.*4401.*also.*4402.*<\/header>/s);
  // one number after the other is a change, as before
  const c = E.locoRows({ locos: [b("4402", NOW - H, NOW), b("4401", NOW - 9 * H, NOW - 2 * H)], without_number: [] });
  assert.equal(c[0].number, "4402");
  assert.deepEqual(c[0].also, []);
});
