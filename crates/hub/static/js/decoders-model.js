// Receivers page (#/decoders): receiver health and why the other pages show or hide a field
// (docs/technical/web-ui.md, "Receivers"). Pure: no DOM, no fetch; tested with node
// (js-tests/decoders.test.mjs).
//
// Inputs: /api/decoders (each fredd channel's last stats), the source store, /api/itc/stats
// (fredd-itc's receiver and per-channel counters over the last hour), /api/stats (what is
// stored) and the newest probe frames. The hide rule here (the group rule of 0.15.0): a source
// is shown while it is live or while it has something to show (stats since the hub started,
// stored data); a source that is not live and has nothing is left out and named once, at the
// foot ("Not configured: …"). Numbers that only mean something now (realtime, power) are shown
// for a channel whose decoder is not live as its last report, in gray.

import { esc, num, ago, dur, fmtDateTime, fmtTime, term, tip } from "./fmt.js";
import { RECEIVERS, count, rxName } from "./words.js";
import { ALL, sourceOf, dpuBand, bannerText } from "./sources.js";

/** The field groups of the field → source matrix, and what each needs. */
export const FIELD_GROUPS = [
  { label: "Locomotive numbers, direction, speed, length, signals, radio towers", needs: ["itc"] },
  { label: "Rear devices, brake air pressure, motion, speed from the rear device", needs: ["eot"] },
  { label: "Length from the rear device", needs: ["itc", "eot"] },
  { label: "Front devices and their messages", needs: ["hot"] },
  { label: "Remote locomotives", needs: ["dpu"], dpu: true },
  { label: "Track diagram", needs: ["itc"] },
  { label: "Map with train positions", needs: ["itc", "eot", "hot"], mode: true },
];

const at = (ms) => esc(fmtDateTime(ms, { seconds: false }));
const chips = (ks) => ks.map((k) => `<span class="muted">${rxName(k)}</span>`).join(", ");
const signed = (n) => `${n > 0 ? "+" : ""}${esc(num(n, 0))} Hz`;
const MHZ = (hz, d = 4) => (hz == null ? "—" : (hz / 1e6).toFixed(d));
const int = (n) => (n == null ? "—" : Number(n).toLocaleString("en-US"));
const pct = (x, d = 0) => (x == null ? "—" : `${num(x * 100, d)}%`);

/** Realtime as a class: 1.00 ± 2% ok, above 0.9 warn, else bad. */
export const rtClass = (rt) => (rt == null ? "" : rt > 0.98 && rt < 1.02 ? "ok" : rt > 0.9 ? "warn" : "bad");

const TEXT_FIELDS = new Set(["type", "time", "station", "name", "channel", "input"]);
const LIST_FIELDS = new Set(["itc_channels", "itc_added_channels", "itc_missing_channels"]);
const isObject = (v) => v != null && typeof v === "object" && !Array.isArray(v);
const cleanFields = (o, texts) => Object.fromEntries(Object.entries(isObject(o) ? o : {}).filter(([k, v]) =>
  v === null || k === "enabled" || (LIST_FIELDS.has(k) && Array.isArray(v)) || (texts.has(k) ? typeof v === "string" : Number.isFinite(v))));

/** A stats message without the fields that have the wrong type: one bad report must not stop the page. */
export function cleanStats(stats) {
  const s = cleanFields(stats, TEXT_FIELDS);
  if (s.itc_channels) s.itc_channels = s.itc_channels.filter(isObject).map((c) => cleanFields(c, new Set()));
  for (const k of ["itc_added_channels", "itc_missing_channels"]) if (s[k]) s[k] = s[k].filter(Number.isFinite);
  return s;
}

/** The channels that radio towers name: those that this receiver added, and those that it does not decode. */
export function namedChannelsHtml(s = {}) {
  const list = (a) => a.map((f) => esc(MHZ(f))).join(", ");
  const added = s.itc_added_channels || [], missing = s.itc_missing_channels || [];
  return (added.length ? `<div class="body muted">Added because radio towers name them: ${list(added)} MHz.</div>` : "")
    + (missing.length ? `<div class="body"><span class="warn">Radio towers here name channels that this receiver does not decode: ${list(missing)} MHz.</span> <span class="muted">See FREDD_ITC_ADD_CHANNELS in the configuration.</span></div>` : "");
}

/** The source of a stats message ("eot+hot" of an audio input: both). */
export function sourcesOf(stats = {}) {
  const ch = String(stats.channel || "");
  if (ch === "eot+hot") return ["eot", "hot"];
  const k = sourceOf(ch);
  return k ? [k] : [];
}

