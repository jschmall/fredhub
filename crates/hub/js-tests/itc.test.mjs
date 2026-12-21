import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as I from "../static/js/itc-model.js";

// A made-up /api/itc/stats answer: two bases (one with a beacon and base timing), a misread
// base ID, three channels (one silent), and fredd-itc's last report.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const H = 60 * MIN;
setZone("UTC");

const src = (live) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : NOW - 3 * H }])),
}, NOW));
const subsets = (list) => list.reduce((a, s) => a.flatMap((x) => [x, [...x, s]]), [[]]);

const B0 = NOW - H;
const series = [0, 1, 2, 3, 4, 5, 6].map((k) => ({
  ms: B0 + k * 10 * MIN,
  by_type: k === 3 ? {} : { "0x05": 100 + k, "0x34": 50, "0x01": 10, "0x02": 2, "0x07": 1 },
  packets: k === 3 ? 0 : 163 + k,
}));
const STATS = {
  now_ms: NOW, hours: 1, since_ms: B0, bucket_ms: 600_000,
  packets: 999, per_min: 14.3, recent_per_min: 16.6, last_ms: NOW - 2 * MIN, locos_now: 4,
  series,
  link_types: [
    { type: 5, hex: "0x05", name: "cntl", packets: 621, share: 0.62, last_ms: NOW - 2 * MIN },
    { type: 0x34, hex: "0x34", name: "wayside", packets: 300, share: 0.3, last_ms: NOW - 3 * MIN },
    { type: 0x0e, hex: "0x0e", name: "0x0e", packets: 1, share: 0.001, last_ms: NOW - 30 * MIN },
  ],
  channels: [
    { freq_hz: 220_712_500, packets: 700, per_min: 10, bases: ["48f001"], last_ms: NOW - 2 * MIN, series: [1, 2, 3, 0, 5, 6, 7],
      rx: { packets: 710, crc_fail: 30, crc_fail_share: 0.0405, floor_dbfs: -61.2, duty: 0.41, gate_opens: 9, reports: 12 } },
    { freq_hz: 220_437_500, packets: 299, per_min: 4.3, bases: ["48f002"], last_ms: NOW - 3 * MIN, series: [0, 0, 1, 0, 2, 0, 1], rx: null },
    { freq_hz: 221_762_500, packets: 0, per_min: 0, bases: [], last_ms: null, series: [0, 0, 0, 0, 0, 0, 0],
      rx: { packets: 0, crc_fail: 2, crc_fail_share: 1, floor_dbfs: -70, duty: 0.01, gate_opens: 1, reports: 12 } },
  ],
  bases: [
    { base_id: "48f001", packets: 600, last_ms: NOW - 2 * MIN, beacons: 12, distance_mi: 1.2,
      types: [{ type: 2, name: "beacon", packets: 12 }, { type: 5, name: "cntl", packets: 580 }, { type: 7, name: "base_timing", packets: 8 }],
      channels: [{ freq_hz: 220_712_500, packets: 600 }],
      beacon: { lat: 45, lon: -120, local_channel: 102, util_raw: 64, channel: 102, first_ms: NOW - 9 * H, last_ms: NOW - 2 * MIN, beacons: 300,
        last: { ms: NOW - 2 * MIN, channel_hz: 220_137_500, fields: { local_channel: { v: 102, c: "confirmed" }, util: { v: 64, c: "probable" } } } },
      base_timing: { ms: NOW - 3 * MIN, channel_hz: 220_712_500, fields: { seq: { v: 7, c: "confirmed" }, offset_ms: { v: 28, c: "probable" } } } },
    { base_id: "48f002", packets: 290, last_ms: NOW - 3 * MIN, beacons: 0, distance_mi: 14.6, types: [{ type: 5, name: "cntl", packets: 290 }],
      channels: [], beacon: null, base_timing: null },
    { base_id: "48abcd", packets: 2, last_ms: NOW - 40 * MIN, beacons: 0, distance_mi: null, types: [{ type: 5, name: "cntl", packets: 2 }],
      channels: [], beacon: null, base_timing: null },
  ],
  receiver: [{ station: "s1", ms: NOW - MIN, packets: 1000, crc_fail: 40, offset_hz: 38.4, offset_beacons: 64, gate_duty: 0.33, channels: [] }],
};

const tileNames = (html) => [...html.matchAll(/data-tile="([^"]+)"/g)].map((m) => m[1]);

test("page sections and tiles while ITC is live", () => {
  const v = I.view(src(["itc"]), STATS);
  const html = I.pageHtml(STATS, v, { now: NOW, range: "1h" });
  for (const sec of ["traffic", "bases", "channels", "types"]) assert.match(html, new RegExp(`data-sec="${sec}"`));
  assert.deepEqual(tileNames(html), ["Messages per minute", "Radio towers heard", "Channels with messages", "Locomotives now", "Frequency error"]);
  assert.doesNotMatch(html, /stale|Last known|no report/);
  assert.match(html, /<b>17<\/b>/); // the last 10 minutes' rate
  assert.match(html, /Damaged: 3\.8%/);
  assert.match(html, /Channels in use: 33% of the time/);
  assert.match(html, /<b>2<\/b><div class="x">1 within 10 miles/); // the misread ID is not a base heard
  assert.match(html, /<b>2 of 3<\/b><div class="x">220\.4375 to 220\.7125 MHz/);
  assert.match(html, /\+38 Hz/);
  assert.match(html, /The frequency correction is good/);
});

