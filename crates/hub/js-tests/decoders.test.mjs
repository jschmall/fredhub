import { test } from "node:test";
import assert from "node:assert/strict";
import * as S from "../static/js/sources.js";
import { setZone } from "../static/js/fmt.js";
import * as D from "../static/js/decoders-model.js";

// Made-up decoders: fredd-eot (EOT + two DPU channels), fredd-hot (HOT + DPU), fredd-itc (ITC,
// 3 channels), on a made-up input. Station and serials are invented.
const NOW = 1_800_000_000_000;
const MIN = 60_000;
const H = 60 * MIN;
setZone("UTC");

const src = (live, reported = live, bands = {}) => S.createStore(S.fromConfig({
  now_ms: NOW, source_live_ms: 5 * MIN,
  sources: Object.fromEntries(S.ALL.map((k) => [k, {
    live: live.includes(k),
    last_ms: live.includes(k) ? NOW - 10_000 : reported.includes(k) ? NOW - 2 * H : null,
    since_ms: live.includes(k) ? NOW - 5 * H : null,
  }])),
  dpu_bands: bands,
}, NOW));
const subsets = (list) => list.reduce((a, s) => a.flatMap((x) => [x, [...x, s]]), [[]]);

const stat = (name, channel, extra = {}) => ({
  type: "stats", station: "my-station", name, enabled: true, channel, input: "rtlsdr:serial=TEST1",
  freq_hz: 457_937_500, center_hz: 457_650_000, uptime_s: 3600, interval_s: 10, realtime: 1.0, frames: 120,
  bch_failed: 2, overflows: 0, reconnects: 0, power_mean_dbfs: -62, power_peak_dbfs: -41,
  sample_rate: 1_024_000, gain_db: 40.2, ppm: 0, cpu_pct: 21.5, ...extra,
});
const dec = (name, channel, ago, extra) => ({ key: `my-station ${name} ${channel}`, received_ms: NOW - ago, stats: stat(name, channel, extra) });

/** Decoders for the sources in `on` (the others' decoders stopped 2 h ago). */
function decoders(on = ["eot", "hot", "dpu", "itc"]) {
  const a = (k) => (on.includes(k) ? 10_000 : 2 * H);
  return [
    dec("fredd-eot", "eot", a("eot")),
    dec("fredd-eot", "dpu-457925000", a("eot"), { freq_hz: 457_925_000, frames: 40 }),
    dec("fredd-hot", "hot", a("hot"), { freq_hz: 452_937_500, hot_frames: 7, gain_db: null }),
    dec("fredd-hot", "dpu-452925000", a("hot"), { freq_hz: 452_925_000 }),
    dec("fredd-itc", "itc", a("itc"), {
      freq_hz: null, input: "rtlsdr:serial=TEST3", sample_rate: 2_400_000, ppm: 6, cpu_pct: 33,
      itc_offset_hz: -42, itc_gate_duty: 0.41, itc_crc_fail: 12, itc_added_channels: [], itc_missing_channels: [],
      itc_channels: [220_137_500, 220_962_500, 221_337_500].map((f, i) => ({ freq_hz: f, packets: 1000 * (i + 1), crc_fail: i, floor_dbfs: -80, gate_opens: 3, duty: 0.4 })),
    }),
  ];
}

const ITC_STATS = {
  hours: 1,
  receiver: [{ station: "my-station", ms: NOW - 10_000, packets: 6000, crc_fail: 12, offset_hz: -42, offset_beacons: 30, gate_duty: 0.41, channels: 3 }],
  channels: [
    { freq_hz: 220_962_500, packets: 500, rx: { packets: 500, crc_fail: 6, crc_fail_share: 0.012, floor_dbfs: -79.6, duty: 0.38, reports: 360 } },
    { freq_hz: 220_137_500, packets: 900, rx: { packets: 900, crc_fail: 12, crc_fail_share: 0.013, floor_dbfs: -81.2, duty: 0.44, reports: 360 } },
    { freq_hz: 221_000_000, packets: 3, rx: null },
  ],
};
const STATS = { totals: { frames: 5000, hot_frames: 300, passes: 40, units: 12, last_frame_ms: NOW - 5 * MIN, probe_frames: 0, dpu_messages: 900 }, itc_packets: { total: 800_000 } };
const DATA = { decoders: decoders(), itcStats: ITC_STATS, stats: STATS, probes: [] };
const BANDS = { 457: { live: true, last_ms: NOW - 10_000 }, 452: { live: true, last_ms: NOW - 10_000 } };

