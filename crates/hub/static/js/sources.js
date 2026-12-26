// Which decoders are live, and what that means for the pages: the owner's hide rule in one place
// (docs/technical/web-ui.md, "The source rule"). Pages ask `isLive("itc")`, `fullView()` or
// `visible(["itc", "eot"])` instead of reading /api/config themselves.
//
// State comes from /api/config (`sources`, `dpu_bands`, `source_live_ms`, `now_ms`) at start and
// every 30 s, and from each `decoder` event on the live socket; a tick re-evaluates it, so a
// decoder that goes silent counts as not live once its last stats are older than the window
// (5 minutes), and the layout does not jump on a short gap. Pure: no DOM, testable with node.

import { RECEIVERS, cap, count, rxName } from "./words.js";

export const MAIN = ["eot", "hot", "itc"]; // full view needs all three
export const ALL = ["eot", "hot", "dpu", "itc"];
const RX = (k) => `the ${RECEIVERS[k].rx}`;
const list = (a) => (a.length < 2 ? a.join("") : `${a.slice(0, -1).join(", ")} and ${a.at(-1)}`);

/** Source of a stats message's channel: eot, hot, itc, dpu (dpu-457925000), else null (probes). */
export function sourceOf(channel) {
  const ch = String(channel || "");
  if (ch.startsWith("dpu-")) return "dpu";
  return ["eot", "hot", "itc"].includes(ch) ? ch : null;
}

/** DPU band of a channel: dpu-457925000 -> "457". */
export const dpuBand = (channel) => (String(channel || "").startsWith("dpu-") ? String(channel).slice(4, 7) : null);

function evaluate(s, now) {
  const t = now + s.skew; // in the hub's clock
  const live = {};
  for (const k of ALL) {
    const e = s.src[k];
    const on = e.last_ms != null && t - e.last_ms < s.liveMs;
    if (e.live !== on) {
      // went silent when the stats grew too old; came back with the stats that brought it back
      e.since_ms = on ? e.last_ms : e.last_ms != null ? e.last_ms + s.liveMs : e.since_ms;
      e.live = on;
    }
    live[k] = on;
  }
  for (const b of Object.values(s.bands)) b.live = b.last_ms != null && t - b.last_ms < s.liveMs;
  s.mode = MAIN.every((k) => live[k]) ? "full" : "table";
  return s;
}

/** State from an /api/config response, received at browser time `now`. */
export function fromConfig(cfg, now = Date.now()) {
  const src = {};
  for (const k of ALL) {
    const e = cfg?.sources?.[k] || {};
    src[k] = { live: !!e.live, last_ms: e.last_ms ?? null, since_ms: e.since_ms ?? null, seen: e.seen !== false };
  }
  const bands = {};
  for (const [b, e] of Object.entries(cfg?.dpu_bands || {})) bands[b] = { live: !!e.live, last_ms: e.last_ms ?? null };
  const s = { src, bands, liveMs: cfg?.source_live_ms || 300000, skew: cfg?.now_ms ? cfg.now_ms - now : 0, mode: "table" };
  // trust the hub's verdict at the moment it was given, then let time move on
  for (const k of ALL) src[k].live = !!cfg?.sources?.[k]?.live;
  return evaluate(s, now);
}

/** A `decoder` event from the live socket ({ received_ms, stats }). */
export function applyDecoder(s, m, now = Date.now()) {
  const st = m?.stats || {};
  const k = sourceOf(st.channel);
  if (!k || st.enabled === false) return s;
  const ms = m.received_ms ?? now + s.skew;
  if (s.src[k].last_ms == null || ms > s.src[k].last_ms) s.src[k].last_ms = ms;
  const b = dpuBand(st.channel);
  if (b) {
    s.bands[b] ||= { live: false, last_ms: null };
    if (s.bands[b].last_ms == null || ms > s.bands[b].last_ms) s.bands[b].last_ms = ms;
  }
  return evaluate(s, now);
}

/** Re-evaluate with the time moving on. */
export const tick = (s, now = Date.now()) => evaluate(s, now);

export const isLive = (s, k) => !!s?.src?.[k]?.live;

