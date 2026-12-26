// Why a page or a list is empty, in one place (docs/technical/web-ui.md, "Empty pages"). Only from
// what this hub received: the source state, the counts of stored messages (/api/stats), the signal
// sites (/api/itc/waysides) and the line (/api/itc/line). No statement about what can be heard at a
// place. A fact that is not loaded gives no reason: no guess. Pure: no DOM, testable with node.

import { esc, fmtDate, fmtHm } from "./fmt.js";
import { RECEIVERS, cap, count } from "./words.js";
import { ALL, MAIN, isSeen, noneSeen } from "./sources.js";
import { noLineWhy } from "./line-view.js";
import { storedOf } from "./decoders-model.js";

const RECEIVERS_LINK = ` <a href="#/decoders">See Receivers →</a>`;
const SETUP_LINK = ` <a href="#/setup">Go to Setup →</a>`;
export const RAIL_LINK = ` <a href="#/waysides?info=1">See what is missing →</a>`;
const reason = (text, link = "") => ({ text, link });
const rx = (k) => cap(`the ${RECEIVERS[k].rx}`);

/** "at 1:05 PM", with the date when it is not today. */
function after(ms, now) {
  const day = fmtDate(ms);
  return day === fmtDate(now) ? fmtHm(ms) : `${day}, ${fmtHm(ms)}`;
}

/** Why nothing came from receiver `k`, or null when it is on and its messages are stored (or the counts are not loaded). */
export function receiverReason(src, k, facts = null, now = Date.now()) {
  if (!src.isLive(k)) {
    if (!isSeen(src.get(), k)) return reason(`${rx(k)} is not set up.`, SETUP_LINK);
    const last = src.get().src[k].last_ms;
    return reason(last != null ? `${rx(k)} sent no report after ${after(last, now)}.` : `${rx(k)} sent no report after fredhub started.`, RECEIVERS_LINK);
  }
  if (!facts?.stats || storedOf(facts.stats)[k] > 0) return null;
  // damaged ITC messages: noise can look the same, so this stays "possibly"
  const damaged = k === "itc" ? (facts.itc?.channels || []).reduce((a, c) => a + (c.rx?.crc_fail || 0), 0) : 0;
  if (damaged) return reason(`${rx(k)} is on, but it could not read a message. It counted ${count(damaged, "damaged message")} in 24 hours. These are possibly only noise.`, RECEIVERS_LINK);
  return reason(`${rx(k)} is on, but fredhub has no messages from it.`, RECEIVERS_LINK);
}

/** The signal codes that these sites sent have no known meaning (none of them): true; no code heard: false. */
export function codesUnknown(waysides = []) {
  const heard = (waysides || []).flatMap((w) => w.devices || []).filter((d) => d.device === "signal" && d.code != null);
  return heard.length > 0 && heard.every((d) => !d.aspect);
}
export const CODES_UNKNOWN = "fredhub hears the signals, but it does not know the meaning of their codes.";
const NO_SITES = "fredhub hears train-control messages, but no messages from signal sites.";

/** Why ITC gives no signal sites, or no trains from them; null when nothing is known to be wrong. */
export function signalReason(src, facts, now) {
  const r = receiverReason(src, "itc", facts, now);
  if (r) return r;
  if (!facts?.waysides) return null;
  if (!facts.waysides.some((w) => w.last_ms != null)) return storedOf(facts.stats).itc > 0 ? reason(NO_SITES) : null;
  return codesUnknown(facts.waysides) ? reason(`${CODES_UNKNOWN} It cannot find trains from these signals.`, RAIL_LINK) : null;
}

/** Why there is no locomotive: the receiver, or ITC messages in which none was found (its ID can be there, but not understood). */
export const locoReason = (src, facts, now) => receiverReason(src, "itc", facts, now)
  || (facts?.stats && storedOf(facts.stats).itc > 0 ? reason("fredhub hears train-control messages, but it did not identify a locomotive in them.") : null);

/** Why there are no trains: each main receiver with a problem, then the signals, then the rail information. */
export function trainReasons(src, facts, now) {
  if (noneSeen(src.get())) return [reason("fredhub has no receiver yet.", SETUP_LINK)];
  // nothing stored at all: a new installation
  const none = facts?.stats && Object.values(storedOf(facts.stats)).every((n) => !n) ? [reason("fredhub has no messages yet. The page Setup helps you with a new installation.", SETUP_LINK)] : [];
  if (ALL.every((k) => src.get().src[k].last_ms == null)) return [reason("No receiver sent a report after fredhub started.", RECEIVERS_LINK), ...none];
  const out = MAIN.filter((k) => k !== "itc").map((k) => receiverReason(src, k, facts, now));
  const itc = signalReason(src, facts, now);
  out.push(itc);
  if (!itc && facts?.line && !facts.line.line) out.push(reason(`${noLineWhy(facts.line)} Thus, fredhub cannot find trains from the signals.`, RAIL_LINK));
  return [...out.filter(Boolean), ...none];
}

/** The first steps of a new installation, in place of the empty lists of Live. `placed`: the position is set. */
export const startHtml = (placed) => `<div class="body start"><p>fredhub has no receiver yet.</p><ol>
<li><a href="#/coverage">Find out what you can hear →</a></li>
<li><a href="#/setup">Set the position of your antenna →</a>${placed ? ' <span class="muted">Done.</span>' : ""}</li>
<li><a href="#/setup">Connect a receiver →</a></li></ol>
<p class="muted">This page shows trains when a receiver sends its first report.</p></div>`;

/** The body of an empty list: what is empty (`lead`, HTML), then the reasons. */
export function emptyHtml(lead, reasons = []) {
  const list = reasons.filter(Boolean);
  const why = list.length ? `<ul class="empty-why">${list.map((r) => `<li>${esc(r.text)}${r.link || ""}</li>`).join("")}</ul>` : "";
  return `<div class="body empty-list"><p class="muted">${lead}</p>${why}</div>`;
}

/** An empty list of `total` items: the filters hide all of them, or there are none. `reasons` say why (also for a list of imported items, none of them heard). */
export const emptyList = ({ total, one, none, reasons = [] }) =>
  (total > 0 ? emptyHtml(`No ${esc(one)} for these filters. Without filters, the list has ${total.toLocaleString("en-US")}.`, reasons) : emptyHtml(none, reasons));
