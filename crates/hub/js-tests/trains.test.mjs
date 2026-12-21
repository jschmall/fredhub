import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as T from "../static/js/trains-model.js";

// Made-up records (railroad "XR", invented numbers and units), as /api/trains sends them.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : null }])),
}, NOW));

/** A joined train with a value from every decoder. */
const full = () => ({
  id: 7, class: "train", anchor_ms: NOW - 60 * MIN, sources: ["eot", "hot", "itc", "dpu"],
  parts: ["eot:13579:1", "track:999-1:f:x:1", "visit:1", "dpu:7"],
  at_station: { head_ms: NOW - 60 * MIN, confidence: "estimated", source: "itc" },
  direction: { value: "south", disagree: false },
  waysides: [{ milepost: 120, head_ms: NOW - 70 * MIN }, { milepost: 110, head_ms: NOW - 62 * MIN }],
  locos: [
    { radio_id: "49ff02", railroad: "xr", number: "4402", handover: { ms: NOW - 55 * MIN }, confidence: "probable" },
    { radio_id: "49ff01", railroad: "xr", number: "4417", handover: { ms: NOW - 58 * MIN }, confidence: "probable" },
  ],
  speeds: { wayside: { mph: 47.2, error_mph: 4, confidence: "estimated" }, doppler: { mph: 61, confidence: "possible" }, compare: { disagree: true } },
  length: { block: { miles: 1.62, error_miles: 0.3, confidence: "estimated" } },
  unit_addr: 13579, eot: { unit_addr: 13579, confidence: "probable", join: "closest_approach", start_ms: NOW - 80 * MIN, end_ms: NOW - 40 * MIN },
  min_pressure: 73, max_pressure: 90, hot_frames: 12,
  dpu: { units: [{ role: "lead" }, { role: "remote" }], confidence: "probable", source: "dpu" },
  none: {},
});

/** A record with only what the decoders of `subset` gave (the rest missing, with reasons). */
function only(subset) {
  const r = full();
  r.sources = r.sources.filter((s) => subset.includes(s));
  if (!subset.includes("itc")) {
    delete r.at_station; delete r.waysides; r.direction = null; r.locos = []; r.speeds = { ...r.speeds, wayside: undefined, compare: undefined }; r.length = {};
  }
  if (!subset.includes("eot") && !subset.includes("hot")) {
    r.unit_addr = null; delete r.eot; delete r.min_pressure; delete r.max_pressure; delete r.hot_frames; r.speeds.doppler = undefined;
    if (r.waysides) r.none.eot = "no_eot_presence_fits";
  } else if (!subset.includes("eot")) {
    r.class = "polling"; r.eot.kind = "polling"; delete r.min_pressure; delete r.max_pressure; r.speeds.doppler = undefined;
    r.none.doppler = "no_eot_frames"; r.none.brake_pipe = "no_eot_frames";
  } else if (!subset.includes("hot")) {
    r.hot_frames = 0; r.none.hot = "no_hot_command";
  }
  if (!subset.includes("dpu")) { r.dpu = null; if (r.waysides || r.eot) r.none.dpu = "no_dpu"; }
  return r;
}

const SUBSETS = Array.from({ length: 16 }, (_, m) => S.ALL.filter((_, i) => m & (1 << i)));
const cellsOf = (html) => [...html.matchAll(/<td[^>]*>(.*?)<\/td>/g)].map((x) => x[1]);
const labelsOf = (html) => [...html.matchAll(/<td[^>]*data-l="([^"]+)"/g)].map((x) => x[1]);

test("16 subsets of live decoders: past rows show what was recorded, groups follow the hide rule", () => {
  assert.equal(SUBSETS.length, 16);
  for (const live of SUBSETS) {
    const s = src(live);
    // a page with one fully joined past train: every group stays (recorded), chips dashed when down
    const { groups, hidden } = T.columns(s, [full()]);
    assert.deepEqual(groups.map((g) => g.src), ["itc", "eot", "hot", "dpu"], `live ${live}`);
    assert.deepEqual(hidden, []);
    for (const g of groups) assert.equal(g.live, live.includes(g.src));
    const html = T.tableHtml([full()], s, new Map(), NOW, { tech: true });
    for (const k of ["eot", "hot", "dpu"]) assert.equal(html.includes(`class="s ${k} off"`), !live.includes(k), `chip ${k} with live ${live}`);
    const row = T.rowHtml(full(), groups, s);
    assert.match(row, /XR<\/span>4417/, "the first tower change");
    assert.match(row, /and 1 more/);
    assert.match(row, /13579/);
    assert.match(row, /73 to 90 psi/);
    assert.match(row, /Speaks to rear device 13579/);
    assert.match(row, /1 remote locomotive/);
    assert.match(row, /Southbound/);
    assert.match(row, /≠/);
  }
});

