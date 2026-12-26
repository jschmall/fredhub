import { test } from "node:test";
import assert from "node:assert/strict";
import * as f from "../static/js/fmt.js";

const T = Date.UTC(2026, 11, 18, 22, 32, 7); // 14:32:07 PST
const SUMMER = Date.UTC(2026, 6, 4, 19, 5, 0); // 12:05:00 PDT

test("times in the station's zone, with the zone name", () => {
  assert.equal(f.setZone("America/Los_Angeles"), "America/Los_Angeles");
  assert.equal(f.fmtTime(T), "2:32:07 PM");
  assert.equal(f.fmtTime(T, { seconds: false }), "2:32 PM");
  assert.equal(f.zoneName(T), "PST");
  assert.equal(f.zoneName(SUMMER), "PDT");
  assert.equal(f.fmtClock(T), "2:32 PM PST");
  assert.equal(f.fmtDateTime(T), "Dec 18, 2:32:07 PM");
  // 23:30 PST on the 18th is the 19th in UTC: grouped by the station's day
  assert.equal(f.dayKey(Date.UTC(2026, 11, 19, 7, 30)), "2026-12-18");
  assert.equal(f.fmtTime(Date.UTC(2026, 11, 19, 0, 0, 0)), "4:00:00 PM");
  assert.equal(f.fmtHm(Date.UTC(2026, 11, 18, 8, 5)), "12:05 AM"); // never "0:05"
  assert.equal(f.fmtTime(null), "—");
  f.setZone("UTC");
  assert.equal(f.fmtTime(T), "10:32:07 PM");
  assert.equal(f.zoneName(T), "UTC");
});

test("an unknown or empty zone falls back to the browser's", () => {
  assert.equal(f.setZone("Not/AZone"), undefined);
  assert.equal(f.setZone(""), undefined);
  assert.match(f.fmtTime(T), /^\d\d?:\d\d:\d\d [AP]M$/);
});

test("speed units: the first large, the others small, with ± error", () => {
  f.setSpeedUnits(["mph", "kmh"]);
  assert.equal(f.fmtSpeed(20), '45 mph <span class="u2">72 km/h</span>');
  assert.equal(f.fmtSpeed(20, { err_mps: 2 }), '45 mph <span class="err">(±4)</span> <span class="u2">72 km/h</span>');
  assert.equal(f.fmtMph(53.8, 3.7), '54 mph <span class="err">(±4)</span> <span class="u2">87 km/h</span>');
  f.setSpeedUnits(["kmh"]);
  assert.equal(f.fmtSpeed(20), "72 km/h");
  f.setSpeedUnits(["knots"]); // not known: the default
  assert.equal(f.fmtSpeed(1, { units: ["ms"] }), "1 m/s");
  assert.equal(f.fmtSpeed(null), '<span class="none" aria-label="No data">—</span>');
  f.setSpeedUnits(["mph", "kmh"]);
});

test("± error and numbers", () => {
  assert.equal(f.fmtErr("1.9", 0.34, "mi", 1), '1.9 mi <span class="err">(±0.3)</span>');
  assert.equal(f.fmtErr("47", null, "mph"), "47 mph");
  assert.equal(f.num(-79.30000305, 3), "-79.3");
  assert.equal(f.num(null), "—");
  assert.equal(f.num("x"), "—");
});

test("confidence: a word after the value, never color alone; the source is in the text box", () => {
  assert.equal(f.fmtValue("13579", { confidence: "confirmed", source: "eot" }), '<span class="cf confirmed" data-tip="Certain. From: Rear devices (EOT)." tabindex="0" role="button">13579</span>');
  const p = f.fmtValue("XR 4402", { confidence: "probable", source: "itc", method: "handover" });
  assert.match(p, /class="cf probable"/);
  assert.match(p, /data-tip="Likely\. From: Train-control radio \(ITC\), tower change\." data-word="likely"/);
  assert.match(p, /XR 4402 <span class="cw">likely<\/span>/);
  assert.match(f.fmtValue("11223", { confidence: "possible" }), /class="cf possible".*<span class="cw">possible<\/span>/);
  assert.doesNotMatch(f.fmtValue("47", { confidence: "estimated" }), /class="cw"/);
  assert.match(f.fmtValue("code 22", { confidence: "unknown" }), /class="cf unknown"/);
  assert.equal(f.fmtValue("<b>", {}), '<span class="cf"><b></span>'); // html is the caller's, already escaped
  assert.doesNotMatch(f.fmtValue("x", { confidence: "probable" }, { quiet: true }), /data-tip/);
  assert.match(f.confTip({ source: "itc+eot" }), /Train-control radio \(ITC\) and Rear devices \(EOT\)/);
});

