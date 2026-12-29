import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as R from "../static/js/raw-model.js";

// Made-up frames, DPU messages and ITC packets (invented units, addresses and IDs).
const NOW = 1_800_000_000_000;
const MIN = 60_000;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - 10_000 : null }])),
}, NOW));
const subsets = (list) => list.reduce((a, s) => a.flatMap((x) => [x, [...x, s]]), [[]]);

test("the throttle lets at most 10 rows a second through and counts the rest", () => {
  const t = R.createThrottle({ rate: 10, burst: 10, queueMax: 50 });
  // a busy channel: 200 packets in the first second
  for (let i = 0; i < 200; i++) t.push(i);
  assert.equal(t.pending(), 50);
  assert.equal(t.skipped(), 150);
  const first = t.take(0);
  assert.deepEqual(first, [150, 151, 152, 153, 154, 155, 156, 157, 158, 159], "the burst, oldest kept first");
  assert.deepEqual(t.take(50), [], "nothing more before the next token");
  // every 250 ms for 10 s: 2-3 rows each time, 10 a second in all
  let shown = 0;
  for (let ms = 250; ms <= 10_000; ms += 250) shown += t.take(ms).length;
  assert.equal(shown, 40, "the 40 left in the queue drain at 10 a second (4 s)");
  assert.equal(t.pending(), 0);
});

test("the throttle holds 10 a second under a steady stream", () => {
  const t = R.createThrottle({ rate: 10, burst: 10, queueMax: 50 });
  let shown = 0;
  // 50 packets a second for 60 s, drawn every 100 ms
  for (let ms = 0; ms < 60_000; ms += 100) {
    for (let i = 0; i < 5; i++) t.push(ms + i);
    const n = t.take(ms).length;
    assert.ok(n <= 10, `at most a burst at ${ms}`);
    shown += n;
  }
  assert.ok(shown <= 10 * 60 + 10, `shown ${shown}`);
  assert.ok(shown >= 10 * 60 - 10, `shown ${shown}`);
  assert.equal(shown + t.skipped() + t.pending(), 3000);
  t.clear();
  assert.equal(t.pending(), 0);
  assert.equal(shown + t.skipped(), 3000, "clear (pause) counts the queued rows as skipped");
  t.resetSkipped();
  assert.equal(t.skipped(), 0);
});

test("type and the other filters come from the query (the ITC page links to #/raw/itc?type=0x05)", () => {
  const st = R.stateFromQuery("itc", { type: "0x05", channel: "220.1375", id: "48FF10", unit: "123", pass: "9" });
  assert.deepEqual(st, { kind: "itc", f: { type: "0x05", channel: "220.1375", id: "48FF10" }, by: null }, "unit and pass are not ITC filters");
  assert.equal(R.stateFromQuery("itc", { type: "5" }).f.type, "0x05");
  assert.equal(R.stateFromQuery("itc", { type: "0X34" }).f.type, "0x34");
  assert.equal(R.stateFromQuery("itc", { type: "Wayside" }).f.type, "wayside");
  assert.deepEqual(R.stateFromQuery("eot", { pass: "1932" }).f, { pass: "1932" });
  assert.deepEqual(R.stateFromQuery("dpu", { train: "12915" }), { kind: "dpu", f: { train: "12915" }, by: null });
  assert.equal(R.stateFromQuery("dpu", { by: "train" }).by, "train");
  assert.equal(R.stateFromQuery("nope", {}).kind, "eot");
  assert.equal(R.hashOf(R.stateFromQuery("itc", { type: "5", channel: "220.1375" })), "#/raw/itc?type=0x05&channel=220.1375");
  assert.equal(R.hashOf(R.stateFromQuery("dpu", { by: "train" })), "#/raw/dpu?by=train");
  assert.equal(R.apiPath(R.stateFromQuery("itc", { type: "0x05" }), 777), "api/raw/itc?type=0x05&before=777&limit=100");
  assert.equal(R.apiPath(R.stateFromQuery("eot", {})), "api/raw/eot?limit=100");
  assert.equal(R.tailQuery(R.stateFromQuery("itc", { type: "wayside", channel: "220.1375", id: "4c21" })), "topics=itc_packet&type=wayside&channel=220.1375");
});