test("bases: beacon channel, distance, timing, misread IDs apart", () => {
  const v = I.view(src(["itc"]), STATS);
  const html = I.basesHtml(STATS, v, NOW);
  const rows = [...html.matchAll(/data-base="([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(rows, ["48f001", "48f002"]);
  assert.match(html, /220\.1375/); // channel 102
  assert.match(html, /1\.2 miles/);
  assert.match(html, /15 miles/);
  assert.doesNotMatch(html, /Tower timing/); // opens with the row
  const opened = I.basesHtml(STATS, v, NOW, new Set(["48f001"]));
  assert.match(opened, /Offset 28 ms \(likely\), sequence number 7/);
  assert.match(opened, /aria-expanded="true"/);
  assert.match(html, /1 more tower ID, heard 10 times or less\. It is probably a reception error: 48abcd/);
  assert.match(opened, /Tower ID message \(beacon\), Control \(CNTL\), Tower timing \(base timing\)/);
});

test("channels, link types and the traffic chart", () => {
  const v = I.view(src(["itc"]), STATS);
  const ch = I.channelsHtml(STATS, v);
  assert.equal([...ch.matchAll(/data-ch=/g)].length, 3);
  assert.match(ch, /-61 dBFS/);
  assert.match(ch, /data-l="In use">41%/);
  assert.match(ch, /data-l="Damaged">4%/);
  assert.match(ch, /<polyline/);
  const t = I.typesHtml(STATS, v);
  assert.deepEqual([...t.matchAll(/data-type="(\d+)"/g)].map((m) => +m[1]), [5, 0x34, 0x0e]);
  assert.match(t, /Contents unknown/);
  assert.match(t, /Site ID, switches and signals, meaning of the signal codes \(estimated\)/);
  assert.match(t, /href="#\/raw\/itc\?type=0x05"/);
  const rows = I.trafficModel(STATS.series);
  assert.deepEqual(rows[0], { ms: B0, cntl: 100, wayside: 50, qstat: 10, other: 3, total: 163 });
  assert.equal(rows[3].total, 0);
  const svg = I.trafficSvg(rows, { fmt: (ms) => String(ms) });
  for (const g of I.GROUPS) assert.match(svg, new RegExp(`class="g-${g.key}"`));
  assert.match(I.trafficSvg([]), /No messages/);
});

test("ITC not live: last known values greyed with the time, no 'now' parts", () => {
  const v = I.view(src(["eot", "hot"]), STATS);
  assert.equal(v.itcLive, false);
  const html = I.pageHtml(STATS, v, { now: NOW, range: "1h" });
  assert.match(html, /The train-control receiver \(ITC\) sent no report after .*\. The page shows the last known values in gray\./);
  assert.match(html, /class="tiles stale"/);
  assert.equal([...html.matchAll(/class="scroll stale"/g)].length, 3);
  assert.match(html, /Last known: /);
  assert.deepEqual(tileNames(html), ["Messages per minute", "Radio towers heard", "Channels with messages", "Frequency error"]);
  assert.match(html, /<b>14<\/b>/); // the range's rate, not the last minutes'
  assert.match(html, /Last hour\./);
  assert.match(html, /Last report of the receiver/);
  // nothing heard at all: the banner says so
  const never = S.createStore(S.fromConfig({ now_ms: NOW, sources: {} }, NOW));
  assert.equal(I.notLiveText(I.view(never, { receiver: [] })), "The train-control receiver (ITC) sent no report.");
});

test("hidden groups per source subset: only ITC matters, the receiver needs a report", () => {
  for (const s of subsets(["eot", "hot", "dpu"])) {
    for (const itc of [false, true]) {
      const live = itc ? [...s, "itc"] : s;
      const v = I.view(src(live), STATS);
      const html = I.pageHtml(STATS, v, { now: NOW });
      const ref = I.pageHtml(STATS, I.view(src(itc ? ["itc"] : []), STATS), { now: NOW });
      assert.equal(html, ref, `sources ${live.join(",")}`);
      assert.equal(tileNames(html).includes("Locomotives now"), itc);
      assert.ok(tileNames(html).includes("Frequency error"));
    }
  }
  // no report from fredd-itc and ITC not live: the receiver columns and tile are left out
  const none = { ...STATS, receiver: [] };
  const v = I.view(src([]), none);
  assert.equal(v.receiver, false);
  const html = I.pageHtml(none, v, { now: NOW });
  assert.ok(!tileNames(html).includes("Frequency error"));
  assert.doesNotMatch(I.channelsHtml(none, v), /In use|dBFS/);
  assert.doesNotMatch(html, /Damaged/);
  // live without a report yet: columns there, values "—"
  const v2 = I.view(src(["itc"]), none);
  assert.match(I.channelsHtml(none, v2), /In use/);
});

test("receiver offset outside the comfortable range asks to check FREDD_PPM", () => {
  const s = { ...STATS, receiver: [{ ...STATS.receiver[0], offset_hz: -1210 }] };
  const html = I.tilesHtml(s, I.view(src(["itc"]), s), NOW);
  assert.match(html, /class="tile warn"/);
  assert.match(html, /-1210 Hz|−1210 Hz|-1,210 Hz/);
  assert.match(html, /Adjust the frequency correction \(FREDD_PPM\)/);
  assert.equal(I.channelMhz(102), "220.1375");
  assert.equal(I.rangeOf("x").key, "24h");
});
