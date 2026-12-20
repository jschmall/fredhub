// ITC network page (#/itc): pure functions from /api/itc/stats (A8) to HTML, so that the
// node tests can check them (docs/ui-design.md, "ITC network").
//
// Source rule: everything here comes from ITC. While no ITC decoder is live, the page shows the
// last known values greyed, with their time ("ITC not live since …"), and leaves out what only
// means something now: the locomotives now and the packet rate of the last minutes. The
// receiver's own numbers (CRC fails, floor, gate duty, offset) are fredd-itc's last report.

import { esc, num, fmtTime, fmtDateTime, ago, withStation } from "./fmt.js";

const MIN = 60_000;
const H = 60 * MIN;

export const RANGES = [
  { key: "1h", label: "1 h", hours: 1 },
  { key: "24h", label: "24 h", hours: 24 },
  { key: "7d", label: "7 d", hours: 168 },
];
export const rangeOf = (key) => RANGES.find((r) => r.key === key) || RANGES[1];

/** Packet groups of the traffic chart, in stacking order (bottom first). */
export const GROUPS = [
  { key: "cntl", label: "CNTL", types: [0x05], color: "var(--src-itc)" },
  { key: "wayside", label: "wayside (0x33/0x34)", types: [0x33, 0x34], color: "var(--src-eot)" },
  { key: "qstat", label: "QSTAT", types: [0x01], color: "var(--asp-approach)" },
  { key: "other", label: "beacon, TIME, timing, unicast, ACK, ACQ, other", types: null, color: "var(--src-hot)" },
];
const groupOf = (t) => GROUPS.find((g) => g.types?.includes(t)) || GROUPS[GROUPS.length - 1];

/** What each link type carries, with the confidence of the parsing (docs/itc.md, "Link types"). */
export const PARSED = {
  0x01: [["radio IDs", "confirmed"]],
  0x02: [["position, channels", "confirmed"], ["util", "probable"]],
  0x03: [["radio IDs", "probable"]],
  0x04: [["radio IDs", "probable"]],
  0x05: [["radio IDs", "confirmed"]],
  0x06: [["radio ID, UTC time", "probable"]],
  0x07: [["base, sequence", "confirmed"], ["offset, channel", "probable"], ["2 bytes unknown", "unknown"]],
  0x33: [["WIU, devices", "confirmed"], ["aspect names", "inferred"]],
  0x34: [["WIU, devices", "confirmed"], ["aspect names", "inferred"]],
  0x70: [["locomotive addresses", "confirmed"], ["headers", "probable"]],
};
const NAMES = { 0x01: "QSTAT", 0x02: "beacon", 0x03: "ACK", 0x04: "ACQ", 0x05: "CNTL", 0x06: "TIME", 0x07: "base timing", 0x33: "wayside status (HR)", 0x34: "wayside status (FR)", 0x70: "unicast" };

/** A base heard this few times without a beacon is most likely a misread radio ID. */
export const RARE = 10;
/** Receiver offset left after FREDD_PPM that half-rate sync still takes comfortably, Hz. */
export const OFFSET_OK_HZ = 150;

/** ITC channel number (217.5875 MHz + n x 25 kHz) -> "220.1375". */
export const channelMhz = (n) => (n == null ? null : ((217_587_500 + 25_000 * n) / 1e6).toFixed(4));
export const mhz = (hz) => (hz == null ? "—" : (hz / 1e6).toFixed(4));
const pct = (x, d = 0) => (x == null ? "—" : `${num(x * 100, d)}%`);
const int = (n) => (n == null ? "—" : Number(n).toLocaleString("en-US"));
const conf = (c) => (c && c !== "confirmed" ? ` <span class="cf ${esc(c)}">${esc(c)}</span>` : "");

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
    ? `ITC not live since ${fmt(when)}: the last known values, greyed.`
    : "ITC not live: nothing heard yet.";
}

const staleCls = (v) => (v.itcLive ? "" : " stale");
const lastTag = (v, ms) => (v.itcLive || ms == null ? "" : ` <span class="last-known">last known · ${esc(fmtTime(ms, { seconds: false }))}</span>`);

/** Bases worth listing: heard more than RARE times, or with a beacon. Rare ones are counted apart. */
export function splitBases(bases = []) {
  const keep = [], rare = [];
  for (const b of bases) (b.beacon || b.packets > RARE ? keep : rare).push(b);
  keep.sort((a, b) => (b.packets - a.packets) || String(a.base_id).localeCompare(String(b.base_id)));
  return { keep, rare };
}