test("live rows: which messages fit a tab and its filters", () => {
  const frame = { id: 5, ts_ms: NOW, unit_addr: 13579, pass_id: 7, msg: { type: "eot", eot: { unit_addr: 13579, pressure_psig: 88 } } };
  const hot = { id: 6, ts_ms: NOW, unit_addr: 13579, pass_id: 7, msg: { type: "hot", hot: { unit_addr: 13579, command: "status_request" } } };
  assert.equal(R.liveRow("eot", frame), frame);
  assert.equal(R.liveRow("eot", hot), null);
  assert.equal(R.liveRow("hot", hot), hot);
  const st = (k, q) => R.stateFromQuery(k, q);
  assert.ok(R.matches(st("eot", { unit: "13579" }), frame));
  assert.ok(!R.matches(st("eot", { unit: "24680" }), frame));
  assert.ok(!R.matches(st("eot", { pass: "8" }), frame));
  assert.ok(!R.matches(st("eot", { until: String(NOW - MIN) }), frame), "a range that has ended takes nothing new");
  const dpu = R.liveRow("dpu", { kind: "dpu", ts_ms: NOW, msg: { freq_hz: 457_925_000, dpu: { addr: "0A01", role: "lead", kind: "poll", train_key: "k1" } } });
  assert.deepEqual([dpu.addr, dpu.role, dpu.freq_hz], ["0A01", "lead", 457_925_000]);
  assert.ok(R.matches(st("dpu", { addr: "0a01", channel: "457.925" }), dpu));
  assert.ok(!R.matches(st("dpu", { channel: "452.925" }), dpu));
  assert.ok(R.matches(st("dpu", { train: "3" }), dpu, { trainKey: "457925000:k1" }));
  assert.ok(!R.matches(st("dpu", { train: "3" }), dpu, { trainKey: "452925000:k1" }));
  const pk = R.liveRow("itc", { kind: "itc_packet", ts_ms: NOW, msg: { id: 9, link_type: 5, channel_hz: 220_137_500, payload: "48ff10aa" } });
  assert.equal(pk.id, 9);
  assert.ok(R.matches(st("itc", { id: "48FF10" }), pk));
  assert.ok(!R.matches(st("itc", { id: "49ff00" }), pk));
  assert.equal(R.channelHz("102"), 220_137_500);
  assert.equal(R.channelHz("220.1375"), 220_137_500);
});

test("tabs follow the group rule for each of the 16 live subsets", () => {
  for (const live of subsets(S.ALL)) {
    const s = src(live);
    // nothing stored: only the live sources' tabs
    const bare = R.tabsShown(s, {}).map((t) => t.kind);
    assert.deepEqual(bare, R.TABS.filter((t) => t.src && live.includes(t.src)).map((t) => t.kind), `live ${live}`);
    // stored rows keep a tab of a decoder that is down; probes with probe frames
    const all = R.tabsShown(s, { eot: 1, hot: 1, dpu: 1, itc: 1, probe: 1 }).map((t) => t.kind);
    assert.deepEqual(all, ["eot", "hot", "dpu", "itc", "probe"], `live ${live}`);
    // the tab in the route is shown even with nothing
    assert.ok(R.tabsShown(s, {}, { current: "itc" }).some((t) => t.kind === "itc"));
    // the tail only for a live decoder
    for (const t of R.TABS.filter((x) => x.src)) {
      assert.equal(R.tailOffered(R.stateFromQuery(t.kind, {}), s), live.includes(t.src), `${live}: tail ${t.kind}`);
    }
    assert.equal(R.tailOffered(R.stateFromQuery("probe", {}), s), live.includes("eot") || live.includes("hot"));
    // a note on the tab of a receiver that does not report
    for (const k of S.ALL) {
      const html = R.tabsHtml(R.tabsShown(s, { eot: 1, hot: 1, dpu: 1, itc: 1 }), R.stateFromQuery(k, {}), s);
      assert.equal(html.includes("This receiver does not report now"), !live.includes(k), `${live}: note ${k}`);
    }
  }
  assert.ok(R.tabsShown(src([]), {}, { probing: true }).some((t) => t.kind === "probe"));
});

