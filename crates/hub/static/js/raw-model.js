// Raw data page (#/raw/{kind}): tabs, filters, rows and the live tail's throttle
// (docs/ui-design.md, "Raw data"). Pure: no DOM, no fetch; tested with node
// (js-tests/raw.test.mjs).
//
// Stored rows come from GET /api/raw/{kind} (newest first, paged by id with `before`). The live
// tail is off by default; turned on, EOT, HOT, DPU and probe rows come from the main socket
// and ITC packets from a second socket with `topics=itc_packet` and the page's type and
// channel, so the hub sends only what the page shows. The tail is throttled: at most `rate`
// rows a second reach the table, the rest are counted as skipped, so a busy ITC channel
// cannot freeze the browser.
//
// The hide rule (the group rule of 0.15.0): a source's tab is shown while that decoder is live
// or while something of it is stored; the tail of a decoder that is not live is not offered.

import { esc, num, fmtTime, fmtDateTime, srcChip } from "./fmt.js";
import { aspectHtml, switchHtml } from "./waysides-model.js";

/** The tabs, in order. `src`: the decoder whose live state counts (probes: none). */
export const TABS = [
  { kind: "eot", label: "EOT frames", src: "eot" },
  { kind: "hot", label: "HOT frames", src: "hot" },
  { kind: "dpu", label: "DPU messages", src: "dpu" },
  { kind: "itc", label: "ITC packets", src: "itc" },
  { kind: "probe", label: "Probes", src: null },
];

/** ITC link-type filter buttons: label -> the `type` query value. */
export const ITC_TYPES = [
  { key: "", label: "All" },
  { key: "wayside", label: "Wayside" },
  { key: "0x70", label: "Unicast" },
  { key: "0x02", label: "Beacon" },
  { key: "0x05", label: "CNTL" },
  { key: "0x01", label: "QSTAT" },
  { key: "0x03", label: "ACK" },
];

/** Query keys each kind takes (as GET /api/raw/{kind}). */
export const FILTERS = {
  eot: ["unit", "pass", "since", "until"],
  hot: ["unit", "pass", "since", "until"],
  dpu: ["train", "addr", "channel", "since", "until"],
  itc: ["type", "channel", "id", "since", "until"],
  probe: ["unit", "channel", "since", "until"],
};

/** Rows of one page. */
export const PAGE = 100;
/** Rows kept on screen while the tail runs (older ones drop off the bottom). */
export const TAIL_KEEP = 300;

/**
 * The tabs shown: a source's tab while it is live or has stored rows; probes while probe frames
 * are stored or a decoder has probe channels. The tab in the route is always shown.
 */
export function tabsShown(src, stored = {}, { probing = false, current = null } = {}) {
  return TABS.filter((t) => t.kind === current
    || (t.src ? src.isLive(t.src) || (stored[t.kind] || 0) > 0 : probing || (stored.probe || 0) > 0));
}

/** The kind of a route, `eot` when unknown. */
export const kindOf = (k) => (TABS.some((t) => t.kind === k) ? k : "eot");

/** Page state from the route's query: the filters this kind takes, as strings. */
export function stateFromQuery(kind, q = {}) {
  const k = kindOf(kind);
  const f = {};
  for (const key of FILTERS[k]) if (q[key] != null && String(q[key]).trim() !== "") f[key] = String(q[key]).trim();
  if (f.type) f.type = normType(f.type);
  // DPU: the list of DPU trains instead of the messages (the page before 0.20.0 at #/dpu)
  const by = k === "dpu" && q.by === "train" && !f.train ? "train" : null;
  return { kind: k, f, by };
}

/** "5", "0x5", "0X05" -> "0x05"; names and "wayside" stay as given (lower case). */
export function normType(t) {
  const s = String(t).trim().toLowerCase();
  const n = /^0x[0-9a-f]+$/.test(s) ? parseInt(s, 16) : /^\d+$/.test(s) ? +s : null;
  return n == null ? s : `0x${n.toString(16).padStart(2, "0")}`;
}