/** The tiles. Returns HTML; hidden tiles are left out. */
export function tilesHtml(stats, v, now = Date.now()) {
  const rx = (stats.receiver || [])[0] || null;
  const { keep } = splitBases(stats.bases);
  const heard = keep.filter((b) => b.packets > 0);
  const near = heard.filter((b) => b.distance_mi != null && b.distance_mi <= 10).length;
  const ch = stats.channels || [];
  const active = ch.filter((c) => c.packets > 0);
  const tile = (label, big, x = "", cls = "") => `<div class="tile${cls}" data-tile="${esc(label)}"><small>${esc(label)}</small><b>${big}</b><div class="x">${x}</div></div>`;
  const rate = v.now ? stats.recent_per_min : stats.per_min;
  const rateX = [
    rx && v.receiver ? `CRC fail ${pct(rx.packets + rx.crc_fail > 0 ? rx.crc_fail / (rx.packets + rx.crc_fail) : null, 1)}` : null,
    rx && v.receiver ? `gate duty ${pct(rx.gate_duty)}` : null,
    v.now ? "last 10 min" : `over ${esc(rangeLabel(stats.hours))}`,
  ].filter(Boolean).join(" · ");
  const fs = active.map((c) => c.freq_hz).sort((a, b) => a - b);
  const out = [
    tile("Packets / min", esc(num(rate, 0)), rateX),
    tile("Bases heard", String(heard.length), `${near} within 10 mi`),
    tile("Channels active", `${active.length} / ${ch.length}`, fs.length ? `${mhz(fs[0])}–${mhz(fs[fs.length - 1])} MHz` : "none heard"),
  ];
  if (v.now) out.push(tile("Locomotives now", String(stats.locos_now ?? 0), `heard in the last visit gap · <a href="#/equipment/locos">Equipment</a>`));
  if (v.receiver && rx) {
    const off = rx.offset_hz;
    const ok = off == null ? null : Math.abs(off) <= OFFSET_OK_HZ;
    out.push(tile("Receiver offset", off == null ? "—" : `${off > 0 ? "+" : ""}${esc(num(off, 0))} Hz`,
      off == null ? "no beacons yet" : `from ${int(rx.offset_beacons)} beacons · ${ok ? "FREDD_PPM ok" : "check FREDD_PPM"}`,
      ok === false ? " warn" : ""));
  }
  return out.join("");
}

const rangeLabel = (hours) => (hours >= 168 ? "7 d" : `${hours} h`);

/** Packets per 10 min per group, from `series`. */
export function trafficModel(series = []) {
  return series.map((b) => {
    const g = Object.fromEntries(GROUPS.map((x) => [x.key, 0]));
    for (const [hex, n] of Object.entries(b.by_type || {})) g[groupOf(parseInt(hex, 16)).key] += n;
    return { ms: b.ms, ...g, total: b.packets || 0 };
  });
}

/** Stacked area chart of `trafficModel` rows (SVG). */
export function trafficSvg(rows, { width = 1000, height = 180, fmt = (ms) => fmtTime(ms, { seconds: false }) } = {}) {
  const L = 44, R = 6, T = 8, B = 24;
  const w = width - L - R, h = height - T - B;
  if (!rows.length) return `<p class="muted">No packets in this range.</p>`;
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
  return `<svg class="chart itc-traffic" viewBox="0 0 ${width} ${height}" width="100%" role="img" aria-label="Packets per 10 minutes by link type">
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

/** The bases table. */
export function basesHtml(stats, v, now = Date.now()) {
  const { keep, rare } = splitBases(stats.bases);
  if (!keep.length) return `<div class="body"><p class="muted">No base heard in this range.</p></div>`;
  const rows = keep.map((b) => {
    const bc = b.beacon || {};
    const f = bc.last?.fields || {};
    const local = f.local_channel?.v ?? bc.local_channel;
    const util = f.util?.v ?? bc.util_raw;
    const t = b.base_timing?.fields;
    const types = (b.types || []).map((x) => NAMES[x.type] || `0x${x.type.toString(16).padStart(2, "0")}`);
    return `<tr class="row" data-base="${esc(b.base_id)}"><td class="c1 mono" title="${esc(`link types: ${types.join(", ")}`)}"><b>${esc(b.base_id)}</b></td>
<td data-l="ch">${local != null ? esc(channelMhz(local)) : "—"}</td>
<td class="num" data-l="dist">${b.distance_mi != null ? `${esc(num(b.distance_mi, b.distance_mi < 10 ? 1 : 0))} mi` : "—"}</td>
<td class="num" data-l="beacons">${int(b.beacons)}</td>
<td class="hide-n" title="beacon util byte ${util ?? "—"} (probable)">${util != null ? `<div class="bar"><i style="width:${Math.min(100, (util / 255) * 100).toFixed(0)}%"></i></div>` : "—"}</td>
<td data-l="timing">${t ? `offset ${esc(num(t.offset_ms?.v, 0))} ms${conf(t.offset_ms?.c)} · seq ${esc(num(t.seq?.v, 0))}` : "—"}</td>
<td data-l="types" class="hide-n muted">${esc(types.join(", "))}</td>
<td data-l="last" class="${now - (b.last_ms ?? 0) > H ? "muted" : ""}">${b.last_ms != null ? esc(fmtTime(b.last_ms, { seconds: false })) : "—"}</td></tr>`;
  }).join("");
  const note = rare.length ? `<div class="body muted" style="font-size:12px">${rare.length} more base ID${rare.length > 1 ? "s" : ""} heard ${RARE} times or fewer without a beacon (most likely misread radio IDs): ${rare.map((b) => esc(b.base_id)).join(", ")}</div>` : "";
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-bases"><thead><tr><th>Base</th><th>Channel</th><th class="num" title="${esc(withStation("from the station"))}">Distance</th><th class="num">Beacons</th><th>Utilisation <span class="cf probable">probable</span></th><th>Base timing</th><th>Link types</th><th>Last</th></tr></thead><tbody>${rows}</tbody></table></div>${note}`;
}