test("the ≠ badge says that two methods disagree", () => {
  assert.match(f.disagreeBadge("61"), /class="dis" data-tip="Two methods disagree\. The other result is 61\." .*>≠ 61<\/span>$/);
  assert.match(f.disagreeBadge(), /data-tip="Two methods disagree\."/);
  assert.ok(f.fmtValue("47", { confidence: "estimated" }, { disagree: "61" }).endsWith("≠ 61</span>"));
  assert.ok(f.fmtValue("south", {}, { disagree: true }).endsWith("≠</span>"));
});

test('"No data" with a reason, "—" without one', () => {
  assert.equal(f.noneMark(), '<span class="none" aria-label="No data">—</span>');
  assert.match(f.noneMark("no_eot_presence_fits"), /class="none" data-tip="No rear device matches this train\." data-word="no-data" .*>No data</);
  assert.match(f.noneMark("some_new_reason"), /data-tip="Some new reason\."/);
});

test("source chips, dashed when not live, with the plain name in the text box", () => {
  assert.match(f.srcChip("eot"), /^<span class="s eot" data-tip="Rear devices \(EOT\)" .*>EOT<\/span>$/);
  assert.match(f.srcChip("HOT", false), /class="s hot off" data-tip="Front devices \(HOT\): the receiver does not report now"/);
});

test("lengths: about, less than, or not reliable", () => {
  assert.equal(f.lengthPhrase(1.62, 0.3), 'about 1.6 miles <span class="err">(±0.3)</span>');
  assert.equal(f.lengthPhrase(1, null), "about 1 mile");
  assert.equal(f.lengthPhrase(1.4, 1), "less than 2.4 miles"); // the error is half of the value or more
  assert.equal(f.lengthPhrase(0.02, 0.02), "less than 0.1 miles"); // never "less than 0 miles"
  assert.equal(f.lengthPhrase(4.1, 0.2), null); // longer than a real train
  assert.equal(f.lengthPhrase(null), null);
});

test("a text box escapes its text; a link keeps its own role", () => {
  assert.equal(f.tip('a "b"', { word: "speed" }), ' data-tip="a &quot;b&quot;" data-word="speed" tabindex="0" role="button"');
  assert.equal(f.tip("a", { word: "not-a-word", link: true }), ' data-tip="a"');
  assert.equal(f.tip(""), "");
});

test("escaping, durations, ago", () => {
  assert.equal(f.esc(`<a href="x">'&`), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;");
  assert.equal(f.dur(65_000), "1 minute");
  assert.equal(f.durShort(97 * 60_000), "1 h 37 min");
  assert.equal(f.dur(3 * 3600_000 + 60_000), "3 hours 1 minute");
  assert.equal(f.ago(T - 30_000, T), "Less than 1 minute ago");
  assert.equal(f.ago(T - 5 * 60_000, T), "5 minutes ago");
  assert.equal(f.ago(T - 3 * 86400_000, T), "3 days ago");
});

test("texts that name the station use FREDHUB_STATION_LABEL", async () => {
  const F = await import("../static/js/fmt.js");
  assert.equal(F.withStation("Front at station"), "Front at the receiver");
  F.setStationLabel("Example Hill");
  assert.equal(F.withStation("Front at station"), "Front at Example Hill");
  assert.equal(F.withStation("near the station"), "near Example Hill");
  assert.match(F.noneMark("not_at_station"), /shows this train at Example Hill\./);
  F.setStationLabel("my-station");
  assert.equal(F.withStation("Tower change near the station"), "Tower change near my-station");
  assert.equal(F.withStation("At station"), "At my-station");
  F.setStationLabel("");
  assert.equal(F.stationName(), "the receiver");
  assert.equal(F.withStation("near the station"), "near the receiver");
});
