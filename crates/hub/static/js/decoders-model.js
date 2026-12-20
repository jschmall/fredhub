// Decoders page (#/decoders): receiver health and why the other pages show or hide a field
// (docs/ui-design.md, "Decoders"). Pure: no DOM, no fetch; tested with node
// (js-tests/decoders.test.mjs).
//
// Inputs: /api/decoders (each fredd channel's last stats), the source store, /api/itc/stats
// (fredd-itc's receiver and per-channel counters over the last hour), /api/stats (what is
// stored) and the newest probe frames. The hide rule here (the group rule of 0.15.0): a source
// is shown while it is live or while it has something to show (stats since the hub started,
// stored data); a source that is not live and has nothing is left out and named once, at the
// foot ("Not set up: DPU"). Numbers that only mean something now (realtime, power) are shown
// for a channel whose decoder is not live as its last report, greyed.

import { esc, num, ago, dur, fmtDateTime, fmtTime, srcChip } from "./fmt.js";
import { ALL, NAMES, sourceOf, dpuBand, bannerText } from "./sources.js";

/** The field groups of the field → source matrix, and what each needs. */
export const FIELD_GROUPS = [
  { label: "Road numbers, direction, wayside speed, block-clearing length, waysides, bases", needs: ["itc"] },
  { label: "EOT unit, brake pipe, motion, Doppler speed", needs: ["eot"] },
  { label: "Length from the EOT after the head, Doppler vs wayside speed", needs: ["itc", "eot"] },
  { label: "Head-end link (HOT polls the EOT), polling records", needs: ["hot"] },
  { label: "Distributed power", needs: ["dpu"], dpu: true },
  { label: "Line diagram", needs: ["itc"] },
  { label: "Map, train positions", needs: ["itc", "eot", "hot"], mode: true },
];

const MHZ = (hz, d = 4) => (hz == null ? "—" : (hz / 1e6).toFixed(d));
const int = (n) => (n == null ? "—" : Number(n).toLocaleString("en-US"));
const pct = (x, d = 0) => (x == null ? "—" : `${num(x * 100, d)}%`);

