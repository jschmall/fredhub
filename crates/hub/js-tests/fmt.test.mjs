import { test } from "node:test";
import assert from "node:assert/strict";
import * as f from "../static/js/fmt.js";

const T = Date.UTC(2026, 11, 18, 22, 32, 7); // 14:32:07 PST
const SUMMER = Date.UTC(2026, 6, 4, 19, 5, 0); // 12:05:00 PDT

test("times in the station's zone, with the zone name", () => {
  assert.equal(f.setZone("America/Los_Angeles"), "America/Los_Angeles");
  assert.equal(f.fmtTime(T), "14:32:07");
  assert.equal(f.fmtTime(T, { seconds: false }), "14:32");
  assert.equal(f.zoneName(T), "PST");
  assert.equal(f.zoneName(SUMMER), "PDT");
  assert.equal(f.fmtClock(T), "14:32:07 PST");
  assert.equal(f.fmtDateTime(T), "Dec 18, 14:32:07");
  // 23:30 PST on the 18th is the 19th in UTC: grouped by the station's day
  assert.equal(f.dayKey(Date.UTC(2026, 11, 19, 7, 30)), "2026-12-18");
  assert.equal(f.fmtTime(Date.UTC(2026, 11, 19, 0, 0, 0)), "16:00:00"); // h23, never "24:00"
  assert.equal(f.fmtTime(null), "—");
  f.setZone("UTC");
  assert.equal(f.fmtTime(T), "22:32:07");
  assert.equal(f.zoneName(T), "UTC");
});

test("an unknown or empty zone falls back to the browser's", () => {
  assert.equal(f.setZone("Not/AZone"), undefined);
  assert.equal(f.setZone(""), undefined);
  assert.match(f.fmtTime(T), /^\d\d:\d\d:\d\d$/);
});

test("speed units: the first large, the others small, with ± error", () => {
  f.setSpeedUnits(["mph", "kmh"]);
  assert.equal(f.fmtSpeed(20), '45 mph <span class="u2">72 km/h</span>');
  assert.equal(f.fmtSpeed(20, { err_mps: 2 }), '45 <span class="err">±4</span> mph <span class="u2">72 km/h</span>');
  assert.equal(f.fmtMph(53.8, 3.7), '54 <span class="err">±4</span> mph <span class="u2">87 km/h</span>');
  f.setSpeedUnits(["kmh"]);
  assert.equal(f.fmtSpeed(20), "72 km/h");
  f.setSpeedUnits(["knots"]); // not known: the default
  assert.equal(f.fmtSpeed(1, { units: ["ms"] }), "1 m/s");
  assert.equal(f.fmtSpeed(null), '<span class="none">—</span>');
  f.setSpeedUnits(["mph", "kmh"]);
});

test("± error and numbers", () => {
  assert.equal(f.fmtErr("1.9", 0.34, "mi", 1), '1.9 <span class="err">±0.3</span> mi');
  assert.equal(f.fmtErr("47", null, "mph"), "47 mph");
  assert.equal(f.num(-79.30000305, 3), "-79.3");
  assert.equal(f.num(null), "—");
  assert.equal(f.num("x"), "—");
});

test("confidence marks: shape and text style, never colour alone", () => {
  assert.equal(f.fmtValue("13579", { confidence: "confirmed", source: "eot" }), '<span class="cf confirmed" title="confirmed · EOT">13579</span>');
  const p = f.fmtValue("XR 4402", { confidence: "probable", source: "itc", method: "handover" });
  assert.match(p, /class="cf probable"/);
  assert.match(p, /title="probable · ITC · handover"/);
  assert.match(f.fmtValue("11223", { confidence: "possible" }), /class="cf possible"/);
  assert.match(f.fmtValue("restricting", { confidence: "inferred" }), /class="cf inferred"/);
  assert.match(f.fmtValue("code 22", { confidence: "unknown" }), /class="cf unknown"/);
  assert.equal(f.fmtValue("x", { confidence: "made-up" }), '<span class="cf" title="made-up">x</span>');
  assert.equal(f.fmtValue("<b>", {}), '<span class="cf"><b></span>'); // html is the caller's, already escaped
  assert.equal(f.CONF_MARK.probable, "◐");
  assert.equal(f.CONF_MARK.possible, "○");
  assert.equal(f.CONF_MARK.inferred, "◇");
  assert.match(f.confTip({ source: "itc+eot" }), /ITC \+ EOT/);
});

test("the ≠ disagree badge", () => {
  assert.equal(f.disagreeBadge("61"), '<span class="dis" title="the sources disagree">≠ 61</span>');
  assert.equal(f.disagreeBadge(), '<span class="dis" title="the sources disagree">≠</span>');
  const v = f.fmtValue("47", { confidence: "estimated" }, { disagree: "61" });
  assert.ok(v.endsWith('<span class="dis" title="the sources disagree">≠ 61</span>'));
  assert.ok(f.fmtValue("south", {}, { disagree: true }).endsWith("≠</span>"));
});

test('"—" with a reason', () => {
  assert.equal(f.noneMark(), '<span class="none">—</span>');
  assert.equal(f.noneMark("no_clear_pass"), '<span class="none" title="no clear pass: slow, stopped or closest approach not heard" tabindex="0">—</span>');
  assert.match(f.noneMark("some_new_reason"), /title="some new reason"/);
});

test("source chips, dashed when not live", () => {
  assert.equal(f.srcChip("eot"), '<span class="s eot">EOT</span>');
  assert.equal(f.srcChip("HOT", false), '<span class="s hot off" title="HOT not live now">HOT</span>');
});

test("escaping, durations, ago", () => {
  assert.equal(f.esc(`<a href="x">'&`), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;");
  assert.equal(f.dur(65_000), "1m 5s");
  assert.equal(f.dur(3 * 3600_000 + 60_000), "3h 1m");
  assert.equal(f.ago(T - 30_000, T), "just now");
  assert.equal(f.ago(T - 5 * 60_000, T), "5 min ago");
  assert.equal(f.ago(T - 3 * 86400_000, T), "3 d ago");
});

test("texts that name the station use FREDHUB_STATION_LABEL", async () => {
  const F = await import("../static/js/fmt.js");
  assert.equal(F.withStation("Head at station"), "Head at station");
  F.setStationLabel("Example Hill");
  assert.equal(F.withStation("Head at station"), "Head at Example Hill");
  assert.equal(F.withStation("near the station"), "near Example Hill");
  assert.match(F.noneMark("not_at_station"), /did not pass Example Hill/);
  F.setStationLabel("my-station");
  assert.equal(F.withStation("Handover near the station"), "Handover near my-station");
  assert.equal(F.withStation("At station"), "At my-station");
  F.setStationLabel("");
  assert.equal(F.stationName(), "station");
  assert.equal(F.withStation("near the station"), "near the station");
});
