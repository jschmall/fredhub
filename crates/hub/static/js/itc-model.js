// Train-control radio page (#/itc): pure functions from /api/itc/stats (A8) to HTML, so that the
// node tests can check them (docs/technical/web-ui.md, "Train-control radio").
//
// Source rule: everything here comes from ITC. While no ITC decoder is live, the page shows the
// last known values in gray, with their time, and leaves out what only
// means something now: the locomotives now and the packet rate of the last minutes. The
// receiver's own numbers (CRC fails, floor, gate duty, offset) are fredd-itc's last report.

import { esc, num, fmtHm, fmtDateTime, ago, dur, tip, term, stationName } from "./fmt.js";
import { count } from "./words.js";

const MIN = 60_000;
const H = 60 * MIN;

export const RANGES = [
  { key: "1h", label: "1 hour", hours: 1 },
  { key: "24h", label: "24 hours", hours: 24 },
  { key: "7d", label: "7 days", hours: 168 },
];
export const rangeOf = (key) => RANGES.find((r) => r.key === key) || RANGES[1];

/** Packet groups of the traffic chart, in stacking order (bottom first). */
export const GROUPS = [
  { key: "cntl", label: "Control (CNTL)", types: [0x05], color: "var(--src-itc)" },
  { key: "wayside", label: "Signal reports", types: [0x33, 0x34], color: "var(--src-eot)" },
  { key: "qstat", label: "Queue status (QSTAT)", types: [0x01], color: "var(--asp-approach)" },
  { key: "other", label: "Other types", types: null, color: "var(--src-hot)" },
];
const groupOf = (t) => GROUPS.find((g) => g.types?.includes(t)) || GROUPS[GROUPS.length - 1];

/** What each link type carries, with the confidence of the parsing (docs/technical/itc.md, "Link types"). */
export const PARSED = {
  0x01: [["Radio IDs", "confirmed"]],
  0x02: [["Position, channels", "confirmed"], ["traffic level", "probable"]],
  0x03: [["Radio IDs", "probable"]],
  0x04: [["Radio IDs", "probable"]],
  0x05: [["Radio IDs", "confirmed"]],
  0x06: [["Radio ID, UTC time", "probable"]],
  0x07: [["Tower, sequence number", "confirmed"], ["offset, channel", "probable"], ["2 bytes unknown", "unknown"]],
  0x33: [["Site ID, switches and signals", "confirmed"], ["meaning of the signal codes", "inferred"]],
  0x34: [["Site ID, switches and signals", "confirmed"], ["meaning of the signal codes", "inferred"]],
  0x70: [["Locomotive addresses", "confirmed"], ["start of the message", "probable"]],
};
/** Plain names of the message types, with the technical name second (the Message log uses them too). */
export const TYPE_NAMES = { 0x01: "Queue status (QSTAT)", 0x02: "Tower ID message (beacon)", 0x03: "Receipt (ACK)", 0x04: "Channel request (ACQ)", 0x05: "Control (CNTL)", 0x06: "Time (TIME)", 0x07: "Tower timing (base timing)", 0x33: "Signal report (HR)", 0x34: "Signal report (FR)", 0x70: "Direct message (unicast)" };

/** A base heard this few times without a beacon is most likely a misread radio ID. */
export const RARE = 10;
/** Receiver offset left after FREDD_PPM that half-rate sync still takes comfortably, Hz. */
export const OFFSET_OK_HZ = 150;

/** ITC channel number (217.5875 MHz + n x 25 kHz) -> "220.1375". */
export const channelMhz = (n) => (n == null ? null : ((217_587_500 + 25_000 * n) / 1e6).toFixed(4));
export const mhz = (hz) => (hz == null ? "—" : (hz / 1e6).toFixed(4));
const pct = (x, d = 0) => (x == null ? "—" : `${num(x * 100, d)}%`);
const int = (n) => (n == null ? "—" : Number(n).toLocaleString("en-US"));
const conf = (c) => ({ probable: " (likely)", possible: " (possible)", inferred: " (estimated)" }[c] || "");