/** The route hash of a state. */
export function hashOf(st) {
  const p = new URLSearchParams();
  if (st.by) p.set("by", st.by);
  for (const key of FILTERS[st.kind]) if (st.f[key]) p.set(key, st.f[key]);
  const qs = p.toString();
  return `#/raw/${st.kind}${qs ? `?${qs}` : ""}`;
}

/** The API path of one page (`before`: the previous page's `next_before`). */
export function apiPath(st, before = null, limit = PAGE) {
  const p = new URLSearchParams();
  for (const key of FILTERS[st.kind]) if (st.f[key]) p.set(key, st.f[key]);
  if (before != null) p.set("before", before);
  p.set("limit", limit);
  return `api/raw/${st.kind}?${p}`;
}

/** The query of the ITC tail socket (`/api/live?…`): the topic with the page's type and channel. */
export function tailQuery(st) {
  const p = new URLSearchParams({ topics: "itc_packet" });
  if (st.f.type) p.set("type", st.f.type);
  if (st.f.channel) p.set("channel", st.f.channel);
  return p.toString();
}

/** Whether the tail is offered: the tab's decoder is live (probes: any EOT or HOT decoder). */
export const tailOffered = (st, src) => (st.kind === "probe" ? src.isLive("eot") || src.isLive("hot") : src.isLive(TABS.find((t) => t.kind === st.kind).src));

/** A channel filter as Hz (MHz with a point, Hz, or an ITC channel number), else null. */
export function channelHz(s) {
  if (s == null || s === "") return null;
  const t = String(s).trim();
  if (t.includes(".")) return Math.round(+t * 1e6) || null;
  const n = +t;
  if (!Number.isInteger(n)) return null;
  return n < 1000 ? 217_587_500 + 25_000 * n : n;
}

/** A live message of the main socket as a row of `kind` (or null when it is not one). */
export function liveRow(kind, m) {
  if (kind === "eot" || kind === "hot") return m?.msg?.type === kind && m.id != null ? m : null;
  if (kind === "dpu" && m?.kind === "dpu") {
    const d = m.msg?.dpu || {};
    return { id: null, ts_ms: m.ts_ms, addr: d.addr, role: d.role, kind: d.kind, freq_hz: m.msg?.freq_hz, train_key: d.train_key, msg: m.msg };
  }
  if (kind === "probe" && m?.kind === "probe") return { ...m.msg, ts_ms: m.ts_ms, id: null };
  if (kind === "itc" && m?.kind === "itc_packet") return { ...m.msg, ts_ms: m.ts_ms ?? m.msg?.ts_ms };
  return null;
}

/** Whether a live row passes the page's filters (the ones the hub does not apply to the tail). */
export function matches(st, r, { trainKey = null } = {}) {
  const f = st.f;
  if (f.since && r.ts_ms < +f.since) return false;
  if (f.until) return false; // a range that ends: nothing new can fall in it
  if (st.kind === "eot" || st.kind === "hot") {
    if (f.unit && String(r.unit_addr) !== f.unit) return false;
    if (f.pass && String(r.pass_id) !== f.pass) return false;
  }
  if (st.kind === "probe") {
    const u = r[r.probe_as || "eot"]?.unit_addr;
    if (f.unit && String(u) !== f.unit) return false;
    if (f.channel && r.freq_hz !== channelHz(f.channel)) return false;
  }
  if (st.kind === "dpu") {
    if (f.addr && String(r.addr || "").toLowerCase() !== f.addr.toLowerCase()) return false;
    if (f.channel && r.freq_hz !== channelHz(f.channel)) return false;
    if (f.train && (!trainKey || `${r.freq_hz}:${r.train_key}` !== trainKey)) return false;
  }
  if (st.kind === "itc") {
    // type and channel: the hub filters the topic; the id search is ours
    if (f.id && !String(r.payload || "").toLowerCase().includes(f.id.toLowerCase())) return false;
  }
  return true;
}

/**
 * The tail's throttle: a token bucket of `rate` rows a second (at most `burst` at once) over a
 * queue of at most `queueMax` rows; older queued rows are dropped and counted as skipped.
 * `take(now)` returns the rows to add now, oldest first.
 */