/**
 * fredd instances (one per FREDD_NAME, else per input), each with its channels, from
 * /api/decoders. `liveMs`: the source window (5 min). Newest stats first within an instance.
 */
export function instances(decoders = [], { now = Date.now(), liveMs = 300_000 } = {}) {
  const by = new Map();
  for (const raw of decoders) {
    const d = { ...raw, stats: cleanStats(raw.stats) }, s = d.stats;
    const name = s.name || s.input || d.key;
    if (!by.has(name)) by.set(name, { name, named: !!s.name, channels: [] });
    by.get(name).channels.push(d);
  }
  const out = [];
  for (const g of by.values()) {
    g.channels.sort((a, b) => chOrder(a.stats) - chOrder(b.stats) || (a.stats.freq_hz ?? 0) - (b.stats.freq_hz ?? 0));
    const newest = g.channels.reduce((a, b) => (b.received_ms > a.received_ms ? b : a));
    const s = newest.stats || {};
    const disabled = g.channels.every((c) => c.stats?.enabled === false);
    const received = newest.received_ms;
    const live = !disabled && now - received < liveMs;
    const srcs = [...new Set(g.channels.flatMap((c) => sourcesOf(c.stats)))];
    const late = live && now - received > 3 * 1000 * Math.max(5, s.interval_s || 60);
    out.push({
      ...g,
      input: s.input ?? null,
      sources: srcs,
      disabled,
      live,
      late,
      received_ms: received,
      // up since (live), from the stats' uptime
      since_ms: s.uptime_s != null ? received - s.uptime_s * 1000 : null,
      overflows: max(g.channels, "overflows"),
      // since 0.32.0; null: this input cannot tell it
      lost_s: s.lost_s ?? null,
      reconnects: max(g.channels, "reconnects"),
      cpu_pct: s.cpu_pct ?? null,
      sample_rate: s.sample_rate ?? null,
      gain_db: "gain_db" in s ? s.gain_db : undefined,
      ppm: s.ppm ?? null,
      center_hz: s.center_hz ?? null,
      itc_offset_hz: g.channels.find((c) => c.stats?.itc_offset_hz != null)?.stats.itc_offset_hz ?? null,
    });
  }
  return out.sort((a, b) => srcOrder(a) - srcOrder(b) || a.name.localeCompare(b.name));
}

const CH_ORDER = ["eot", "hot", "eot+hot", "itc"];
const chOrder = (s = {}) => {
  const c = String(s.channel || "");
  const i = CH_ORDER.indexOf(c);
  return i >= 0 ? i : c.startsWith("dpu-") ? 10 : 20;
};
const srcOrder = (inst) => Math.min(...(inst.sources.length ? inst.sources.map((k) => ["eot", "hot", "dpu", "itc"].indexOf(k)) : [9]));
const max = (chs, k) => chs.reduce((m, c) => (c.stats?.[k] != null ? Math.max(m ?? 0, c.stats[k]) : m), null);

/** "3 times, 1.2 seconds in total". Short losses are in the seconds only, so "0 times, 0.2 seconds in total" is possible. */
export function lostText(inst) {
  const times = count(inst.overflows ?? 0, "time");
  return inst.lost_s >= 0.05 ? `${times}, ${esc(num(inst.lost_s, 1))} seconds in total` : times;
}

/** Stored counts per source, from /api/stats. */
export function storedOf(stats) {
  const t = stats?.totals || {};
  return { eot: t.frames ?? 0, hot: t.hot_frames ?? 0, dpu: t.dpu_messages ?? 0, itc: stats?.itc_packets?.total ?? 0, probe: t.probe_frames ?? 0 };
}

/**
 * The sources shown on the page (the group rule), and those left out. A source is shown when
 * live, when one of its decoders has reported since the hub started, or when it has stored data.
 */
export function shownSources(src, insts = [], stored = {}) {
  const s = src.get();
  const shown = [], hidden = [];
  for (const k of ALL) {
    const reported = s.src[k].last_ms != null || insts.some((i) => i.sources.includes(k) || (k === "dpu" && i.channels.some((c) => dpuBand(c.stats?.channel))));
    if (src.isLive(k) || reported || (stored[k] || 0) > 0) shown.push(k);
    else hidden.push(k);
  }
  return { shown, hidden };
}

