import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";

const NOW = 1_800_000_000_000;
const MIN = 60_000;
const cfg = (live, extra = {}) => ({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(["eot", "hot", "dpu", "itc"].map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : NOW - 20 * MIN, since_ms: NOW - 60 * MIN }])),
  dpu_bands: { 457: { live: true, last_ms: NOW - MIN } }, ...extra,
});

test("full view only while ITC, EOT and HOT are all live", () => {
  assert.equal(S.fromConfig(cfg(["eot", "hot", "itc"]), NOW).mode, "full");
  assert.equal(S.fromConfig(cfg(["eot", "hot", "itc", "dpu"]), NOW).mode, "full");
  for (const off of ["eot", "hot", "itc"]) {
    const s = S.fromConfig(cfg(["eot", "hot", "itc", "dpu"].filter((k) => k !== off)), NOW);
    assert.equal(s.mode, "table", off);
    assert.deepEqual(S.down(s), [off]);
  }
  assert.equal(S.fromConfig({}, NOW).mode, "table"); // nothing known yet
});

test("the hide rule: live fields strictly, past records as recorded", () => {
  const s = S.fromConfig(cfg(["eot", "itc"]), NOW);
  assert.equal(S.visible(s, ["itc"]), true);
  assert.equal(S.visible(s, ["itc", "eot"]), true);
  assert.equal(S.visible(s, ["hot"]), false);
  assert.equal(S.visible(s, ["itc", "hot"]), false);
  assert.equal(S.visible(s, "hot", { past: true }), true);
  assert.equal(S.chipLive(s, "hot"), false); // drawn dashed
  const st = S.createStore(s);
  assert.equal(st.isLive("eot"), true);
  assert.equal(st.fullView(), false);
  assert.equal(st.visible(["hot"]), false);
  assert.equal(st.band("457").live, true);
  assert.equal(st.band("452").live, false);
});

test("a decoder goes silent after the live window, not at once", () => {
  let s = S.fromConfig(cfg(["eot", "hot", "itc"]), NOW);
  s = S.tick(s, NOW + 3 * MIN); // last stats 4 min old: still live
  assert.equal(s.mode, "full");
  s = S.tick(s, NOW + 4 * MIN + 1);
  assert.equal(s.mode, "table");
  assert.equal(s.src.hot.since_ms, NOW - MIN + 5 * MIN); // when its stats grew too old
  assert.match(S.bannerText(s, (ms) => String(ms)), /^The map and the track diagram of Live are off\. The rear device receiver \(EOT\) sent no report after \d+\. The front device receiver \(HOT\) .* They come back automatically\.$/);
  // ITC live: the line diagram stays, only the map goes
  const s2 = S.fromConfig({ now_ms: 1000, source_live_ms: 300000, sources: { itc: { live: true, last_ms: 900 }, eot: { live: true, last_ms: 900 } } }, 1000);
  assert.match(S.bannerText(s2), /^The map of Live is off\. The front device receiver \(HOT\) sent no report after fredhub started\. The map comes back automatically\.$/);
  assert.equal(S.statusText(s), "4 receivers do not report");
});

test("decoder events bring a source back (and keep the browser's clock out of it)", () => {
  const skewed = Date.now(); // the browser's clock, far from the hub's NOW
  let s = S.fromConfig(cfg(["eot", "itc"]), skewed);
  assert.equal(s.mode, "table");
  s = S.applyDecoder(s, { received_ms: NOW + 1000, stats: { channel: "hot" } }, skewed + 1000);
  assert.equal(s.mode, "full");
  assert.equal(s.src.hot.since_ms, NOW + 1000);
  assert.equal(S.bannerText(s), null);
  assert.equal(S.statusText(S.fromConfig(cfg(S.ALL), NOW)), "All receivers are on");
});

test("disabled decoders and probes do not count; DPU per band", () => {
  let s = S.fromConfig(cfg(["eot"]), NOW);
  s = S.applyDecoder(s, { received_ms: NOW, stats: { channel: "itc", enabled: false } }, NOW);
  assert.equal(S.isLive(s, "itc"), false);
  s = S.applyDecoder(s, { received_ms: NOW, stats: { channel: "probe-457950000" } }, NOW);
  assert.equal(S.isLive(s, "hot"), false);
  s = S.applyDecoder(s, { received_ms: NOW, stats: { channel: "dpu-452950000" } }, NOW);
  assert.equal(S.isLive(s, "dpu"), true);
  assert.equal(s.bands["452"].live, true);
  assert.equal(S.sourceOf("dpu-457925000"), "dpu");
  assert.equal(S.dpuBand("dpu-457925000"), "457");
  assert.equal(S.sourceOf("probe-1"), null);
});

test("a hub before 0.12.0 (no now_ms, since_ms, dpu_bands) still works", () => {
  const old = { source_live_ms: 300000, sources: { eot: { live: true, last_ms: Date.now() - MIN }, hot: { live: true, last_ms: Date.now() - MIN }, itc: { live: true, last_ms: Date.now() - MIN }, dpu: { live: false, last_ms: null } } };
  const s = S.fromConfig(old);
  assert.equal(s.mode, "full");
  assert.deepEqual(s.bands, {});
  assert.equal(S.bannerText(S.fromConfig({ sources: {} })),
    "The map and the track diagram of Live are off. The rear device receiver (EOT), the front device receiver (HOT) and the train-control receiver (ITC) sent no report after fredhub started. They come back automatically.");
});

test("a receiver that was never set up gives no warning", () => {
  const never = (live, seen) => S.fromConfig({ now_ms: NOW, source_live_ms: 5 * MIN,
    sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW : null, seen: seen.includes(k) }])) }, NOW);
  const fresh = never([], []);
  assert.equal(S.noneSeen(fresh), true);
  assert.equal(S.statusText(fresh), "No receiver yet");
  assert.equal(S.bannerText(fresh), null);
  assert.match(S.statusTip(fresh), /not set up/);
  // one receiver only
  const one = never(["eot"], ["eot"]);
  assert.equal(S.statusText(one), "All receivers are on");
  assert.equal(S.bannerText(one), null);
  assert.equal(one.mode, "table");
  assert.equal(S.whyOff(one, ["hot"]), "This receiver is not set up.");
  assert.equal(S.whyOff(one, ["hot", "itc"]), "These receivers are not set up.");
  // a restart of the hub: no report yet, but it has stored messages
  const back = never([], ["eot"]);
  assert.equal(S.statusText(back), "1 receiver does not report");
  assert.match(S.bannerText(back), /^The map and the track diagram of Live are off\. The rear device receiver \(EOT\) sent no report after fredhub started\./);
  assert.equal(S.whyOff(back, ["eot"]), "This receiver does not report.");
  // the first report ends it
  const on = S.applyDecoder(fresh, { received_ms: NOW, stats: { channel: "hot" } }, NOW);
  assert.equal(S.noneSeen(on), false);
  assert.equal(S.statusText(on), "All receivers are on");
  // it works, then it stops: a warning again
  assert.equal(S.statusText(S.tick(on, NOW + 6 * MIN)), "1 receiver does not report");
});
