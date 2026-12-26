import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as E from "../static/js/empty.js";

const NOW = 1_800_000_000_000; // 8:00 AM UTC
const MIN = 60_000;
setZone("UTC");

/** `live`: receivers that report; `old`: receivers that stopped 1 hour ago; the others never reported. */
const src = (live, old = []) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, { live: live.includes(k), last_ms: live.includes(k) ? NOW - MIN : old.includes(k) ? NOW - 60 * MIN : null }])),
}, NOW));
const stats = (o = {}) => ({ totals: { frames: o.eot ?? 5, hot_frames: o.hot ?? 5, dpu_messages: o.dpu ?? 5 }, itc_packets: { total: o.itc ?? 5 } });
const site = (...devices) => ({ wiu: "799900101003", last_ms: NOW, devices });
const sig = (code, aspect) => ({ device: "signal", code, aspect });
const known = [site(sig(3, "clear"), sig(7))];
const line = { line: { line: 1 }, waysides: [] };
const texts = (r) => r.map((x) => x.text);
const ALL = S.ALL;

test("a receiver: no report, stopped, on without messages, on with messages", () => {
  assert.match(E.receiverReason(src([]), "eot", null, NOW).text, /^The rear device receiver \(EOT\) sent no report after fredhub started\.$/);
  assert.match(E.receiverReason(src([], ["eot"]), "eot", null, NOW).text, /sent no report after 7:00 AM\.$/);
  assert.match(E.receiverReason(src([], ["eot"]), "eot", null, NOW + 86_400_000).text, /after Jan 15, 7:00 AM\.$/);
  assert.match(E.receiverReason(src(ALL), "hot", { stats: stats({ hot: 0 }) }, NOW).text, /is on, but fredhub has no messages from it/);
  assert.equal(E.receiverReason(src(ALL), "hot", { stats: stats() }, NOW), null);
});

test("facts that did not load give no reason", () => {
  assert.equal(E.receiverReason(src(ALL), "eot", null, NOW), null);
  assert.equal(E.receiverReason(src(ALL), "itc", { stats: null, waysides: null, line: null }, NOW), null);
  assert.deepEqual(E.trainReasons(src(ALL), null, NOW), []);
  assert.deepEqual(E.trainReasons(src(ALL), { stats: null, waysides: null, line: null, itc: null }, NOW), []);
});

test("damaged messages count only for ITC, and only as possible noise", () => {
  const itc = { channels: [{ rx: { crc_fail: 1200 } }, { rx: null }] };
  assert.match(E.receiverReason(src(ALL), "itc", { stats: stats({ itc: 0 }), itc }, NOW).text, /1,200 damaged messages in 24 hours\. These are possibly only noise\./);
  assert.match(E.receiverReason(src(ALL), "eot", { stats: stats({ eot: 0 }), itc }, NOW).text, /has no messages from it/);
});

test("signal codes: unknown only when no heard code has a name", () => {
  assert.equal(E.codesUnknown([site(sig(4), sig(9))]), true);
  assert.equal(E.codesUnknown(known), false);
  assert.equal(E.codesUnknown([site({ device: "switch", state: "normal" }), site(sig(null))]), false);
  assert.equal(E.codesUnknown([]), false);
  assert.equal(E.codesUnknown(null), false);
});

test("trains: signals without sites, unknown codes, and no rail information", () => {
  const f = (o) => ({ stats: stats(), waysides: known, line, itc: null, ...o });
  assert.deepEqual(E.trainReasons(src(ALL), f(), NOW), []);
  assert.match(texts(E.trainReasons(src(ALL), f({ waysides: [] }), NOW))[0], /no messages from signal sites/);
  // imported sites that were never heard are no signal sites heard
  assert.match(texts(E.trainReasons(src(ALL), f({ waysides: [{ wiu: "1", last_ms: null }] }), NOW))[0], /no messages from signal sites/);
  assert.match(texts(E.trainReasons(src(ALL), f({ waysides: [site(sig(4))] }), NOW))[0], /does not know the meaning of their codes/);
  assert.match(texts(E.trainReasons(src(ALL), f({ line: { line: null, reason: "no_line_data" } }), NOW))[0], /has no rail information for this line/);
});

test("locomotives: the receiver first, then messages without a known locomotive", () => {
  assert.match(E.locoReason(src([]), null, NOW).text, /sent no report/);
  assert.match(E.locoReason(src(ALL), { stats: stats() }, NOW).text, /did not identify a locomotive/);
  assert.equal(E.locoReason(src(ALL), null, NOW), null);
});

test("trains: every receiver with a problem is named, one text when none ever reported", () => {
  assert.deepEqual(texts(E.trainReasons(src([]), null, NOW)), ["No receiver sent a report after fredhub started."]);
  const t = texts(E.trainReasons(src(["eot"], ["hot"]), { stats: stats({ eot: 0 }), waysides: [], line }, NOW));
  assert.equal(t.length, 3);
  assert.match(t[0], /\(EOT\) is on/);
  assert.match(t[1], /\(HOT\) sent no report after 7:00 AM/);
  assert.match(t[2], /\(ITC\) sent no report after fredhub started/);
});

test("the box: reasons as a list with a link, filters before reasons", () => {
  const h = E.emptyHtml("Nothing.", [null, { text: "a < b", link: "" }]);
  assert.match(h, /<p class="muted">Nothing\.<\/p><ul class="empty-why"><li>a &lt; b<\/li><\/ul>/);
  assert.doesNotMatch(E.emptyHtml("Nothing.", [null]), /<ul/);
  assert.match(E.emptyList({ total: 1200, one: "locomotive", none: "x" }), /No locomotive for these filters\. Without filters, the list has 1,200\./);
  // imported, but never heard: the filters and the reason
  assert.match(E.emptyList({ total: 48, one: "signal site", none: "x", reasons: [{ text: "Why." }] }), /the list has 48\..*<li>Why\.<\/li>/);
  assert.match(E.emptyList({ total: 0, one: "locomotive", none: "None heard." }), /None heard\./);
});

test("a new installation: Setup, not a receiver that stopped", () => {
  const cfg = (seen) => S.createStore(S.fromConfig({ now_ms: NOW, sources: Object.fromEntries(S.ALL.map((k) => [k, { live: false, last_ms: null, seen: seen.includes(k) }])) }, NOW));
  const r = E.trainReasons(cfg([]), { stats: stats({ eot: 0, hot: 0, dpu: 0, itc: 0 }) }, NOW);
  assert.deepEqual(texts(r), ["fredhub has no receiver yet."]);
  assert.match(r[0].link, /#\/setup/);
  assert.match(E.receiverReason(cfg(["eot"]), "hot", null, NOW).text, /^The front device receiver \(HOT\) is not set up\.$/);
  assert.match(E.receiverReason(cfg(["eot"]), "eot", null, NOW).text, /sent no report after fredhub started/);
  assert.match(E.startHtml(false), /#\/coverage/);
  assert.doesNotMatch(E.startHtml(false), /Done/);
  assert.match(E.startHtml(true), /Done/);
});