/** Decoder names that serve a source (DPU: the instances with dpu-… channels). */
function servers(insts, k) {
  return insts.filter((i) => i.channels.some((c) => sourcesOf(c.stats).includes(k))).map((i) => i.name);
}

/** One tile per shown source: on / no report, since when, by which fredd; DPU per band. */
export function sourceTilesHtml(src, insts, shown, now = Date.now()) {
  const s = src.get();
  return shown.map((k) => {
    const e = s.src[k];
    const live = src.isLive(k);
    const who = servers(insts, k);
    let big = live ? "On" : "No report";
    const x = [];
    if (k === "dpu") {
      const bands = Object.entries(s.bands).sort();
      const on = bands.filter(([, b]) => b.live).map(([b]) => b);
      const off = bands.filter(([, b]) => !b.live).map(([b]) => b);
      if (live && off.length) big = `On, ${on.join(", ")} MHz only`;
      for (const [b, v] of bands) {
        const by = insts.find((i) => i.channels.some((c) => dpuBand(c.stats?.channel) === b));
        x.push(`${b} MHz: ${v.live ? "on" : "no report"}${by ? ` (${esc(by.name)})` : ""}.`);
      }
    } else if (who.length) x.push(`Program: ${esc(who.join(", "))}.`);
    if (live && e.since_ms != null) x.push(`On since ${at(e.since_ms)}.`);
    if (live && e.last_ms != null) x.push(`Last report: ${esc(ago(e.last_ms, now).toLowerCase())}.`);
    if (!live) x.push(e.last_ms != null ? `Last report: ${at(e.last_ms)} (${esc(ago(e.last_ms, now).toLowerCase())}).` : "No report after fredhub started.");
    return `<div class="tile src-tile${live ? "" : " down"}" data-src="${k}" style="--c:var(--src-${k})"><small>${term(RECEIVERS[k].word, rxName(k))}</small><b>${big}</b><div class="x">${x.join(" ")}</div></div>`;
  }).join("");
}

/** The banner while the map is off (null in full view). */
export const modeBanner = (src) => {
  const t = bannerText(src.get());
  return t ? `<p class="muted" data-banner>The pages do not show new data from a receiver that sent no report for 5 minutes.</p>` : "";
};

/** Settings line of an instance: input, sample rate, gain, PPM, center (what fredd reports). */
export function settingsText(inst) {
  const p = [];
  if (inst.input) p.push(esc(inst.input));
  if (inst.sample_rate) p.push(`${num(inst.sample_rate / 1e6, 3)} MS/s`);
  if (inst.gain_db !== undefined) p.push(inst.gain_db == null ? "automatic gain" : `gain ${esc(num(inst.gain_db, 1))} dB`);
  if (inst.ppm != null) p.push(`${inst.ppm > 0 ? "+" : ""}${esc(inst.ppm)} ppm`);
  if (inst.center_hz) p.push(`center ${MHZ(inst.center_hz)} MHz`);
  return p.join(", ");
}

/** The status cell of an instance or channel. */
function statusHtml(inst, now) {
  if (inst.disabled) return `<span class="chip"${tip("Setting: FREDD_ENABLED=false. The receiver does not open its radio.")}>Disabled</span>`;
  const last = `Last report: ${esc(ago(inst.received_ms, now).toLowerCase())}.`;
  if (!inst.live) return `<span class="bad">No report</span> <span class="muted">${last}</span>`;
  const up = inst.since_ms != null ? ` for ${esc(dur(now - inst.since_ms))}` : "";
  return inst.late ? `<span class="warn">Late report</span> <span class="muted">${last}</span>` : `<span class="ok">On</span><span class="muted">${up}</span>`;
}

/** What a channel is called, with its technical name. */
export function chName(s = {}) {
  const c = String(s.channel || "");
  if (c === "itc") return `${RECEIVERS.itc.name}, ${count((s.itc_channels || []).length, "channel")}`;
  if (c.startsWith("dpu-")) return rxName("dpu");
  if (c.startsWith("probe-")) return "Test channel";
  if (c === "eot+hot") return `${rxName("eot")}, ${rxName("hot")}`;
  return RECEIVERS[c] ? rxName(c) : c || "—";
}

function chMhz(s = {}) {
  if (s.channel === "itc") {
    const fs = (s.itc_channels || []).map((c) => c.freq_hz).filter(Boolean).sort((a, b) => a - b);
    return fs.length ? `${MHZ(fs[0], 3)} to ${MHZ(fs[fs.length - 1], 3)}` : "—";
  }
  return MHZ(s.freq_hz);
}