export function createThrottle({ rate = 10, burst = 10, queueMax = 50 } = {}) {
  let tokens = burst, last = null, queue = [], skipped = 0;
  return {
    push(row) {
      queue.push(row);
      if (queue.length > queueMax) {
        skipped += queue.length - queueMax;
        queue.splice(0, queue.length - queueMax);
      }
    },
    take(now) {
      if (last != null) tokens = Math.min(burst, tokens + ((now - last) * rate) / 1000);
      last = now;
      const n = Math.min(queue.length, Math.floor(tokens));
      tokens -= n;
      return queue.splice(0, n);
    },
    /** Drop what is queued (pause): counted as skipped. */
    clear() { skipped += queue.length; queue = []; },
    skipped: () => skipped,
    pending: () => queue.length,
    resetSkipped() { skipped = 0; },
  };
}

// ------------------------------------------------------------------ rows

const MHZ = (hz, d = 4) => (hz == null ? "—" : (hz / 1e6).toFixed(d));
const hx = (v) => (v == null ? "—" : `0x${Number(v).toString(16).padStart(2, "0")}`);
const tms = (ms) => esc(fmtTime(ms)) + `<span class="faint">.${String(ms % 1000).padStart(3, "0")}</span>`;
const sig = (m) => [m.level_dbfs != null ? `${num(m.level_dbfs, 1)} dB` : null, m.rf_dbfs != null ? `RF ${num(m.rf_dbfs, 1)}` : null,
  m.freq_offset_hz != null ? `${m.freq_offset_hz > 0 ? "+" : ""}${num(m.freq_offset_hz, 0)} Hz` : null].filter(Boolean).join(" · ") || "—";
const BATT = { ok: "ok", low: "warn", very_low: "bad" };
const HOT_CMD = { status_request: "status request", emergency: "EMERGENCY brake", unknown: "unknown command" };

/** EOT frames grouped into radio bursts (a gap of more than 5 s or another unit starts one). */
export function bursts(frames, gapMs = 5000) {
  const out = [];
  for (const f of frames) {
    const cur = out[out.length - 1];
    const prev = cur?.frames[cur.frames.length - 1];
    if (cur && prev.unit_addr === f.unit_addr && Math.abs(prev.ts_ms - f.ts_ms) <= gapMs) cur.frames.push(f);
    else out.push({ key: `${f.unit_addr}:${f.id}`, unit: f.unit_addr, frames: [f] });
  }
  return out;
}

function eotCells(f) {
  const e = f.msg?.eot || {};
  return `<td class="num" data-l="BP">${esc(e.pressure_psig ?? "—")} psi</td><td data-l="moving">${e.motion ? "moving" : "—"}</td>`
    + `<td data-l="marker">${e.marker_light ? "marker" : "—"}</td><td class="${BATT[e.battery_cond] || "muted"}" data-l="battery">${esc(String(e.battery_cond ?? "—").replace(/_/g, " "))}</td>`
    + `<td data-l="arm" class="hide-n">${esc(e.arm_status ?? "—")}</td>`;
}