test("16 subsets of recorded sources: each row renders its values or a reason, never a blank", () => {
  for (const rec of SUBSETS) {
    const r = only(rec);
    const s = src(S.ALL); // all live: every group shown
    const { groups } = T.columns(s, [r]);
    const html = T.rowHtml(r, groups, s);
    const cells = cellsOf(html);
    assert.equal(cells.length, 10, `recorded ${rec}`);
    assert.deepEqual(labelsOf(html), ["Locomotives", "Speed", "Length", "Rear device", "Brake air pressure", "Speed from the rear device", "Front device", "Remote locomotives"]);
    for (const [i, c] of cells.entries()) assert.notEqual(c.trim(), "", `cell ${i} of ${rec}`);
    assert.equal(/XR<\/span>4417/.test(html), rec.includes("itc"), `locos with ${rec}`);
    assert.equal(/73 to 90 psi/.test(html), rec.includes("eot"), `brake pipe with ${rec}`);
    assert.equal(/Speaks to rear device 13579/.test(html), rec.includes("hot") && (rec.includes("eot") || rec.includes("hot")), `HOT with ${rec}`);
    assert.equal(/1 remote locomotive/.test(html), rec.includes("dpu"), `DPU with ${rec}`);
    // a missing value with its reason (hover text), from the API's `none`
    if (!rec.includes("dpu") && (rec.includes("itc") || rec.includes("eot") || rec.includes("hot"))) {
      assert.match(html, /fredhub heard no remote locomotives for this train/);
    }
    if (rec.includes("itc") && !rec.includes("eot") && !rec.includes("hot")) assert.match(html, /No rear device matches this train/);
  }
});

test("hidden columns: a down decoder with nothing recorded on the page is left out", () => {
  for (const live of SUBSETS) {
    for (const rec of SUBSETS) {
      const s = src(live);
      const r = only(rec);
      const { groups, hidden } = T.columns(s, [r]);
      for (const k of S.ALL) {
        const recorded = k === "dpu" ? rec.includes("dpu") : k === "hot" ? rec.includes("hot") : rec.includes(k);
        const shown = live.includes(k) || recorded;
        assert.equal(groups.some((g) => g.src === k), shown, `${k}: live ${live}, recorded ${rec}`);
        assert.equal(hidden.includes(k), !shown);
      }
      // the table has exactly the shown groups' columns
      const html = T.tableHtml([r], s, new Map(), NOW, { tech: true });
      const n = 1 + groups.reduce((a, g) => a + g.cols.length, 0);
      assert.equal(cellsOf(html.split("<tbody>")[1]).length, n + 1, "day row + cells"); // the day row's single cell
    }
  }
});

test("active rows follow the live decoders strictly; their record alone does not keep a group", () => {
  const s = src(["itc", "eot"]); // HOT and DPU down
  const r = full();
  const active = new Map([[r.id, "passing"]]);
  const { groups, hidden } = T.columns(s, [r], active);
  assert.deepEqual(groups.map((g) => g.src), ["itc", "eot"]);
  assert.deepEqual(hidden, ["hot", "dpu"]);
  // with a past row that recorded HOT and DPU, the groups come back; the active row's cells stay empty
  const past = { ...full(), id: 8 };
  const c = T.columns(s, [r, past], active);
  assert.deepEqual(c.groups.map((g) => g.src), ["itc", "eot", "hot", "dpu"]);
  const row = T.rowHtml(r, c.groups, s, "passing");
  assert.doesNotMatch(row, /Speaks to rear device 13579/);
  assert.doesNotMatch(row, /1 remote locomotive/);
  assert.match(row, /data-l="Front device"><span class="none">—<\/span>/);
  assert.match(row, />Here now</);
  const pastRow = T.rowHtml(past, c.groups, s);
  assert.match(pastRow, /Speaks to rear device 13579/);
  assert.match(T.rowHtml({ ...r, id: 9 }, c.groups, s, "approaching"), />On the way</);
});