/** Frames of a channel since fredd started: the channel's own count (null: not in the report). */
export function chTotal(s = {}) {
  if (s.channel === "itc") return (s.itc_channels || []).reduce((n, c) => n + (c.packets || 0), 0);
  return (s.channel === "hot" ? s.hot_frames ?? s.frames : s.frames) ?? null;
}

/** The power column: mean / peak dBFS, or the gate duty for ITC. */
function chPower(s = {}) {
  if (s.channel === "itc") return s.itc_gate_duty != null ? `In use: ${pct(s.itc_gate_duty)}` : "—";
  if (s.power_mean_dbfs == null) return "—";
  const keyed = s.power_peak_dbfs != null && s.power_peak_dbfs - s.power_mean_dbfs > 10;
  return `${esc(num(s.power_mean_dbfs, 1))} / <span class="${keyed ? "warn" : ""}"${keyed ? tip("A radio transmitted in this time.") : ""}>${esc(num(s.power_peak_dbfs, 1))}</span>`;
}

/** One card per fredd instance: status, settings, CPU, and its channels. */
export function instanceHtml(inst, now = Date.now()) {
  const what = inst.sources.map(rxName).join(", ") || "Test channels";
  const head = `<header><b>${what}</b> <span class="muted">${esc(inst.name)}</span><span class="right">${statusHtml(inst, now)}</span></header>`;
  const facts = [];
  const fact = (label, html, cls = "") => facts.push(`<span class="fact${cls}"><small>${label}</small> ${html}</span>`);
  const set = settingsText(inst);
  if (inst.cpu_pct != null) fact("Processor use", `${esc(num(inst.cpu_pct, 0))}% of one core${inst.live ? "" : " (last report)"}`);
  if (inst.itc_offset_hz != null) fact(term("frequency-error"), signed(inst.itc_offset_hz));
  fact(term("lost-data"), lostText(inst), inst.overflows ? " warn" : "");
  if (inst.reconnects) fact("New connections", `<span class="warn">${int(inst.reconnects)}</span>`);
  const body = inst.disabled
    ? `<div class="body muted">This receiver is disabled in the configuration (FREDD_ENABLED).</div>`
    : `<div class="body facts">${facts.join("")}</div>
<div class="scroll"><table class="cards"><thead><tr><th>Channel</th><th class="num">MHz</th><th class="num">${term("processing-speed")}</th><th class="num">${term("signal-level", "Signal level (average / highest, dBFS)")}</th><th class="num">Messages</th><th class="num">${term("damaged")}</th><th>Last report</th></tr></thead><tbody>
${inst.channels.map((c) => channelRow(c, inst, now)).join("")}</tbody></table></div>
${inst.channels.map((c) => namedChannelsHtml(c.stats)).join("")}${set ? `<div class="body"><details data-fold="set-${esc(inst.name)}"><summary>Radio settings</summary><p class="mono" style="margin:6px 0 0">${set}</p></details></div>` : ""}`;
  return `<section class="card dec-inst${inst.live || inst.disabled ? "" : " stale"}" data-inst="${esc(inst.name)}">${head}${body}</section>`;
}

function channelRow(c, inst, now) {
  const s = c.stats || {};
  const rt = s.realtime;
  return `<tr class="row"><td class="c1"><b>${esc(chName(s))}</b></td><td class="num" data-l="MHz">${esc(chMhz(s))}</td>`
    + `<td class="num ${inst.live ? rtClass(rt) : ""}" data-l="Processing speed">${rt == null ? "—" : esc(rt.toFixed(3))}</td>`
    + `<td class="num" data-l="Signal level, dBFS">${chPower(s)}</td><td class="num" data-l="Messages">${int(chTotal(s))}</td>`
    + `<td class="num" data-l="Damaged">${int((s.channel === "itc" ? s.itc_crc_fail : s.bch_failed) ?? 0)}</td>`
    + `<td data-l="Last report" class="${inst.live ? "" : "bad"}">${esc(ago(c.received_ms, now))}</td></tr>`;
}

/**
 * fredd-itc's receiver and its channels over the last hour (/api/itc/stats?hours=1). Left out
 * when there is no report; while ITC is not live, the last report in gray.
 */