/** The channels table: stored packet counts, and fredd-itc's counters while it reports. */
export function channelsHtml(stats, v) {
  const ch = stats.channels || [];
  if (!ch.length) return `<div class="body"><p class="muted">No channel heard in this range.</p></div>`;
  const rows = ch.map((c) => {
    const rx = v.receiver ? c.rx : null;
    return `<tr class="row" data-ch="${c.freq_hz}"><td class="c1"><b>${esc(mhz(c.freq_hz))}</b></td>
<td class="num" data-l="pkts/min">${esc(num(c.per_min, c.per_min < 10 ? 1 : 0))}</td>
<td class="hide-n">${spark(c.series)}</td>
<td class="num" data-l="bases">${(c.bases || []).length}</td>
${v.receiver ? `<td class="num" data-l="floor">${rx?.floor_dbfs != null ? `${esc(num(rx.floor_dbfs, 0))} dBFS` : "—"}</td>
<td class="num" data-l="gate">${pct(rx?.duty)}</td>
<td class="num" data-l="CRC fail">${pct(rx?.crc_fail_share, 1)}</td>` : ""}
<td data-l="last">${c.last_ms != null ? esc(fmtTime(c.last_ms, { seconds: false })) : "—"}</td></tr>`;
  }).join("");
  const rxHead = v.receiver ? `<th class="num">Floor</th><th class="num">Gate duty</th><th class="num">CRC fail</th>` : "";
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-channels"><thead><tr><th>MHz</th><th class="num">Pkts / min</th><th>Over the range</th><th class="num">Bases</th>${rxHead}<th>Last</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** The link types table. */
export function typesHtml(stats, v) {
  const lt = [...(stats.link_types || [])].sort((a, b) => b.packets - a.packets);
  if (!lt.length) return `<div class="body"><p class="muted">No packets in this range.</p></div>`;
  const rows = lt.map((t) => {
    const parsed = (PARSED[t.type] || [["raw bytes only", "unknown"]]).map(([w, c]) => `${esc(w)}${conf(c)}`).join(" · ");
    return `<tr class="row" data-type="${t.type}"><td class="mono c1">${esc(t.hex)}</td><td>${esc(NAMES[t.type] || t.name)}</td>
<td class="num" data-l="n">${int(t.packets)}</td>
<td class="hide-n"><div class="bar"><i style="width:${Math.max(0.5, t.share * 100).toFixed(1)}%"></i></div></td>
<td class="num hide-n">${pct(t.share, 1)}</td>
<td>${parsed}</td><td><a href="#/raw/itc?type=${esc(t.hex)}">packets →</a></td></tr>`;
  }).join("");
  return `<div class="scroll${staleCls(v)}"><table class="cards itc-types"><thead><tr><th>Type</th><th>Name</th><th class="num">Packets</th><th>Share</th><th class="num"></th><th>Parsed</th><th></th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** The whole page body below the top bar (tiles and sections) for one answer. */
export function pageHtml(stats, v, { now = Date.now(), range = "24h", chartWidth = 1000 } = {}) {
  const r = rangeOf(range);
  const nl = notLiveText(v);
  return `${nl ? `<p class="banner" id="itc-banner">${esc(nl)}</p>` : ""}<div class="stack">
<div class="tiles${staleCls(v)}">${tilesHtml(stats, v, now)}</div>
<section class="card" data-sec="traffic"><header>Traffic by link type${lastTag(v, v.lastMs)} <span class="right muted">packets per 10 min, stacked · ${esc(r.label)}</span></header>
<div class="body${staleCls(v)}">${trafficSvg(trafficModel(stats.series), { width: chartWidth, height: chartWidth < 600 ? 200 : 180 })}${trafficLegend()}</div></section>
<div class="itc-two">
<section class="card" data-sec="bases"><header>Bases${lastTag(v, v.lastMs)} <span class="right muted">from beacons and the packets that name them</span></header>${basesHtml(stats, v, now)}</section>
<section class="card" data-sec="channels"><header>Channels${lastTag(v, v.lastMs)} <span class="right muted">${(stats.channels || []).length} heard${v.receiver && !v.itcLive && stats.receiver?.[0] ? ` · fredd-itc's last report ${esc(ago(stats.receiver[0].ms, now))}` : ""}</span></header>${channelsHtml(stats, v)}</section>
</div>
<section class="card" data-sec="types"><header>Link types${lastTag(v, v.lastMs)} <span class="right muted">${esc(r.label)} · what the parser reads, with its confidence (docs/itc.md)</span></header>${typesHtml(stats, v)}</section>
</div>`;
}