/**
 * The page's view of the sources: ITC live or not, since when, and the groups shown.
 * `now`: the parts that only mean something now (locomotives now, the rate of the last
 * minutes). `receiver`: fredd-itc's numbers, shown live or as the last report.
 */
export function view(src, stats = {}) {
  const itcLive = src.isLive("itc");
  const s = typeof src.get === "function" ? src.get() : null;
  const rx = (stats.receiver || [])[0] || null;
  return {
    itcLive,
    now: itcLive,
    receiver: itcLive || rx != null,
    itcSince: itcLive ? null : (s?.src?.itc?.last_ms ?? stats.last_ms ?? null),
    lastMs: stats.last_ms ?? null,
  };
}

export function notLiveText(v, fmt = (ms) => fmtDateTime(ms, { seconds: false })) {
  if (v.itcLive) return null;
  const when = v.itcSince ?? v.lastMs;
  return when != null
    ? `The train-control receiver (ITC) sent no report after ${fmt(when)}. The page shows the last known values in gray.`
    : "The train-control receiver (ITC) sent no report.";
}

const staleCls = (v) => (v.itcLive ? "" : " stale");
const lastTag = (v, ms) => (v.itcLive || ms == null ? "" : ` <span class="last-known">Last known: ${esc(fmtHm(ms))}</span>`);

/** Bases worth listing: heard more than RARE times, or with a beacon. Rare ones are counted apart. */
export function splitBases(bases = []) {
  const keep = [], rare = [];
  for (const b of bases) (b.beacon || b.packets > RARE ? keep : rare).push(b);
  keep.sort((a, b) => (b.packets - a.packets) || String(a.base_id).localeCompare(String(b.base_id)));
  return { keep, rare };
}

/** The tiles. Returns HTML; hidden tiles are left out. */
export function tilesHtml(stats, v, now = Date.now(), gapMs = 600_000) {
  const rx = (stats.receiver || [])[0] || null;
  const { keep } = splitBases(stats.bases);
  const heard = keep.filter((b) => b.packets > 0);
  const near = heard.filter((b) => b.distance_mi != null && b.distance_mi <= 10).length;
  const ch = stats.channels || [];
  const active = ch.filter((c) => c.packets > 0);
  const tile = (label, big, x = "", cls = "") => `<div class="tile${cls}" data-tile="${esc(label)}"><small>${esc(label)}</small><b>${big}</b><div class="x">${x}</div></div>`;
  const rate = v.now ? stats.recent_per_min : stats.per_min;
  const rateX = [
    rx && v.receiver ? `Damaged: ${pct(rx.packets + rx.crc_fail > 0 ? rx.crc_fail / (rx.packets + rx.crc_fail) : null, 1)}.` : null,
    rx && v.receiver ? `Channels in use: ${pct(rx.gate_duty)} of the time.` : null,
    v.now ? "Last 10 minutes." : `Last ${esc(rangeLabel(stats.hours))}.`,
  ].filter(Boolean).join(" ");
  const fs = active.map((c) => c.freq_hz).sort((a, b) => a - b);
  const out = [
    tile("Messages per minute", esc(num(rate, 0)), rateX),
    tile("Radio towers heard", String(heard.length), `${near} within 10 miles`),
    tile("Channels with messages", `${active.length} of ${ch.length}`, fs.length ? `${mhz(fs[0])} to ${mhz(fs[fs.length - 1])} MHz` : ""),
  ];
  if (v.now) out.push(tile("Locomotives now", String(stats.locos_now ?? 0), `Heard in the last ${dur(gapMs)}. <a href="#/equipment/locos">See Equipment →</a>`));
  if (v.receiver && rx) {
    const off = rx.offset_hz;
    const ok = off == null ? null : Math.abs(off) <= OFFSET_OK_HZ;
    out.push(tile("Frequency error", off == null ? "No data" : `${off > 0 ? "+" : ""}${esc(num(off, 0))} Hz`,
      off == null ? "fredhub has not heard a tower ID message." : `<span class="term"${tip(`Measured from ${count(rx.offset_beacons ?? 0, "tower ID message")}. Setting: FREDD_PPM.`, { word: "frequency-error" })}>${ok ? "The frequency correction is good." : "Adjust the frequency correction (FREDD_PPM)."}</span>`,
      ok === false ? " warn" : ""));
  }
  return out.join("");
}