/** Full view (map, line diagram, positions): ITC, EOT and HOT all live. */
export const fullView = (s) => s?.mode === "full";

/**
 * The hide rule. A field that needs these sources is shown only while all of them are live;
 * `past: true` (a record from the past, the Trains list, a Train page) shows what was recorded
 * anyway, with the chip of a decoder that is down now drawn dashed (see `chipLive`).
 */
export const visible = (s, needs, { past = false } = {}) => past || [].concat(needs).every((k) => isLive(s, k));

/** Draw this source's chip solid (true) or dashed (false). */
export const chipLive = (s, k) => isLive(s, k);

/** Main sources that are not live now, in a fixed order. */
export const down = (s) => MAIN.filter((k) => !isLive(s, k));

/** This receiver sent a report or a message at some time. False: nobody set it up yet (hubs before `seen` do not tell: true). */
export const isSeen = (s, k) => s.src[k].seen || s.src[k].last_ms != null;

/** A new installation: no receiver ever sent something. */
export const noneSeen = (s) => ALL.every((k) => !isSeen(s, k));

/** Receivers that worked before and send no report now: of the main three, and DPU when it reported since the hub started. */
export const silent = (s) => ALL.filter((k) => !isLive(s, k) && (MAIN.includes(k) ? isSeen(s, k) : s.src[k].last_ms != null));

/** Why a page leaves out the values of these receivers: they stopped, or nobody set them up. */
export function whyOff(s, keys) {
  const stopped = keys.filter((k) => isSeen(s, k)), many = (stopped.length || keys.length) > 1;
  return `${many ? "These receivers" : "This receiver"} ${stopped.length ? (many ? "do not report" : "does not report") : many ? "are not set up" : "is not set up"}.`;
}

/** The status in the shell: "All receivers are on" / "1 receiver does not report" / "No receiver yet". */
export function statusText(s) {
  if (noneSeen(s)) return "No receiver yet";
  const n = silent(s).length;
  return n ? `${count(n, "receiver")} ${n === 1 ? "does" : "do"} not report` : "All receivers are on";
}
/** The status while the page has no connection to the hub. */
export const NO_CONNECTION = { text: "No connection", tip: "The page shows old data. It connects again automatically." };
/** Text box of the status: the four receivers with their state. */
export const statusTip = (s) => ALL.map((k) => `${rxName(k)}: ${isLive(s, k) ? "on" : isSeen(s, k) ? "no report" : "not set up"}.`).join(" ");

/**
 * The banner while the map is off, or null in full view. `fmt(ms)` formats a time ("1:05 PM PST").
 * Never heard (no stats at all since the hub started): says so instead of a time.
 * A receiver that was never set up is no change, so it gives no banner.
 */
export function bannerText(s, fmt = (ms) => new Date(ms).toISOString()) {
  const d = down(s).filter((k) => isSeen(s, k));
  if (!d.length) return null;
  const never = d.filter((k) => s.src[k].last_ms == null);
  const what = d.filter((k) => s.src[k].last_ms != null).map((k) => `${cap(RX(k))} sent no report after ${fmt(s.src[k].last_ms)}.`);
  if (never.length) what.push(`${cap(list(never.map(RX)))} sent no report after fredhub started.`);
  // the track diagram stays while ITC is live (open question 2): only the map goes
  return isLive(s, "itc") ? `The map of Live is off. ${what.join(" ")} The map comes back automatically.`
    : `The map and the track diagram of Live are off. ${what.join(" ")} They come back automatically.`;
}

/** A small observable store around the state, for the shell and the pages. */
export function createStore(initial = fromConfig({})) {
  let s = initial;
  const subs = new Set();
  const api = {
    get: () => s,
    set(next) { const was = s.mode; s = next; subs.forEach((f) => f(s, was)); },
    subscribe(f) { subs.add(f); return () => subs.delete(f); },
    isLive: (k) => isLive(s, k),
    fullView: () => fullView(s),
    visible: (needs, opts) => visible(s, needs, opts),
    chipLive: (k) => chipLive(s, k),
    band: (b) => s.bands[b] || { live: false, last_ms: null },
  };
  return api;
}