test("EOT frames fold into bursts; a row opens to its frames", () => {
  const f = (id, unit, ts) => ({ id, ts_ms: ts, unit_addr: unit, pass_id: 1, msg: { type: "eot", eot: { pressure_psig: 90, motion: true }, level_dbfs: -20, raw: "abc" } });
  const frames = [f(10, 1, NOW), f(9, 1, NOW - 1000), f(8, 1, NOW - 2000), f(7, 2, NOW - 2500), f(6, 1, NOW - 60_000)];
  const b = R.bursts(frames);
  assert.deepEqual(b.map((x) => x.frames.length), [3, 1, 1], "another unit or a gap starts a burst");
  const closed = R.eotRowsHtml(frames);
  assert.equal((closed.match(/class="row burst/g) || []).length, 3);
  assert.doesNotMatch(closed, /row sub/);
  const open = R.eotRowsHtml(frames, { open: new Set([b[0].key]) });
  assert.equal((open.match(/row sub/g) || []).length, 3);
  assert.match(open, /3 messages/);
});

test("ITC rows: summary per link type, the payload with its IDs in bold", () => {
  const cntl = { id: 1, ts_ms: NOW, channel_hz: 220_412_500, mode: "FR", link_type: 5, link_type_name: "cntl", len: 18, payload: "48ff1049ff07",
    fields: { kind: "cntl", radios: { v: [{ id: "48ff10", kind: "base", offset: 0 }, { id: "49ff07", kind: "locomotive", railroad: "up", offset: 3 }], c: "confirmed" } }, rs: [0, 2], rs_corrected: 2 };
  assert.match(R.itcSummary(cntl), /48ff10.*names.*49ff07/);
  assert.equal(R.payloadHex(cntl), "<b>48</b> <b>ff</b> <b>10</b> <b>49</b> <b>ff</b> <b>07</b>");
  const ws = { ...cntl, link_type: 0x34, link_type_name: "wayside", fields: { kind: "wayside", address: { v: "780299901203", c: "confirmed" },
    devices: { v: [{ device: "signal", code: 1, reading: { v: "clear", c: "inferred" } }, { device: "switch", bits: 1, state: { v: "normal", c: "confirmed" } }], c: "confirmed" } } };
  const w = R.itcSummary(ws);
  assert.match(w, /780299901203/);
  assert.match(w, /asp clear/);
  assert.match(w, /Main route/);
  const uni = { ...cntl, link_type: 0x70, fields: { kind: "unicast", src: { v: "49ff12", c: "probable" }, dst: { v: "48ff12", c: "probable" }, loco: { v: { railroad: "xr", number: "4417" }, c: "confirmed" } } };
  assert.match(R.itcSummary(uni), /49ff12 → 48ff12.*XR<\/span>4417/);
  assert.match(R.itcSummary({ ...cntl, link_type: 0x4b, fields: { kind: "raw" } }), /Contents unknown, 18 bytes/);
  const row = R.itcRowHtml(cntl, { open: true });
  assert.match(row, /class="detail"/);
  assert.match(row, /Repaired bytes<\/dt><dd>2 \(0, 2\)/);
  assert.doesNotMatch(R.itcRowHtml(cntl), /class="detail"/);
  assert.match(R.itcRowHtml(cntl), /220\.4125/);
});

test("signal reports: the name of the type does not say a rate, the Rate column does", () => {
  for (const link_type of [0x33, 0x34]) for (const mode of ["HR", "FR"]) {
    const row = R.itcRowHtml({ id: 1, ts_ms: NOW, channel_hz: 220_412_500, mode, link_type, fields: {} });
    assert.match(row, new RegExp(`data-l="Rate">${mode}<`));
    assert.match(row, /data-l="Type"><b>Signal report<\/b>/);
    assert.ok(row.includes(`0x${link_type.toString(16)}`));
  }
});

test("front device rows: the codes and the parity open with the row", () => {
  const f = { id: 6, ts_ms: NOW, unit_addr: 13579, pass_id: 7, msg: { raw: "2ac1", hot: { command: "emergency", command_code: 170, header: 3, parity_ok: false } } };
  const closed = R.hotRowHtml(f);
  assert.match(closed, /class="bad">Emergency brake command/);
  assert.doesNotMatch(closed, /Parity|0xaa/);
  const open = R.rowsHtml("hot", [f], { open: new Set(["6"]) });
  assert.match(open, /Command code<\/dt><dd class="mono">0xaa/);
  assert.match(open, /Parity<\/dt><dd class="warn">Incorrect/);
});

test("front device rows: a probable repeat is marked, never stated as a fact", () => {
  const f = { id: 9, ts_ms: NOW, unit_addr: 13579, pass_id: 7, msg: { hot: { command: "status_request", command_code: 85 } } };
  assert.doesNotMatch(R.hotRowHtml(f, { open: true }), /repeat/i);
  const r = { ...f, probable_repeat_of: 8 };
  assert.match(R.hotRowHtml(r), /Status request <span class="tag possible"[^>]*>probably a repeat<\/span>/);
  assert.match(R.hotRowHtml(r, { open: true }), /<dt>Repeat<\/dt><dd>Probably\./);
});

test("times show milliseconds before AM or PM", () => {
  assert.match(R.itcRowHtml({ id: 1, ts_ms: NOW + 45, link_type: 5, fields: {} }), /8:00:00<span class="faint">\.045<\/span> AM/);
});

test("DPU and probe rows, and the DPU trains list", () => {
  const r = { id: 3, ts_ms: NOW, addr: "0B02", role: "remote", kind: "status", freq_hz: 452_925_000,
    msg: { dpu: { status: { throttle: "N4", mode: "power", brake_pipe_psi: 89.5, equalizing_psi: 90, brake_cylinder_psi: 0, main_reservoir_psi: 140 } } } };
  const h = R.dpuRowHtml(r);
  assert.match(h, /Remote <span class="mono"[^>]*>0B02/);
  assert.match(h, /Power level 4 of 8\. Locomotive state: power\. Brake air 89\.5, brake setting 90, locomotive brake 0, air tank 140 psi\./);
  const t = R.dpuTrainsHtml([{ id: 12, end_ms: NOW, freq_hz: 457_925_000, units: [{ role: "lead", addr: "0A01", messages: 30 }, { role: "remote", addr: "0B02", messages: 28 }] }]);
  assert.match(t, /href="#\/dpu\/12">Train/);
  assert.match(t, /href="#\/raw\/dpu\?train=12">Messages/);
  assert.match(t, /30 \/ 28/);
  assert.match(R.probeRowHtml({ ts_ms: NOW, freq_hz: 457_950_000, probe_as: "hot", inverted: true, hot: { unit_addr: 5, command: "status_request" } }), /HOT \(inverted\).*Status request/);
});