/** EOT rows: one per burst, its frames folded under it (open with `open` holding the burst key). */
export function eotRowsHtml(frames, { open = new Set(), fresh = new Set() } = {}) {
  return bursts(frames).map((b) => {
    const f = b.frames[0], o = open.has(b.key), n = b.frames.length;
    const fixed = b.frames.filter((x) => x.msg?.bch_corrected).length;
    const head = `<tr class="row burst${fresh.has(f.id) ? " new" : ""}" data-burst="${esc(b.key)}"><td class="c1 mono"><span class="tog">${o ? "▾" : "▸"}</span> ${tms(f.ts_ms)}</td>`
      + `<td data-l="unit"><a href="#/eot/${esc(b.unit)}">${esc(b.unit)}</a></td>${eotCells(f)}`
      + `<td class="num" data-l="signal">${esc(sig(f.msg || {}))}</td><td data-l="frames">${n} frame${n === 1 ? "" : "s"}${fixed ? ` <span class="muted">· ${fixed} BCH-fixed</span>` : ""}</td>`
      + `<td data-l="pass" class="hide-n"><a href="#/raw/eot?pass=${esc(f.pass_id)}">#${esc(f.pass_id)}</a></td></tr>`;
    if (!o) return head;
    return head + b.frames.map((x) => `<tr class="row sub"><td class="c1 mono">${tms(x.ts_ms)}</td><td></td>${eotCells(x)}`
      + `<td class="num" data-l="signal">${esc(sig(x.msg || {}))}</td><td class="muted mono" data-l="raw" title="raw bits">${x.msg?.bch_corrected ? `BCH fixed ${esc(x.msg.bch_corrected)} · ` : ""}${esc(x.msg?.raw ?? "")}</td><td class="hide-n"></td></tr>`).join("");
  }).join("");
}

export const EOT_HEAD = `<tr><th>Time</th><th>Unit</th><th class="num">Brake pipe</th><th>Motion</th><th>Marker</th><th>Battery</th><th class="hide-n">Arm</th><th class="num">Signal</th><th>Frames</th><th class="hide-n">Pass</th></tr>`;

export function hotRowHtml(f, fresh = false) {
  const h = f.msg?.hot || {};
  const em = h.command === "emergency";
  const code = h.command === "unknown" ? ` ${hx(h.command_code)}` : "";
  return `<tr class="row${fresh ? " new" : ""}"><td class="c1 mono">${tms(f.ts_ms)}</td><td data-l="unit"><a href="#/eot/${esc(f.unit_addr)}">${esc(f.unit_addr)}</a></td>`
    + `<td data-l="command" class="${em ? "bad" : ""}">${esc(HOT_CMD[h.command] || h.command || "—")}${esc(code)}</td>`
    + `<td data-l="parity" class="${h.parity_ok === false ? "warn" : ""}">${h.parity_ok === false ? "failed" : "ok"}</td>`
    + `<td class="num" data-l="signal">${esc(sig(f.msg || {}))}</td><td class="muted mono hide-n" data-l="code">code ${hx(h.command_code)} · header ${esc(h.header ?? "?")}${f.msg?.bch_corrected ? ` · BCH fixed ${esc(f.msg.bch_corrected)}` : ""}</td>`
    + `<td data-l="pass" class="hide-n"><a href="#/raw/eot?pass=${esc(f.pass_id)}">#${esc(f.pass_id)}</a></td></tr>`;
}
export const HOT_HEAD = `<tr><th>Time</th><th>Unit addressed</th><th>Command</th><th>Parity</th><th class="num">Signal</th><th class="hide-n">Codes</th><th class="hide-n">Pass</th></tr>`;

const dpuWord = (v, raw) => (v ? esc(String(v).replace("dynamic_setup", "dynamic set-up")) : raw == null ? "—" : `<span class="cf unknown">${hx(raw)}</span>`);

/** One DPU message's content in words (the values have no verified unit beyond these). */
export function dpuText(d = {}) {
  if (d.command) {
    const c = d.command;
    return `throttle ${dpuWord(c.throttle, c.throttle_raw)} · lead ${dpuWord(c.lead_mode, c.lead_mode_raw)} · automatic brake ${c.auto_brake_psi ? `${esc(num(c.auto_brake_psi, 1))} psi reduction` : "released"}`;
  }
  if (d.status) {
    const s = d.status;
    return `throttle ${dpuWord(s.throttle, s.throttle_raw)} · ${dpuWord(s.mode, s.mode_raw)} · BP ${esc(num(s.brake_pipe_psi, 1))} · ER ${esc(num(s.equalizing_psi, 1))} · BC ${esc(num(s.brake_cylinder_psi, 1))} · MR ${esc(num(s.main_reservoir_psi, 0))} psi`;
  }
  return `<span class="muted">${esc(d.kind || "")}</span>`;
}