test("instances group a fredd's channels, with its settings and CPU", () => {
  const ins = D.instances(decoders(), { now: NOW });
  assert.deepEqual(ins.map((i) => i.name), ["fredd-eot", "fredd-hot", "fredd-itc"]);
  const [eot, hot, itc] = ins;
  assert.deepEqual(eot.channels.map((c) => c.stats.channel), ["eot", "dpu-457925000"]);
  assert.deepEqual(eot.sources, ["eot", "dpu"]);
  assert.equal(eot.live, true);
  assert.equal(eot.since_ms, NOW - 10_000 - 3600_000);
  assert.equal(D.settingsText(eot), "rtlsdr:serial=TEST1, 1.024 MS/s, gain 40.2 dB, 0 ppm, center 457.6500 MHz");
  assert.match(D.settingsText(hot), /automatic gain/);
  assert.equal(itc.itc_offset_hz, -42);
  assert.equal(itc.cpu_pct, 33);
  const html = D.instanceHtml(itc, NOW);
  assert.match(html, /Train-control radio, 3 channels/);
  assert.match(html, /220\.13\d to 221\.338/);
  assert.match(html, /In use: 41%/);
  assert.match(html, /Processor use<\/small> 33% of one core/);
  assert.match(html, /\+6 ppm/);
});

test("fredd without the 0.20.0 fields: no CPU, gain or PPM shown", () => {
  const old = decoders().map((d) => { const { cpu_pct, gain_db, ppm, sample_rate, ...s } = d.stats; return { ...d, stats: s }; });
  const [eot] = D.instances(old, { now: NOW });
  assert.equal(eot.cpu_pct, null);
  assert.equal(D.settingsText(eot), "rtlsdr:serial=TEST1, center 457.6500 MHz");
  assert.doesNotMatch(D.instanceHtml(eot, NOW), /Processor|gain|ppm/);
});

test("the lost time is shown when there is some, and nothing when the input cannot tell it", () => {
  assert.equal(D.lostText({ overflows: 0, lost_s: null }), "0 times");
  assert.equal(D.lostText({ overflows: 3, lost_s: 0 }), "3 times");
  assert.equal(D.lostText({ overflows: 0, lost_s: 0.22 }), "0 times, 0.2 seconds in total");
  assert.equal(D.lostText({ overflows: 1, lost_s: 1.24 }), "1 time, 1.2 seconds in total");
});

test("a stopped or disabled fredd says so", () => {
  const d = decoders(["eot", "itc"]);
  const hot = D.instances(d, { now: NOW }).find((i) => i.name === "fredd-hot");
  assert.equal(hot.live, false);
  assert.match(D.instanceHtml(hot, NOW), /No report.*Last report: 2 hours ago/);
  assert.match(D.instanceHtml(hot, NOW), /class="card dec-inst stale"/);
  const off = [{ key: "x", received_ms: NOW - 5000, stats: { name: "fredd-itc", enabled: false, input: "rtlsdr:serial=TEST3", uptime_s: 10 } }];
  const [i] = D.instances(off, { now: NOW });
  assert.equal(i.disabled, true);
  assert.match(D.instanceHtml(i, NOW), /Disabled<.*This receiver is disabled in the configuration/s);
  assert.doesNotMatch(D.instanceHtml(i, NOW), /<table/);
});