const rangeLabel = (hours) => (hours >= 168 ? "7 days" : hours === 1 ? "hour" : `${hours} hours`);

/** Packets per 10 min per group, from `series`. */
export function trafficModel(series = []) {
  return series.map((b) => {
    const g = Object.fromEntries(GROUPS.map((x) => [x.key, 0]));
    for (const [hex, n] of Object.entries(b.by_type || {})) g[groupOf(parseInt(hex, 16)).key] += n;
    return { ms: b.ms, ...g, total: b.packets || 0 };
  });
}

/** Stacked area chart of `trafficModel` rows (SVG). */
export function trafficSvg(rows, { width = 1000, height = 180, fmt = (ms) => fmtHm(ms) } = {}) {
  const L = 44, R = 6, T = 8, B = 24;
  const w = width - L - R, h = height - T - B;
  if (!rows.length) return `<p class="muted">No messages in this time.</p>`;
  const max = Math.max(1, ...rows.map((r) => r.total));
  const step = niceStep(max);
  const top = Math.ceil(max / step) * step;
  const x = (i) => L + (rows.length === 1 ? w / 2 : (i * w) / (rows.length - 1));
  const y = (n) => T + h - (n / top) * h;
  let base = rows.map(() => 0);
  const paths = GROUPS.map((g) => {
    const up = rows.map((r, i) => base[i] + r[g.key]);
    const d = `M${rows.map((r, i) => `${x(i).toFixed(1)} ${y(up[i]).toFixed(1)}`).join(" L")} L${rows.map((r, i) => `${x(rows.length - 1 - i).toFixed(1)} ${y(base[rows.length - 1 - i]).toFixed(1)}`).join(" L")}Z`;
    base = up;
    return `<path class="g-${g.key}" d="${d}" fill="${g.color}" opacity=".6"/>`;
  }).join("");
  const grid = [0, 1, 2, 3].map((k) => k * step).filter((n) => n <= top).map((n) =>
    `<line x1="${L}" x2="${width - R}" y1="${y(n).toFixed(1)}" y2="${y(n).toFixed(1)}"/><text x="${L - 6}" y="${(y(n) + 3).toFixed(1)}" text-anchor="end">${esc(short(n))}</text>`).join("");
  const ticks = [0, Math.floor((rows.length - 1) / 2), rows.length - 1].filter((v, i, a) => a.indexOf(v) === i)
    .map((i, k, a) => `<text x="${x(i).toFixed(1)}" y="${height - 6}" text-anchor="${k === 0 && a.length > 1 ? "start" : k === a.length - 1 && a.length > 1 ? "end" : "middle"}">${esc(fmt(rows[i].ms))}</text>`).join("");
  return `<svg class="chart itc-traffic" viewBox="0 0 ${width} ${height}" width="100%" role="img" aria-label="Messages in each 10 minutes, by type">
<g class="grid">${grid}</g>${paths}${ticks}</svg>`;
}

const niceStep = (max) => {
  const raw = max / 3, p = 10 ** Math.floor(Math.log10(raw));
  return [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw) || p * 10;
};
const short = (n) => (n >= 1000 ? `${num(n / 1000, n % 1000 ? 1 : 0)}k` : String(n));

export const trafficLegend = () => `<div class="legend">${GROUPS.map((g) => `<span style="color:${g.color}">■ <span style="color:var(--muted)">${esc(g.label)}</span></span>`).join("")}</div>`;