export function dpuRowHtml(r, fresh = false) {
  const m = r.msg || {};
  return `<tr class="row${fresh ? " new" : ""}"><td class="c1 mono">${tms(r.ts_ms)}</td><td class="num" data-l="MHz">${esc(MHZ(r.freq_hz, 3))}</td>`
    + `<td data-l="from">${esc(r.role || "")} <span class="mono" title="radio address, not a road number">${esc(r.addr || "")}</span></td>`
    + `<td data-l="kind">${esc(r.kind || "")}${m.corrected ? ` <span class="muted">· ${esc(m.corrected)} repaired</span>` : ""}</td>`
    + `<td class="c1" data-l="content">${dpuText(m.dpu)}</td><td class="num hide-n" data-l="signal">${esc(sig(m))}</td>`
    + `<td class="mono muted hide-n" data-l="raw">${esc(m.raw ?? "")}</td></tr>`;
}
export const DPU_HEAD = `<tr><th>Time</th><th class="num">MHz</th><th>From</th><th>Kind</th><th>Content</th><th class="num hide-n">Signal</th><th class="hide-n">Message</th></tr>`;

export function probeRowHtml(r, fresh = false) {
  const k = r.probe_as || "eot", f = r[k] || {};
  const what = k === "hot" ? `HOT ${esc(HOT_CMD[f.command] || f.command || "")}` : `EOT ${esc(f.pressure_psig ?? "?")} psi${f.motion ? " · moving" : ""}`;
  return `<tr class="row${fresh ? " new" : ""}"><td class="c1 mono">${tms(r.ts_ms)}</td><td class="num" data-l="MHz">${esc(MHZ(r.freq_hz))}</td>`
    + `<td data-l="framing">${esc(k.toUpperCase())}${r.inverted ? " (mark/space swapped)" : ""}</td><td data-l="unit">${esc(f.unit_addr ?? "—")}</td>`
    + `<td data-l="fields">${what}</td><td class="num" data-l="signal">${esc(sig(r))}</td><td class="mono muted hide-n">${esc(r.raw ?? "")}</td></tr>`;
}
export const PROBE_HEAD = `<tr><th>Time</th><th class="num">MHz</th><th>Framing</th><th>Unit</th><th>Fields (as decoded)</th><th class="num">Signal</th><th class="hide-n">Raw</th></tr>`;

const v = (x) => (x && typeof x === "object" && "v" in x ? x.v : x);
const conf = (x) => (x && typeof x === "object" && x.c && x.c !== "confirmed" ? ` <span class="cf ${esc(x.c)}">${esc(x.c)}</span>` : "");
const ids = (f) => (v(f?.radios) || []).map((r) => r.id);

/** One line about an ITC packet: wayside address and aspects, unicast src → dst, beacon base and channel… */
export function itcSummary(p) {
  const f = p.fields || {};
  switch (f.kind) {
    case "wayside": {
      const devs = (v(f.devices) || []).map((d) => (d.device === "switch"
        ? switchHtml({ state: v(d.state), bits: d.bits })
        : aspectHtml({ code: d.code, aspect: v(d.reading), c: d.reading?.c }))).join(" ");
      return `<span class="mono">${esc(v(f.address))}</span> ${devs}`;
    }
    case "unicast": {
      const lo = v(f.loco);
      const road = lo ? ` · <span class="road"><span class="rr">${esc(String(lo.railroad || "").toUpperCase())}</span>${esc(lo.number)}</span>${conf(f.loco)}` : "";
      return `<span class="mono">${esc(v(f.src))} → ${esc(v(f.dst))}</span>${road}`;
    }
    case "beacon":
      return `base <span class="mono">${esc(v(f.base_id))}</span> · ch ${esc(v(f.local_channel))} · util ${esc(Math.round((v(f.util) / 255) * 100))}%${conf(f.util)}`;
    case "base_timing":
      return `base <span class="mono">${esc(v(f.base_id))}</span> · seq ${esc(v(f.seq))} · offset ${esc(v(f.offset_ms))} ms${conf(f.offset_ms)}`;
    case "time":
      return `<span class="mono">${esc(v(f.radio))}</span> · ${esc(v(f.utc))}${conf(f.utc)}`;
    case "cntl": case "qstat": case "ack": case "acq": {
      const r = ids(f);
      return r.length ? `<span class="mono">${esc(r[0])}</span>${r.length > 1 ? ` · names <span class="mono">${esc(r.slice(1).join(", "))}</span>` : ""}${conf(f.radios)}` : `<span class="muted">no radio IDs</span>`;
    }
    default:
      return `<span class="cf unknown">unknown type · ${esc(p.len)} bytes raw</span>`;
  }
}