/** Realtime as a class: 1.00 ± 2% ok, above 0.9 warn, else bad. */
export const rtClass = (rt) => (rt == null ? "" : rt > 0.98 && rt < 1.02 ? "ok" : rt > 0.9 ? "warn" : "bad");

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
  for (const d of decoders) {
    const s = d.stats || {};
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

/** One tile per shown source: live / not live, since when, by which fredd; DPU per band. */
export function sourceTilesHtml(src, insts, shown, now = Date.now()) {
  const s = src.get();
  return shown.map((k) => {
    const e = s.src[k];
    const live = src.isLive(k);
    const who = servers(insts, k);
    let big = live ? "live" : "not live";
    const x = [];
    if (k === "dpu") {
      const bands = Object.entries(s.bands).sort();
      const on = bands.filter(([, b]) => b.live).map(([b]) => b);
      const off = bands.filter(([, b]) => !b.live).map(([b]) => b);
      if (live && off.length) big = `live · ${on.join(", ")} band only`;
      for (const [b, v] of bands) {
        const by = insts.find((i) => i.channels.some((c) => dpuBand(c.stats?.channel) === b));
        x.push(`${b} band ${v.live ? "live" : "not live"}${by ? ` on ${esc(by.name)}` : ""}`);
      }
    } else if (who.length) x.push(esc(who.join(", ")));
    if (live && e.since_ms != null) x.push(`since ${esc(fmtDateTime(e.since_ms, { seconds: false }))}`);
    if (live && e.last_ms != null) x.push(`last stats ${esc(ago(e.last_ms, now))}`);
    if (!live) x.push(e.last_ms != null ? `last stats ${esc(fmtDateTime(e.last_ms, { seconds: false }))} (${esc(ago(e.last_ms, now))})` : "no stats since the hub started");
    return `<div class="tile src-tile${live ? "" : " down"}" data-src="${k}" style="--c:var(--src-${k})"><small>${esc(NAMES[k])} ${srcChip(k, live)}</small><b>${big}</b><div class="x">${x.join(" · ")}</div></div>`;
  }).join("");
}

/** The table-view banner (null in full view). */
export const modeBanner = (src) => {
  const t = bannerText(src.get(), (ms) => fmtTime(ms, { seconds: false }));
  return t ? `<div class="banner" data-banner><b>Table view.</b><span>${esc(t)} Fields that need a decoder that is not live are hidden on every page until it is back (a decoder counts as live while it has sent stats in the last 5 minutes).</span></div>` : "";
};

/** Settings line of an instance: input, sample rate, gain, PPM, centre (what fredd reports). */
export function settingsText(inst) {
  const p = [];
  if (inst.input) p.push(esc(inst.input));
  if (inst.sample_rate) p.push(`${num(inst.sample_rate / 1e6, 3)} MS/s`);
  if (inst.gain_db !== undefined) p.push(inst.gain_db == null ? "gain auto" : `gain ${esc(num(inst.gain_db, 1))} dB`);
  if (inst.ppm != null) p.push(`${inst.ppm > 0 ? "+" : ""}${esc(inst.ppm)} ppm`);
  if (inst.center_hz) p.push(`centre ${MHZ(inst.center_hz)} MHz`);
  return p.join(" · ");
}

/** The status cell of an instance or channel. */
function statusHtml(inst, now) {
  if (inst.disabled) return `<span class="chip" title="FREDD_ENABLED=false: the SDR is not opened">disabled</span>`;
  if (!inst.live) return `<span class="bad">not live</span> <span class="muted">· last stats ${esc(ago(inst.received_ms, now))}</span>`;
  return `<span class="${inst.late ? "warn" : "ok"}">live</span> <span class="muted">· ${inst.since_ms != null ? `up ${esc(dur(now - inst.since_ms))}` : ""}${inst.late ? ` · last stats ${esc(ago(inst.received_ms, now))}` : ""}</span>`;
}

/** What a channel is called: eot, hot, itc ×9, dpu 457.925. */
function chName(s = {}) {
  const c = String(s.channel || "");
  if (c === "itc") return `itc ×${(s.itc_channels || []).length || "?"}`;
  if (c.startsWith("dpu-")) return "dpu";
  if (c.startsWith("probe-")) return "probe";
  return c || "—";
}

function chMhz(s = {}) {
  if (s.channel === "itc") {
    const fs = (s.itc_channels || []).map((c) => c.freq_hz).filter(Boolean).sort((a, b) => a - b);
    return fs.length ? `${MHZ(fs[0], 3)}–${MHZ(fs[fs.length - 1], 3)}` : "—";
  }
  return MHZ(s.freq_hz);
}

/** Frames of a channel since fredd started: the channel's own count. */
function chCount(s = {}) {
  if (s.channel === "itc") return `${int((s.itc_channels || []).reduce((n, c) => n + (c.packets || 0), 0))} pkts`;
  if (s.channel === "hot") return `${int(s.hot_frames ?? s.frames)} frames`;
  if (String(s.channel || "").startsWith("dpu-")) return `${int(s.frames)} msgs`;
  return `${int(s.frames)} frames`;
}

/** The power column: mean / peak dBFS, or the gate duty for ITC. */
function chPower(s = {}) {
  if (s.channel === "itc") return s.itc_gate_duty != null ? `gate ${pct(s.itc_gate_duty)}` : "—";
  if (s.power_mean_dbfs == null) return "—";
  const keyed = s.power_peak_dbfs != null && s.power_peak_dbfs - s.power_mean_dbfs > 10;
  return `${esc(num(s.power_mean_dbfs, 1))} / <span class="${keyed ? "warn" : ""}"${keyed ? ` title="a carrier keyed up in this interval"` : ""}>${esc(num(s.power_peak_dbfs, 1))}</span>`;
}

/** One card per fredd instance: status, settings, CPU, and its channels. */
export function instanceHtml(inst, now = Date.now()) {
  const head = `<header><b>${esc(inst.name)}</b> ${inst.sources.map((k) => srcChip(k, inst.live)).join(" ")}<span class="right">${statusHtml(inst, now)}</span></header>`;
  const facts = [];
  const fact = (label, html, cls = "") => facts.push(`<span class="fact${cls}"><small>${label}</small> ${html}</span>`);
  const set = settingsText(inst);
  if (set) fact("Input", `<span class="mono">${set}</span>`);
  if (inst.cpu_pct != null && !inst.disabled) fact("CPU", `${esc(num(inst.cpu_pct, 0))}% of one core${inst.live ? "" : " (last report)"}`);
  if (inst.itc_offset_hz != null) fact("Carrier offset", `${inst.itc_offset_hz > 0 ? "+" : ""}${esc(num(inst.itc_offset_hz, 0))} Hz <span class="muted">(ITC beacons, after FREDD_PPM)</span>`);
  if (!inst.disabled) fact("Overflows", `${int(inst.overflows ?? 0)}${inst.reconnects ? ` · <span class="warn">${int(inst.reconnects)} reconnects</span>` : ""}`, inst.overflows ? " warn" : "");
  if (inst.since_ms != null && inst.live) fact("Since", esc(fmtDateTime(inst.since_ms, { seconds: false })));
  const body = inst.disabled
    ? `<div class="body muted">Switched off in compose (FREDD_ENABLED=false): it reports, but opens no SDR.</div>`
    : `<div class="body facts">${facts.join("")}</div>
<div class="scroll"><table class="cards"><thead><tr><th>Channel</th><th class="num">MHz</th><th class="num">Realtime</th><th class="num">Power (mean / peak dBFS)</th><th class="num">Since start</th><th class="num">Check failed</th><th>Last stats</th></tr></thead><tbody>
${inst.channels.map((c) => channelRow(c, inst, now)).join("")}</tbody></table></div>`;
  return `<section class="card dec-inst${inst.live || inst.disabled ? "" : " stale"}" data-inst="${esc(inst.name)}">${head}${body}</section>`;
}

function channelRow(c, inst, now) {
  const s = c.stats || {};
  const rt = s.realtime;
  return `<tr class="row"><td class="c1"><b>${esc(chName(s))}</b></td><td class="num" data-l="MHz">${esc(chMhz(s))}</td>`
    + `<td class="num ${inst.live ? rtClass(rt) : ""}" data-l="rt">${rt == null ? "—" : esc(rt.toFixed(3))}</td>`
    + `<td class="num" data-l="dBFS">${chPower(s)}</td><td class="num" data-l="count">${chCount(s)}</td>`
    + `<td class="num" data-l="failed">${int((s.channel === "itc" ? s.itc_crc_fail : s.bch_failed) ?? 0)}</td>`
    + `<td data-l="last" class="${inst.live ? "" : "bad"}">${esc(ago(c.received_ms, now))}</td></tr>`;
}

/**
 * fredd-itc's receiver and its channels over the last hour (/api/itc/stats?hours=1). Left out
 * when there is no report; while ITC is not live, the last report greyed.
 */
export function itcRxHtml(stats, itcLive, now = Date.now()) {
  const rx = (stats?.receiver || [])[0];
  if (!rx) return "";
  const hours = stats.hours || 1;
  const chs = (stats.channels || []).filter((c) => c.rx).sort((a, b) => a.freq_hz - b.freq_hz);
  const share = rx.packets + rx.crc_fail > 0 ? rx.crc_fail / (rx.packets + rx.crc_fail) : null;
  const facts = [
    `<dt>Packets</dt><dd>${int(rx.packets)} <span class="muted">since fredd-itc started</span></dd>`,
    `<dt>CRC fail</dt><dd>${int(rx.crc_fail)} (${pct(share, 1)})</dd>`,
    `<dt>Gate duty</dt><dd>${pct(rx.gate_duty)}</dd>`,
    `<dt>Carrier offset</dt><dd>${rx.offset_hz == null ? "no beacons yet" : `${rx.offset_hz > 0 ? "+" : ""}${esc(num(rx.offset_hz, 0))} Hz from ${int(rx.offset_beacons)} beacons`}</dd>`,
  ].join("");
  const rows = chs.map((c) => {
    const r = c.rx;
    return `<tr class="row"><td class="c1 mono">${esc(MHZ(c.freq_hz))}</td><td class="num" data-l="floor">${r.floor_dbfs == null ? "—" : `${esc(num(r.floor_dbfs, 0))} dBFS`}</td>`
      + `<td class="num" data-l="gate">${pct(r.duty)}</td><td class="num" data-l="CRC/10 min">${esc(num(r.crc_fail / (hours * 6), 1))}</td>`
      + `<td class="num" data-l="CRC share">${pct(r.crc_fail_share, 1)}</td><td class="num" data-l="pkts">${int(r.packets)}</td></tr>`;
  }).join("");
  const note = itcLive ? `last report ${esc(ago(rx.ms, now))}` : `ITC not live: fredd-itc's last report, ${esc(fmtDateTime(rx.ms, { seconds: false }))}`;
  return `<section class="card dec-itc${itcLive ? "" : " stale"}" data-sec="itc-rx"><header>ITC receiver ${srcChip("itc", itcLive)}<span class="right muted">${note}</span></header>
<div class="body"><dl class="kv">${facts}</dl></div>
${rows ? `<div class="scroll"><table class="cards"><thead><tr><th>Channel MHz</th><th class="num">Floor</th><th class="num">Gate duty</th><th class="num">CRC fail / 10 min</th><th class="num">CRC fail share</th><th class="num">Packets (${hours} h)</th></tr></thead><tbody>${rows}</tbody></table></div>` : ""}
<div class="body muted" style="font-size:12px">Bases, channels and traffic: <a href="#/itc">ITC network</a>.</div></section>`;
}

/** What is stored, per shown source (the old Dashboard's counters), with links to Raw data. */
export function storedHtml(stats, shown, now = Date.now()) {
  if (!stats) return "";
  const t = stats.totals || {};
  const st = storedOf(stats);
  const tiles = [];
  const tile = (k, label, n, x, href) => tiles.push(`<div class="tile" data-stored="${k}"><small>${esc(label)} ${k === "probe" ? "" : srcChip(k)}</small><b><a href="${href}">${int(n)}</a></b><div class="x">${x}</div></div>`);
  if (shown.includes("eot")) tile("eot", "EOT frames", st.eot, `${int(t.passes)} passes · ${int(t.units)} units${t.last_frame_ms ? ` · last ${esc(ago(t.last_frame_ms, now))}` : ""}`, "#/raw/eot");
  if (shown.includes("hot")) tile("hot", "HOT commands", st.hot, "polls and commands to EOT units", "#/raw/hot");
  if (shown.includes("dpu")) tile("dpu", "DPU messages", st.dpu, "lead and remote", "#/raw/dpu");
  if (shown.includes("itc")) tile("itc", "ITC packets", st.itc, "raw CNTL, QSTAT, ACK kept 7 days", "#/raw/itc");
  if (st.probe > 0) tile("probe", "Probe frames", st.probe, "EOT/HOT framing on other channels", "#/raw/probe");
  return tiles.length ? `<section class="dec-stored" data-sec="stored"><h3 class="sec-h">Stored</h3><div class="tiles">${tiles.join("")}</div></section>` : "";
}

/** The newest probe matches (only when there are probe channels or probe frames). */
export function probesHtml(rows = [], insts = []) {
  const probing = insts.some((i) => i.channels.some((c) => String(c.stats?.channel || "").startsWith("probe-")));
  if (!rows.length && !probing) return "";
  const body = rows.length
    ? `<div class="scroll"><table class="cards"><thead><tr><th>Time</th><th class="num">MHz</th><th>Framing</th><th>Unit</th><th>Fields (as decoded)</th><th class="num">Signal</th></tr></thead><tbody>${rows.slice(0, 10).map(probeRow).join("")}</tbody></table></div>`
    : `<div class="body muted">Nothing with EOT or HOT framing heard on the probe channels yet.</div>`;
  return `<section class="card" data-sec="probes"><header>Probe matches <span class="right muted">fields as if EOT or HOT; they may mean something else · <a href="#/raw/probe">all</a></span></header>${body}</section>`;
}

export function probeRow(r) {
  const k = r.probe_as || "eot", f = r[k] || {};
  const what = k === "hot" ? `HOT ${esc(f.command || "")}` : `EOT ${esc(f.pressure_psig ?? "?")} psi${f.motion ? " · moving" : ""}`;
  return `<tr class="row"><td class="c1 mono">${esc(fmtTime(r.ts_ms))}</td><td class="num" data-l="MHz">${esc(MHZ(r.freq_hz))}</td>`
    + `<td data-l="as">${esc(k.toUpperCase())}${r.inverted ? " (inverted)" : ""}</td><td data-l="unit">${esc(f.unit_addr ?? "—")}</td><td data-l="fields">${what}</td>`
    + `<td class="num" data-l="dBFS">${esc(num(r.level_dbfs, 1))}</td></tr>`;
}

/** "shown" / "hidden" / "table view" for a field group now. */
export function groupState(src, g) {
  const ok = g.needs.every((k) => src.isLive(k));
  if (ok) return "shown";
  return g.mode ? "table view" : "hidden";
}

/** The table "What the pages show now". */
export function fieldsHtml(src) {
  const s = src.get();
  const rows = FIELD_GROUPS.map((g) => {
    const st = groupState(src, g);
    let note = "";
    if (g.dpu) {
      const off = Object.entries(s.bands).filter(([, b]) => !b.live).map(([b]) => b);
      if (st === "shown" && off.length) note = ` <span class="muted">· ${esc(off.join(", "))} band not live</span>`;
    }
    const needs = g.needs.map((k) => srcChip(k, src.isLive(k))).join(" + ");
    return `<tr data-group="${esc(g.label)}"><td>${esc(g.label)}</td><td>${needs}</td><td class="${st === "shown" ? "ok" : "bad"}">${st}${note}</td></tr>`;
  }).join("");
  return `<section class="card" data-sec="fields"><header>What the pages show now <span class="right muted">past records keep what was recorded</span></header>
<div class="scroll"><table><thead><tr><th>Field group</th><th>Needs</th><th>Now</th></tr></thead><tbody>${rows}</tbody></table></div></section>`;
}

/** The whole page. `d`: { decoders, itcStats, stats, probes }; `opts.now`, `opts.liveMs`. */
export function pageHtml(d, src, { now = Date.now(), liveMs = 300_000 } = {}) {
  const insts = instances(d.decoders || [], { now, liveMs });
  const stored = storedOf(d.stats);
  const { shown, hidden } = shownSources(src, insts, stored);
  const empty = !insts.length
    ? `<section class="card"><div class="body muted">No decoder has reported yet (fredd sends stats to its UDP/TCP outputs every FREDD_STATS_INTERVAL seconds).</div></section>`
    : "";
  return `<div class="stack decoders">
<div class="tiles src-tiles" data-sec="sources">${sourceTilesHtml(src, insts, shown, now)}</div>
${modeBanner(src)}
${empty}${insts.map((i) => instanceHtml(i, now)).join("")}
${itcRxHtml(d.itcStats, src.isLive("itc"), now)}
${storedHtml(d.stats, shown, now)}
${probesHtml(d.probes || [], insts)}
${fieldsHtml(src)}
${hidden.length ? `<p class="muted dec-hidden" data-hidden="${hidden.join(",")}">Not set up: ${hidden.map((k) => esc(NAMES[k])).join(", ")} (no decoder has reported and nothing is stored).</p>` : ""}
</div>`;
}