/** A sparkline of a channel's packets per 10 min. */
export function spark(values = []) {
  if (values.length < 2) return "";
  const max = Math.max(1, ...values);
  const pts = values.map((v, i) => `${((i * 110) / (values.length - 1)).toFixed(1)},${(20 - (v / max) * 18).toFixed(1)}`).join(" ");
  return `<svg class="spark" viewBox="0 0 110 22" aria-hidden="true"><polyline points="${pts}" fill="none" stroke="var(--src-itc)" stroke-width="1.5"/></svg>`;
}

/** The radio towers. `open`: IDs of the towers whose details are open. */
export function basesHtml(stats, v, now = Date.now(), open = new Set()) {
  const { keep, rare } = splitBases(stats.bases);
  if (!keep.length) return `<div class="body"><p class="muted">fredhub heard no radio tower in this time.</p></div>`;
  const rows = keep.map((b) => {
    const bc = b.beacon || {};
    const f = bc.last?.fields || {};
    const local = f.local_channel?.v ?? bc.local_channel;
    const util = f.util?.v ?? bc.util_raw;
    const t = b.base_timing?.fields;
    const types = (b.types || []).map((x) => TYPE_NAMES[x.type] || `0x${x.type.toString(16).padStart(2, "0")}`);
    const isOpen = open.has(b.base_id);
    return `<tr class="row" data-base="${esc(b.base_id)}"><td class="c1 mono"><button class="linkish" aria-expanded="${isOpen}"><b>${esc(b.base_id)}</b> ${isOpen ? "▾" : "▸"}</button></td>
<td data-l="Channel">${local != null ? esc(channelMhz(local)) : "—"}</td>
<td class="num" data-l="Distance">${b.distance_mi != null ? `${esc(num(b.distance_mi, b.distance_mi < 10 ? 1 : 0))} miles` : "—"}</td>
<td class="num" data-l="ID messages">${int(b.beacons)}</td>
<td class="hide-n">${util != null ? `<div class="bar"${tip(`Traffic level: ${Math.round((util / 255) * 100)}% (value ${util}).`, { word: "traffic-level" })}><i style="width:${Math.min(100, (util / 255) * 100).toFixed(0)}%"></i></div>` : "—"}</td>
<td data-l="Last heard" class="${now - (b.last_ms ?? 0) > H ? "muted" : ""}">${b.last_ms != null ? esc(fmtHm(b.last_ms)) : "—"}</td></tr>${isOpen ? `<tr class="more"><td colspan="6"><dl class="kv"><dt>Tower timing</dt><dd>${t ? `Offset ${esc(num(t.offset_ms?.v, 0))} ms${conf(t.offset_ms?.c)}, sequence number ${esc(num(t.seq?.v, 0))}` : "No data"}</dd><dt>Message types</dt><dd>${esc(types.join(", ") || "No data")}</dd></dl></td></tr>` : ""}`;
  }).join("");
  const note = rare.length ? `<div class="body muted" style="font-size:12px">${count(rare.length, "more tower ID")}, heard ${RARE} times or less. ${rare.length > 1 ? "They are probably reception errors" : "It is probably a reception error"}: ${rare.map((b) => esc(b.base_id)).join(", ")}</div>` : "";
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-bases"><thead><tr><th>Tower</th><th>Channel (MHz)</th><th class="num"${tip(`The distance from ${stationName()} to the tower.`)}>Distance</th><th class="num">ID messages</th><th>${term("traffic-level", "Traffic level (estimated)")}</th><th>Last heard</th></tr></thead><tbody>${rows}</tbody></table></div>${note}`;
}

