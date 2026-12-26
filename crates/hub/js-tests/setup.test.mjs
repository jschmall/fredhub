import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import * as S from "../static/js/setup-model.js";
import * as F from "../static/js/fmt.js";

const one = (value, source = "default") => ({ value, source, fixed: source === "env" });
const settings = (over = {}) => ({
  position: one(null), station_label: one(""), timezone: one(""), map: one("on"), speed_units: one(["mph", "kmh"]), ...over,
});
const change = (s, over) => S.changesOf({ ...S.formOf(s), ...over }, s);
const NOW = 1_800_000_000_000;

test("only the changed settings go to the hub", () => {
  const s = settings({ position: one({ lat: 45.5, lon: -100.25 }, "saved"), map: one("off", "saved") });
  assert.equal(S.formOf(s).position, "45.5, -100.25");
  assert.ok(change(s, {}).error);
  assert.deepEqual(change(s, { station_label: " Hilltop " }).body, { station_label: "Hilltop" });
  // a new position does not touch the map that is off
  assert.deepEqual(change(s, { position: "46, -101" }).body, { position: { lat: 46, lon: -101 } });
  assert.deepEqual(change(s, { position: " ", speed_units: "kmh" }).body, { position: null, speed_units: ["kmh"] });
  assert.deepEqual(change(settings({ timezone: one("America/Denver", "saved") }), { timezone: "" }).body, { timezone: null });
});

test("a position needs a decision about the map", () => {
  const s = settings();
  assert.equal(S.formOf(s).map, "");
  assert.equal(change(s, { position: "40, -100" }).field, "map");
  assert.deepEqual(change(s, { position: "40, -100", map: "on" }).body, { position: { lat: 40, lon: -100 }, map: "on" });
  assert.deepEqual(change(s, { station_label: "Hilltop" }).body, { station_label: "Hilltop" });
  // set in the compose file: decided there, and never in the request
  assert.deepEqual(change(settings({ map: one("off", "env") }), { position: "40, -100", map: "on" }).body, { position: { lat: 40, lon: -100 } });
});

test("bad values stay on the page, with the field", () => {
  for (const [k, v] of [["position", "Hilltop"], ["position", "95, 0"], ["timezone", "Moon/Base"], ["station_label", "x".repeat(61)]]) {
    const r = change(settings({ map: one("on", "saved") }), { [k]: v });
    assert.ok(r.error && r.field === k && !r.body, `${k} ${v}`);
  }
  assert.ok(change(settings({ map: one("on", "saved") }), { position: "-33.9, 151.2" }).body); // not only North America
  assert.match(S.refusal(401), /code is not correct/);
  assert.match(S.refusal(409), /compose file/);
});

test("the form: fixed settings are disabled, and values are escaped", () => {
  const h = S.formHtml(settings({ station_label: one('"><script>x</script>', "saved"), timezone: one("America/Denver", "env"), speed_units: one(["ms", "mph"], "saved") }), { zones: ["America/Denver"] });
  assert.ok(!h.includes("<script>"));
  assert.match(h, /id="su-timezone"[^>]* disabled/);
  assert.match(h, /Set in the compose file/);
  assert.match(h, /<option value="ms,mph" selected>/);
  assert.doesNotMatch(h, /name="map" value="(?:on|off)" checked/);
  assert.doesNotMatch(h, /su-geo/);
  assert.match(S.formHtml(settings(), { geo: true }), /su-geo/);
  assert.doesNotMatch(S.formHtml(settings({ position: one({ lat: 1, lon: 2 }, "env") }), { geo: true }), /su-geo/);
});

test("receivers: reports and decoded messages are two facts", () => {
  const d = (key, ago, stats) => ({ key, received_ms: NOW - ago, stats: { name: key, ...stats } });
  const h = S.receiversHtml([
    d("a", 10_000, { channel: "eot", frames: 0 }), d("b", 10_000, { channel: "hot", frames: 9, hot_frames: 1200 }),
    d("c", 3_600_000, { channel: "itc", itc_channels: [{ packets: 2 }, { packets: 3 }] }), d("<b>", 1000, { channel: "dpu-457925000", enabled: false }),
  ], { now: NOW });
  const rows = Object.fromEntries(h.split('<tr class="row">').slice(1).map((r) => [r.match(/data-l="Program">([^<]*)/)[1], r]));
  assert.match(rows.a, /Yes<\/span>, less than 1 minute ago.*No message/);
  assert.match(rows.b, /1,200 messages/);
  assert.match(rows.c, /Not now.*5 messages/);
  assert.match(rows["&lt;b&gt;"], /Disabled/);
  assert.match(S.receiversHtml([], { now: NOW }), /No receiver sent a report[\s\S]*docker logs/);
});

test("the lines for .env have names that the example files have", () => {
  const file = (n) => readFileSync(new URL(`../../../${n}`, import.meta.url), "utf8");
  const example = file(".env.example").split("\n"), compose = file("docker-compose.example.yml");
  for (const role of Object.keys(S.ROLES)) {
    const lines = S.envText(role, "EOT1").split("\n");
    assert.equal(lines.length, 2);
    for (const l of lines) {
      const name = l.split("=")[0];
      assert.equal(example.filter((e) => e.startsWith(`${name}=`)).length, 1, `${name} in .env.example`);
      assert.ok(compose.includes(`"\${${name}:-`), `${name} in docker-compose.example.yml`);
    }
    assert.ok(compose.includes(`\n  ${S.ROLES[role].service}:\n`));
  }
  for (const l of S.envText("eot").split("\n")) assert.ok(example.includes(l), `${l} in .env.example`);
  assert.equal(S.envText("hot", " EOT1\"\n x: "), "FREDD_HOT_ENABLED=true\nFREDD_HOT_INPUT=rtlsdr:EOT1x");
});

test("the lines for an older compose file: only the two to replace", () => {
  assert.equal(S.composeText(" EOT1\"\n x: "), '      FREDD_ENABLED: "true"\n      FREDD_INPUT: "rtlsdr:EOT1x"');
  assert.match(S.composeHtml((k) => k), /<details[\s\S]*<b>replace<\/b>[\s\S]*id="su-compose"[\s\S]*<\/details>/);
});

test("without a name, the hub sends \"station\" and the pages say \"the receiver\"", () => {
  F.setStationLabel("station");
  assert.equal(F.withStation("Trains near the station now"), "Trains near the receiver now");
  assert.equal(F.hasStationLabel(), false);
  F.setStationLabel("Hilltop");
  assert.equal(F.hasStationLabel(), true);
  F.setStationLabel("");
});