/** The payload as hex pairs, radio IDs and the unicast address in bold. */
export function payloadHex(p) {
  const hex = String(p.payload || "");
  const bytes = hex.match(/../g) || [];
  const mark = new Set();
  const f = p.fields || {};
  for (const r of v(f.radios) || []) for (let i = 0; i < 3; i++) mark.add(r.offset + i);
  for (const a of v(f.addresses) || []) for (let i = 0; i < String(a.text || "").length; i++) mark.add(a.offset + i);
  return bytes.map((b, i) => (mark.has(i) ? `<b>${b}</b>` : b)).join(" ");
}

/** The parsed fields of a packet as rows of a list (value and confidence). */
export function fieldsHtml(f = {}) {
  const out = [];
  for (const [k, x] of Object.entries(f)) {
    if (k === "kind" || x == null) continue;
    const val = v(x);
    const text = Array.isArray(val) ? val.map((e) => (typeof e === "object" ? (e.id ?? e.text ?? JSON.stringify(e)) : e)).join(", ") : typeof val === "object" ? JSON.stringify(val) : String(val);
    out.push(`<dt>${esc(k.replace(/_/g, " "))}</dt><dd class="mono">${esc(text)}${conf(x)}</dd>`);
  }
  return out.join("");
}

export function itcRowHtml(p, { open = false, fresh = false } = {}) {
  const name = p.link_type_name && p.link_type_name !== "raw" ? `<b>${esc(p.link_type_name.replace("_", " "))}</b> ` : "";
  const key = p.id ?? `t${p.ts_ms}`;
  const row = `<tr class="row${fresh ? " new" : ""}${open ? " open" : ""}" data-pk="${esc(key)}"><td class="c1 mono">${tms(p.ts_ms)}</td>`
    + `<td class="num" data-l="MHz">${esc(MHZ(p.channel_hz))}</td><td data-l="rate">${esc(p.mode || "")}</td>`
    + `<td data-l="type">${name}${hx(p.link_type)}</td><td class="c1">${itcSummary(p)}</td>`
    + `<td class="num hide-n">${esc(num(p.level_dbfs, 0))}</td><td class="num hide-n">${p.freq_offset_hz == null ? "—" : `${p.freq_offset_hz > 0 ? "+" : ""}${esc(num(p.freq_offset_hz, 0))}`}</td>`
    + `<td class="num hide-n">${esc(p.rs_corrected ?? "—")}</td></tr>`;
  if (!open) return row;
  return row + `<tr class="detail"><td colspan="8"><dl class="kv">${fieldsHtml(p.fields)}
<dt>Payload</dt><dd class="hex mono">${payloadHex(p)}</dd>
<dt>Decoder</dt><dd>length ${esc(p.len)} · header errors ${esc(p.header_errors ?? "—")} · sync errors ${esc(p.sync_errors ?? "—")} · RS corrected ${esc(p.rs_corrected ?? 0)} (${esc((p.rs || []).join(" "))})${p.id != null ? ` · id ${esc(p.id)}` : ""}</dd></dl></td></tr>`;
}
export const ITC_HEAD = `<tr><th>Time</th><th class="num">MHz</th><th>Rate</th><th>Type</th><th>Summary</th><th class="num hide-n">Level</th><th class="num hide-n">Offset</th><th class="num hide-n">RS</th></tr>`;

/** The table head of a kind. */
export const HEADS = { eot: EOT_HEAD, hot: HOT_HEAD, dpu: DPU_HEAD, itc: ITC_HEAD, probe: PROBE_HEAD };