export function itcRxHtml(stats, itcLive, now = Date.now()) {
  const rx = (stats?.receiver || [])[0];
  if (!rx) return "";
  const hours = stats.hours || 1;
  const chs = (stats.channels || []).filter((c) => c.rx).sort((a, b) => a.freq_hz - b.freq_hz);
  const share = rx.packets + rx.crc_fail > 0 ? rx.crc_fail / (rx.packets + rx.crc_fail) : null;
  const facts = [
    `<dt>Messages</dt><dd>${int(rx.packets)} <span class="muted">after the receiver started</span></dd>`,
    `<dt>${term("damaged")}</dt><dd>${int(rx.crc_fail)} (${pct(share, 1)})</dd>`,
    `<dt>${term("channel-use", "Channels in use")}</dt><dd>${pct(rx.gate_duty)} of the time</dd>`,
    `<dt>${term("frequency-error")}</dt><dd>${rx.offset_hz == null ? "No data" : `${signed(rx.offset_hz)}, from ${count(rx.offset_beacons ?? 0, "tower ID message")}`}</dd>`,
  ].join("");
  const rows = chs.map((c) => {
    const r = c.rx;
    return `<tr class="row"><td class="c1 mono">${esc(MHZ(c.freq_hz))}</td><td class="num" data-l="Background noise">${r.floor_dbfs == null ? "—" : `${esc(num(r.floor_dbfs, 0))} dBFS`}</td>`
      + `<td class="num" data-l="In use">${pct(r.duty)}</td><td class="num" data-l="Damaged in 10 minutes">${esc(num(r.crc_fail / (hours * 6), 1))}</td>`
      + `<td class="num" data-l="Damaged">${pct(r.crc_fail_share, 1)}</td><td class="num" data-l="Messages">${int(r.packets)}</td></tr>`;
  }).join("");
  return `<section class="card dec-itc${itcLive ? "" : " stale"}" data-sec="itc-rx"><header>Train-control receiver, last ${hours === 1 ? "hour" : `${hours} hours`}<span class="right muted">Last report: ${itcLive ? esc(ago(rx.ms, now).toLowerCase()) : at(rx.ms)}</span></header>
<div class="body"><dl class="kv">${facts}</dl></div>
${rows ? `<div class="scroll"><table class="cards"><thead><tr><th>Channel MHz</th><th class="num">${term("noise")}</th><th class="num">${term("channel-use", "In use")}</th><th class="num">Damaged in 10 minutes</th><th class="num">Damaged</th><th class="num">Messages</th></tr></thead><tbody>${rows}</tbody></table></div>` : ""}
<div class="body muted" style="font-size:12px"><a href="#/itc">See Train-control radio →</a></div></section>`;
}

/** What is stored, per shown source with links to the Message log. */
export function storedHtml(stats, shown, now = Date.now()) {
  if (!stats) return "";
  const t = stats.totals || {};
  const st = storedOf(stats);
  const tiles = [];
  const tile = (k, label, n, x, href) => tiles.push(`<div class="tile" data-stored="${k}"><small>${esc(label)}</small><b><a href="${href}">${int(n)}</a></b><div class="x">${x}</div></div>`);
  if (shown.includes("eot")) tile("eot", rxName("eot"), st.eot, `${count(t.passes ?? 0, "visit")} of ${count(t.units ?? 0, "device")}.${t.last_frame_ms ? ` Last message: ${esc(ago(t.last_frame_ms, now).toLowerCase())}.` : ""}`, "#/raw/eot");
  if (shown.includes("hot")) tile("hot", rxName("hot"), st.hot, "Messages to rear devices.", "#/raw/hot");
  if (shown.includes("dpu")) tile("dpu", rxName("dpu"), st.dpu, "Lead and remote locomotives.", "#/raw/dpu");
  if (shown.includes("itc")) tile("itc", rxName("itc"), st.itc, "fredhub keeps control messages for 7 days.", "#/raw/itc");
  if (st.probe > 0) tile("probe", "Test channels", st.probe, "Their true meaning is unknown.", "#/raw/probe");
  return tiles.length ? `<section class="dec-stored" data-sec="stored"><h3 class="sec-h">Messages kept</h3><div class="tiles">${tiles.join("")}</div></section>` : "";
}