/** The channels table: stored packet counts, and fredd-itc's counters while it reports. */
export function channelsHtml(stats, v) {
  const ch = stats.channels || [];
  if (!ch.length) return `<div class="body"><p class="muted">fredhub heard no messages in this time.</p></div>`;
  const rows = ch.map((c) => {
    const rx = v.receiver ? c.rx : null;
    return `<tr class="row" data-ch="${c.freq_hz}"><td class="c1"><b>${esc(mhz(c.freq_hz))}</b></td>
<td class="num" data-l="Messages per minute">${esc(num(c.per_min, c.per_min < 10 ? 1 : 0))}</td>
<td class="hide-n">${spark(c.series)}</td>
<td class="num" data-l="Towers">${(c.bases || []).length}</td>
${v.receiver ? `<td class="num" data-l="Background noise">${rx?.floor_dbfs != null ? `${esc(num(rx.floor_dbfs, 0))} dBFS` : "—"}</td>
<td class="num" data-l="In use">${pct(rx?.duty)}</td>
<td class="num" data-l="Damaged">${pct(rx?.crc_fail_share, 1)}</td>` : ""}
<td data-l="Last heard">${c.last_ms != null ? esc(fmtHm(c.last_ms)) : "—"}</td></tr>`;
  }).join("");
  const rxHead = v.receiver ? `<th class="num">${term("noise", "Background noise")}</th><th class="num">${term("channel-use", "In use")}</th><th class="num">${term("damaged", "Damaged")}</th>` : "";
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-channels"><thead><tr><th>MHz</th><th class="num">Messages per minute</th><th>Activity</th><th class="num">Towers</th>${rxHead}<th>Last heard</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** The link types table. */
export function typesHtml(stats, v) {
  const lt = [...(stats.link_types || [])].sort((a, b) => b.packets - a.packets);
  if (!lt.length) return `<div class="body"><p class="muted">No messages in this time.</p></div>`;
  const rows = lt.map((t) => {
    const parsed = (PARSED[t.type] || [["Contents unknown", "confirmed"]]).map(([w, c]) => `${esc(w)}${conf(c)}`).join(", ");
    return `<tr class="row" data-type="${t.type}"><td class="mono c1">${esc(t.hex)}</td><td>${esc(TYPE_NAMES[t.type] || (t.name && t.name !== "raw" ? t.name : "Unknown type"))}</td>
<td class="num" data-l="Messages">${int(t.packets)}</td>
<td class="hide-n"><div class="bar"><i style="width:${Math.max(0.5, t.share * 100).toFixed(1)}%"></i></div></td>
<td class="num hide-n">${pct(t.share, 1)}</td>
<td>${parsed}</td><td><a href="#/raw/itc?type=${esc(t.hex)}">Messages →</a></td></tr>`;
  }).join("");
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-types"><thead><tr><th>Code</th><th>Name</th><th class="num">Messages</th><th>Share</th><th class="num"></th><th>What fredhub reads</th><th></th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** The whole page body below the top bar (tiles and sections) for one answer. */
export function pageHtml(stats, v, { now = Date.now(), range = "24h", chartWidth = 1000, open, gapMs } = {}) {
  const r = rangeOf(range);
  const nl = notLiveText(v);
  return `${nl ? `<p class="banner" id="itc-banner">${esc(nl)}</p>` : ""}<div class="stack">
<div class="tiles${staleCls(v)}">${tilesHtml(stats, v, now, gapMs)}</div>
<section class="card" data-sec="traffic"><header>Messages by type${lastTag(v, v.lastMs)} <span class="right muted">Messages in each 10 minutes, last ${esc(rangeLabel(r.hours))}</span></header>
<div class="body${staleCls(v)}">${trafficSvg(trafficModel(stats.series), { width: chartWidth, height: chartWidth < 600 ? 200 : 180 })}${trafficLegend()}</div></section>
<div class="itc-two">
<section class="card" data-sec="bases"><header>Radio towers${lastTag(v, v.lastMs)}</header>${basesHtml(stats, v, now, open)}</section>
<section class="card" data-sec="channels"><header>Channels${lastTag(v, v.lastMs)}${v.receiver && !v.itcLive && stats.receiver?.[0] ? ` <span class="right muted">Last report of the receiver: ${esc(ago(stats.receiver[0].ms, now).toLowerCase())}</span>` : ""}</header>${channelsHtml(stats, v)}</section>
</div>
<section class="card" data-sec="types"><header>Message types${lastTag(v, v.lastMs)}</header><p class="card-intro">Last ${esc(rangeLabel(r.hours))}. The railroads do not publish these types. Some meanings are estimated.</p>${typesHtml(stats, v)}</section>
</div>`;
}