/** Rows of a kind. `opts.open`: the open bursts / packets; `opts.fresh`: ids just added by the tail. */
export function rowsHtml(kind, rows, { open = new Set(), fresh = new Set() } = {}) {
  if (kind === "eot") return eotRowsHtml(rows, { open, fresh });
  const f = (r) => fresh.has(r.id ?? `t${r.ts_ms}`);
  if (kind === "hot") return rows.map((r) => hotRowHtml(r, f(r))).join("");
  if (kind === "dpu") return rows.map((r) => dpuRowHtml(r, f(r))).join("");
  if (kind === "probe") return rows.map((r) => probeRowHtml(r, f(r))).join("");
  return rows.map((r) => itcRowHtml(r, { open: open.has(String(r.id ?? `t${r.ts_ms}`)), fresh: f(r) })).join("");
}

/** The words for the active filters ("unit 12345 · pass #7"), for the filter line. */
export function filterText(st) {
  const f = st.f, p = [];
  if (f.unit) p.push(`unit ${esc(f.unit)}`);
  if (f.pass) p.push(`pass #${esc(f.pass)}`);
  if (f.train) p.push(`DPU train #${esc(f.train)}`);
  if (f.addr) p.push(`address ${esc(f.addr)}`);
  if (f.channel) p.push(`${esc(MHZ(channelHz(f.channel)))} MHz`);
  if (f.since) p.push(`since ${esc(fmtDateTime(+f.since))}`);
  if (f.until) p.push(`until ${esc(fmtDateTime(+f.until))}`);
  return p.join(" · ");
}

/** The tab bar. */
export function tabsHtml(tabs, st, src) {
  return `<nav class="tabs" role="tablist">${tabs.map((t) => `<a href="#/raw/${t.kind}" role="tab" data-kind="${t.kind}"${t.kind === st.kind ? ` class="on" aria-selected="true"` : ""}>${esc(t.label)}${t.src ? ` ${srcChip(t.src, src.isLive(t.src))}` : ""}</a>`).join("")}</nav>`;
}

/** The empty-table text of a kind. */
export const EMPTY = {
  eot: "No EOT frames stored for these filters.",
  hot: "No HOT frames stored for these filters (fredd needs FREDD_PROTOCOLS with hot).",
  dpu: "No DPU messages stored for these filters (fredd needs FREDD_DPU).",
  itc: "No ITC packets stored for these filters.",
  probe: "No probe frames stored (fredd needs FREDD_PROBE).",
};

/** DPU trains (GET /api/dpu): one row each, linked to the joined record and to its messages. */
export function dpuTrainsHtml(trains = []) {
  if (!trains.length) return `<div class="body muted">No distributed power trains in the last 7 days.</div>`;
  const addrs = (t, role) => (t.units || []).filter((u) => u.role === role).map((u) => `<span class="mono">${esc(u.addr)}</span>`).join(", ") || `<span class="muted">not heard</span>`;
  const n = (t, role) => (t.units || []).filter((u) => u.role === role).reduce((a, u) => a + (u.messages || 0), 0);
  return `<div class="scroll"><table class="cards"><thead><tr><th>Last heard</th><th class="num">MHz</th><th>Lead → remote (radio address)</th><th class="num">Messages (lead / remote)</th><th></th></tr></thead><tbody>${trains.map((t) => `<tr class="row"><td class="c1 mono">${esc(fmtDateTime(t.end_ms))}</td>`
    + `<td class="num" data-l="MHz">${esc(MHZ(t.freq_hz, 3))}</td><td data-l="units">${addrs(t, "lead")} → ${addrs(t, "remote")}</td>`
    + `<td class="num" data-l="msgs">${n(t, "lead")} / ${n(t, "remote")}</td>`
    + `<td data-l="open"><a href="#/dpu/${esc(t.id)}">train</a> · <a href="#/raw/dpu?train=${esc(t.id)}">messages</a></td></tr>`).join("")}</tbody></table></div>`;
}