/** The newest probe matches (only when there are probe channels or probe frames). */
export function probesHtml(rows = [], insts = []) {
  const probing = insts.some((i) => i.channels.some((c) => String(c.stats?.channel || "").startsWith("probe-")));
  if (!rows.length && !probing) return "";
  const body = rows.length
    ? `<div class="scroll"><table class="cards"><thead><tr><th>Time</th><th class="num">MHz</th><th>Looks like</th><th>Device number</th><th>Contents</th><th class="num">Signal level (dBFS)</th></tr></thead><tbody>${rows.slice(0, 10).map(probeRow).join("")}</tbody></table></div>`
    : `<div class="body muted">fredhub heard no messages on the test channels.</div>`;
  return `<section class="card" data-sec="probes"><header>Test channels <span class="right"><a href="#/raw/probe">All messages →</a></span></header><p class="card-intro">These messages look like device messages. Their true meaning is unknown.</p>${body}</section>`;
}

/** What a front device message asks. */
export const HOT_COMMAND = { status_request: "Status request", emergency: "Emergency brake command", unknown: "Unknown command" };

export function probeRow(r) {
  const k = r.probe_as || "eot", f = r[k] || {};
  const what = k === "hot" ? esc(HOT_COMMAND[f.command] || f.command || "No data") : `${esc(f.pressure_psig ?? "—")} psi${f.motion ? ", moves" : ""}`;
  return `<tr class="row"><td class="c1 mono">${esc(fmtTime(r.ts_ms))}</td><td class="num" data-l="MHz">${esc(MHZ(r.freq_hz))}</td>`
    + `<td data-l="Looks like">${esc(k.toUpperCase())}${r.inverted ? " (inverted)" : ""}</td><td data-l="Device number">${esc(f.unit_addr ?? "—")}</td><td data-l="Contents">${what}</td>`
    + `<td class="num" data-l="Signal level, dBFS">${esc(num(r.level_dbfs, 1))}</td></tr>`;
}

/** "Shown" / "Not shown" for a field group now. */
export const groupState = (src, g) => (g.needs.every((k) => src.isLive(k)) ? "Shown" : "Not shown");

/** The table "What the other pages show now". */
export function fieldsHtml(src) {
  const s = src.get();
  const rows = FIELD_GROUPS.map((g) => {
    const st = groupState(src, g);
    let note = "";
    if (g.dpu) {
      const off = Object.entries(s.bands).filter(([, b]) => !b.live).map(([b]) => b);
      if (st === "Shown" && off.length) note = ` <span class="muted">(${esc(off.join(", "))} MHz: no report)</span>`;
    }
    const needs = chips(g.needs);
    return `<tr data-group="${esc(g.label)}"><td>${esc(g.label)}</td><td>${needs}</td><td class="${st === "Shown" ? "ok" : "bad"}">${st}${note}</td></tr>`;
  }).join("");
  return `<section class="card" data-sec="fields"><header>What the other pages show now</header><p class="card-intro">Old train records do not change when a receiver stops.</p>
<div class="scroll"><table><thead><tr><th>Information</th><th>Receiver</th><th>Now</th></tr></thead><tbody>${rows}</tbody></table></div></section>`;
}

/** The whole page. `d`: { decoders, itcStats, stats, probes, noPlace }; `opts.now`, `opts.liveMs`. */
export function pageHtml(d, src, { now = Date.now(), liveMs = 300_000 } = {}) {
  const insts = instances(d.decoders || [], { now, liveMs });
  const stored = storedOf(d.stats);
  const { shown, hidden } = shownSources(src, insts, stored);
  const empty = !insts.length
    ? `<section class="card"><div class="body muted"><span class="term"${tip("fredd sends a report to its UDP or TCP outputs. The setting FREDD_STATS_INTERVAL gives the time between two reports.")}>No receiver has sent a report.</span> <a href="#/setup">Go to Setup →</a></div></section>`
    : "";
  return `<div class="stack decoders">
<div class="tiles src-tiles" data-sec="sources">${sourceTilesHtml(src, insts, shown, now)}</div>
${modeBanner(src)}
${empty}${insts.map((i) => instanceHtml(i, now)).join("")}
${itcRxHtml(d.itcStats, src.isLive("itc"), now)}
${storedHtml(d.stats, shown, now)}
${probesHtml(d.probes || [], insts)}
${fieldsHtml(src)}
${hidden.length ? `<p class="muted dec-hidden" data-hidden="${hidden.join(",")}">Not configured: ${hidden.map((k) => RECEIVERS[k].name.toLowerCase() + ` (${RECEIVERS[k].tech})`).join(", ")}.</p>` : ""}
${d.noPlace ? `<p class="muted dec-place">Not configured: the position of the receiver (FREDHUB_LAT, FREDHUB_LON). <a href="#/setup">Go to Setup →</a></p>` : ""}
</div>`;
}