test("possible mark on an EOT joined by presence only; idle, polling and not-at-station rows", () => {
  const s = src(S.ALL);
  const r = full();
  r.eot = { ...r.eot, join: "presence_overlap", confidence: "possible", closest: null };
  const html = T.unitCell(r);
  assert.match(html, /cf possible/);
  assert.match(html, /class="cw">possible</);
  assert.match(html, /but not at its nearest point/);
  assert.doesNotMatch(T.unitCell(full()), /class="cw">possible</);
  const idle = { ...only(["eot"]), class: "idle" };
  assert.match(T.unitCell(idle), /Does not move/);
  const track = full();
  delete track.at_station;
  track.anchor_ms = NOW - 90 * MIN;
  assert.match(T.firstCell(track, null), /First heard/);
  const eotOnly = only(["eot", "hot"]);
  delete eotOnly.at_station;
  eotOnly.eot.closest = { ms: eotOnly.anchor_ms };
  assert.match(T.firstCell(eotOnly, null), /Rear passed/);
  void s;
});

test("the main table has no technical columns", () => {
  const h = T.tableHtml([full()], src(S.ALL), new Map(), NOW);
  assert.deepEqual([...h.matchAll(/<th>([^<]*)<\/th>/g)].map((x) => x[1]), ["Time at the receiver", "Direction", "Locomotives", "Speed", "Length"]);
  assert.doesNotMatch(h, /13579|psi/);
});

test("rows grouped by the station's day, newest first", () => {
  const a = { ...full(), id: 1, anchor_ms: NOW - 30 * MIN };
  const b = { ...full(), id: 2, anchor_ms: NOW - 30 * 60 * MIN };
  const html = T.tableHtml([a, b], src(S.ALL), new Map(), NOW);
  const days = [...html.matchAll(/<tr class="day"><td[^>]*>([^<]*)<\/td>/g)].map((x) => x[1]);
  assert.equal(days.length, 2);
  assert.match(days[0], /^Today/);
  assert.match(days[1], /^Yesterday/);
});

test("filters: route query <-> state <-> API parameters", () => {
  const st = T.stateFromQuery({ range: "3d", class: "train,idle", q: "4417", dir: "south", page: "2" });
  assert.deepEqual(st.classes, ["train", "idle"]);
  assert.equal(T.queryOf(st), "range=3d&class=train%2Cidle&q=4417&dir=south&page=2");
  const p = new URLSearchParams(T.apiParams(st, NOW));
  assert.equal(+p.get("since"), NOW - 72 * 60 * MIN);
  assert.equal(p.get("sort"), "anchor");
  assert.equal(p.get("class"), "train,idle");
  assert.equal(p.get("offset"), String(T.PAGE_SIZE));
  const csv = new URLSearchParams(T.apiParams(st, NOW, { csv: true }));
  assert.equal(csv.get("format"), "csv");
  assert.equal(csv.get("limit"), null);
  // defaults stay out of the route; unknown classes are dropped
  assert.equal(T.queryOf(T.stateFromQuery({})), "");
  assert.deepEqual(T.stateFromQuery({ class: "bogus" }).classes, ["train"]);
  const custom = T.stateFromQuery({ since: String(NOW - 5 * MIN), until: String(NOW) });
  assert.equal(custom.range, "custom");
  const cp = new URLSearchParams(T.apiParams(custom, NOW));
  assert.equal(+cp.get("since"), NOW - 5 * MIN);
  assert.equal(+cp.get("until"), NOW);
  // today: from the station's midnight
  const tp = new URLSearchParams(T.apiParams(T.stateFromQuery({ range: "today" }), NOW));
  assert.equal(new Date(+tp.get("since")).toISOString().slice(11, 19), "00:00:00");
});

test("chips: counts, and a down decoder's chip only when it counted something", () => {
  const st = T.stateFromQuery({});
  const counts = { train: 18, locos_only: 6, polling: 0, idle: 2, dpu_only: 0 };
  const html = T.chipsHtml(st, counts, src(["itc", "eot"]));
  assert.match(html, /Trains <b>18<\/b>/);
  assert.match(html, /Rear devices that do not move <b>2<\/b>/);
  assert.doesNotMatch(html, /Front devices only/);
  assert.doesNotMatch(html, /Remote locomotives only/);
  assert.match(T.chipsHtml(st, counts, src(S.ALL)), /Front devices only <b>0<\/b>/);
  assert.equal(T.footerText({ total: 31, ambiguous: 3 }, 8), "8 of 31 trains. 3 trains have uncertain matches. The train details list them.");
  assert.equal(T.pagerHtml(st, 30), "");
  assert.match(T.pagerHtml({ ...st, page: 2 }, 250), /data-page="3"/);
});