test("the page has every section with all decoders live", () => {
  const html = D.pageHtml(DATA, src(["eot", "hot", "dpu", "itc"], undefined, BANDS), { now: NOW });
  for (const sec of ["sources", "itc-rx", "stored", "fields"]) assert.match(html, new RegExp(`data-sec="${sec}"`), sec);
  assert.equal((html.match(/data-src="/g) || []).length, 4);
  assert.equal((html.match(/data-inst="/g) || []).length, 3);
  assert.doesNotMatch(html, /data-banner/, "full view: no banner");
  assert.doesNotMatch(html, /data-hidden/);
  assert.doesNotMatch(html, /data-sec="probes"/, "no probe channels, nothing stored");
  // ITC receiver: channels by frequency, CRC fail per 10 min over the hour
  const rx = D.itcRxHtml(ITC_STATS, true, NOW);
  assert.ok(rx.indexOf("220.1375") < rx.indexOf("220.9625"));
  assert.match(rx, /data-l="Damaged in 10 minutes">2</);
  assert.match(rx, /−?-81 dBFS|-81 dBFS/);
  assert.doesNotMatch(rx, /221\.0000/, "a channel without receiver counters is left out");
  // stored counts link to the Message log
  assert.match(html, /href="#\/raw\/itc">800,000</);
  assert.match(html, /40 visits of 12 devices\. Last message: 5 minutes ago\./);
  // every field group shown
  for (const g of D.FIELD_GROUPS) assert.equal(D.groupState(src(["eot", "hot", "dpu", "itc"]), g), "Shown");
});

test("HOT down: banner, HOT groups hidden, map off, DPU on one band", () => {
  const s = src(["eot", "dpu", "itc"], ["eot", "hot", "dpu", "itc"], { 457: { live: true, last_ms: NOW - 10_000 }, 452: { live: false, last_ms: NOW - 2 * H } });
  const html = D.pageHtml({ ...DATA, decoders: decoders(["eot", "dpu", "itc"]) }, s, { now: NOW });
  assert.match(html, /data-banner/);
  assert.match(html, /do not show new data from a receiver that sent no report/);
  const byLabel = Object.fromEntries(D.FIELD_GROUPS.map((g) => [g.label, D.groupState(s, g)]));
  assert.equal(byLabel["Front devices and their messages"], "Not shown");
  assert.equal(byLabel["Map with train positions"], "Not shown");
  assert.equal(byLabel["Track diagram"], "Shown");
  assert.match(html, /On, 457 MHz only/);
  assert.match(html, /452 MHz: no report/);
  // HOT still has its tile (it reported), greyed
  assert.match(html, /data-src="hot"[^>]*>|class="tile src-tile down" data-src="hot"/);
});

test("ITC not live: the receiver's last report greyed; none: left out", () => {
  const rx = D.itcRxHtml(ITC_STATS, false, NOW);
  assert.match(rx, /Last report: Jan 15, /);
  assert.match(rx, /dec-itc stale/);
  assert.equal(D.itcRxHtml({ hours: 1, receiver: [], channels: [] }, false, NOW), "");
  assert.equal(D.itcRxHtml(null, true, NOW), "");
});

test("probe matches only with probe channels or probe frames", () => {
  assert.equal(D.probesHtml([], []), "");
  const ins = D.instances([dec("fredd-eot", "probe-457950000", 10_000)], { now: NOW });
  assert.match(D.probesHtml([], ins), /fredhub heard no messages on the test channels/);
  const rows = [{ ts_ms: NOW - MIN, freq_hz: 457_950_000, probe_as: "eot", inverted: false, eot: { unit_addr: 4242, pressure_psig: 88, motion: true }, level_dbfs: -21.5 }];
  const h = D.probesHtml(rows, []);
  assert.match(h, /457\.9500/);
  assert.match(h, /88 psi, moves/);
});

// The group rule for every subset of live decoders: a source that is live, or reported, or has
// stored data is shown; one with none of these is left out and named in "Not configured".
test("hidden groups for each of the 16 live subsets", () => {
  for (const live of subsets(S.ALL)) {
    // a source that is not live has never reported and stored nothing in this run
    const d = { decoders: decoders(live).filter((x) => D.sourcesOf(x.stats).some((k) => live.includes(k))),
      itcStats: live.includes("itc") ? ITC_STATS : null,
      stats: { totals: { frames: live.includes("eot") ? 10 : 0, hot_frames: live.includes("hot") ? 1 : 0, dpu_messages: live.includes("dpu") ? 1 : 0, passes: 1, units: 1, probe_frames: 0 }, itc_packets: { total: live.includes("itc") ? 5 : 0 } },
      probes: [] };
    const s = src(live, live, live.includes("dpu") ? BANDS : {});
    const html = D.pageHtml(d, s, { now: NOW });
    const ins = D.instances(d.decoders, { now: NOW });
    const { shown, hidden } = D.shownSources(s, ins, D.storedOf(d.stats));
    const expect = S.ALL.filter((k) => live.includes(k));
    assert.deepEqual(shown, expect, `live ${live}`);
    assert.deepEqual(hidden, S.ALL.filter((k) => !expect.includes(k)), `live ${live}`);
    for (const k of S.ALL) {
      assert.equal(html.includes(`data-src="${k}"`), expect.includes(k), `${live}: tile ${k}`);
      assert.equal(html.includes(`data-stored="${k}"`), expect.includes(k), `${live}: stored ${k}`);
    }
    assert.equal(html.includes('data-sec="itc-rx"'), live.includes("itc"), `${live}: itc receiver`);
    assert.equal(html.includes("data-hidden"), hidden.length > 0, `${live}: not configured line`);
    assert.equal(html.includes("data-banner"), !["eot", "hot", "itc"].every((k) => live.includes(k)), `${live}: banner`);
    for (const g of D.FIELD_GROUPS) {
      const st = D.groupState(s, g);
      assert.equal(st === "Shown", g.needs.every((k) => live.includes(k)), `${live}: ${g.label}`);
    }
  }
});

test("a source that is down but has stored data keeps its tile and its counts", () => {
  const s = src(["eot", "hot", "itc"], ["eot", "hot", "itc"]);
  const d = { decoders: decoders(["eot", "hot", "itc"]).filter((x) => !String(x.stats.channel).startsWith("dpu-")), stats: STATS, itcStats: ITC_STATS, probes: [] };
  const html = D.pageHtml(d, s, { now: NOW });
  assert.match(html, /data-src="dpu"/);
  assert.match(html, /data-stored="dpu"/);
  assert.match(html, /No report after fredhub started/);
});

test("channels that radio towers name", () => {
  const list = (extra) => decoders().map((d) => (d.stats.channel === "itc" ? { ...d, stats: { ...d.stats, ...extra } } : d));
  const html = (extra) => D.pageHtml({ ...DATA, decoders: list(extra) }, src(S.ALL, S.ALL, BANDS), { now: NOW });
  for (const none of [{}, { itc_added_channels: [], itc_missing_channels: [] }]) assert.doesNotMatch(html(none), /Radio towers here|radio towers name/);
  assert.match(html({ itc_missing_channels: [221_437_500, 221_712_500] }), /does not decode: 221\.4375, 221\.7125 MHz/);
  const h = html({ itc_added_channels: [221_437_500, "<img>"], itc_missing_channels: [] });
  assert.match(h, /name them: 221\.4375 MHz/);
  assert.doesNotMatch(h, /<img|does not decode/);
});

test("a report with fields of the wrong type does not stop the page", () => {
  const good = decoders();
  const html = (list) => D.pageHtml({ ...DATA, decoders: list }, src(S.ALL, S.ALL, BANDS), { now: NOW });
  const names = html(good).match(/data-inst="[^"]*"/g);
  const fields = [...new Set(good.flatMap((d) => Object.keys(d.stats)))];
  assert.ok(fields.includes("realtime") && fields.includes("itc_channels") && fields.includes("name"));
  for (const bad of ["oops", '<img src=x onerror="x()">', {}, [], [null, "x", { packets: "x", freq_hz: {} }], true, null]) {
    for (const f of fields) {
      const h = html(good.map((d) => ({ ...d, stats: { ...d.stats, [f]: bad } })));
      assert.match(h, /data-sec="fields"/, f);
      assert.doesNotMatch(h, /<img|NaN|\[object/, `${f}: ${JSON.stringify(bad)}`);
    }
    // the other receivers stay as they are
    const h = html([...good, { key: "x", received_ms: NOW, stats: { name: "bad", channel: "eot", realtime: bad, frames: bad } }]);
    for (const n of names) assert.ok(h.includes(n), n);
    assert.match(h, /data-inst="bad"/);
  }
});
