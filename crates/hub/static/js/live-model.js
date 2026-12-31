// Live page model and rendering (docs/technical/web-ui.md, "Live"): the active-train reducer that
// applies `train` / `loco` / frame events to the /api/trains/active state, and the HTML of the
// train cards (full view), the "Trains now" table (map off), the short list (many trains), "Locomotives, train unknown" and
// "Earlier today". Pure: no DOM, no fetch; `src` is the source store (or any object
// with visible / isLive / chipLive), so node --test can render with any subset of sources.

import { esc, num, fmtHm, fmtWhen, fmtMph, fmtValue, disagreeBadge, noneMark, ago, dayKey, lengthPhrase, reasonText, stationName, tip } from "./fmt.js";
import { STATES, WORDS, bound, cap, count, powerText, siteWord, towards, trainPhrase } from "./words.js";

// ---------------------------------------------------------------- header

const fmtDist = (m) => `${m >= 1000 ? `${(m / 1000).toFixed(2)}km` : `${Math.round(m)}m`} (${(m / 1609.344).toFixed(2)} mi)`;

/**
 * The page's heading (plain text, not HTML): "Live - Nearest Line 850m (0.53 mi) - Example Subdivision",
 * from an /api/tracks response: the nearest main line, else the nearest track. Parts without data are
 * left out; null (no position, map off, not loaded) gives "Live".
 */
export function liveTitle(tracks) {
  const n = tracks?.nearest_main || tracks?.nearest;
  if (!Number.isFinite(n?.distance_m)) return "Live";
  return ["Live", `Nearest Line ${fmtDist(n.distance_m)}`, n.name?.trim()].filter(Boolean).join(" - ");
}

// ---------------------------------------------------------------- state

/** Live page state from a /api/trains/active response. */
export function fromActive(resp) {
  const trains = new Map();
  for (const t of resp?.trains || []) trains.set(t.id, t);
  return { trains, locos: resp?.locos || [], now_ms: resp?.now_ms ?? null, gone: [], fresh: new Set(), changed: new Set() };
}

/**
 * Apply one live message. Returns true when the page should draw again.
 * - train new/update: insert or replace (new ones are marked `fresh` for the slide-in)
 * - train leave: drop it; it is kept in `gone` for "Earlier today"
 * - loco binding/visit/handover: road numbers on the cards as soon as a radio is named
 * - EOT frame: brake pipe and motion of the train with that unit
 */
export function applyLive(s, m) {
  if (m?.kind === "train") {
    if (m.event === "leave") {
      const had = s.trains.get(m.id) || m.record;
      s.trains.delete(m.id);
      if (had) s.gone.unshift(had);
      return true;
    }
    if (!m.record) return false;
    if (!s.trains.has(m.id)) s.fresh.add(m.id); else s.changed.add(m.id);
    s.trains.set(m.id, m.record);
    return true;
  }
  if (m?.kind === "loco") {
    let hit = false;
    for (const t of s.trains.values()) {
      for (const l of t.locos || []) {
        if (l.radio_id === m.radio_id && m.number && l.number !== m.number) {
          l.number = m.number;
          l.railroad = m.railroad;
          hit = true;
        }
      }
    }
    for (const l of s.locos) {
      if (l.radio_id === m.radio_id) {
        if (m.number) { l.number = m.number; l.railroad = m.railroad; }
        if (m.base) l.base = m.base;
        l.last_ms = Math.max(l.last_ms || 0, m.ms || 0);
        hit = true;
      }
    }
    return hit;
  }
  const e = m?.msg?.type === "eot" ? m.msg.eot : null;
  if (e && e.unit_addr != null) {
    let hit = false;
    for (const t of s.trains.values()) {
      if (t.unit_addr === e.unit_addr) {
        if (Number.isFinite(e.pressure_psig)) { t.last_pressure = e.pressure_psig; t.live_bp_ms = m.ts_ms; }
        t.live_motion = !!e.motion;
        if (e.motion && t.parked) { // it moves: back in the list at once, before the hub's update
          t.was_parked = t.parked;
          delete t.parked;
        }
        t.live_eot_ms = m.ts_ms;
        hit = true;
      }
    }
    return hit;
  }
  return false;
}

/**
 * Active trains in page order: the newest evidence first, parked trains last. Trains the hub holds back
 * (`hidden`: too far out, not getting closer) are left out, and with `parked: false` the parked trains.
 */
export const trainList = (s, { parked = true } = {}) => [...s.trains.values()].filter((t) => !t.hidden && (parked || !t.parked))
  .sort((a, b) => !!a.parked - !!b.parked || (b.last_ms ?? 0) - (a.last_ms ?? 0));

/** The button that hides or shows the parked trains: its text, or "" when no train is parked. */
export function parkedButton(s, shown) {
  const n = [...s.trains.values()].filter((t) => t.parked && !t.hidden).length;
  return n ? `${shown ? "Hide" : "Show"} ${count(n, "parked train")}` : "";
}

/** The trains held back, for the line under "Passing now". */
export const heldList = (s) => [...s.trains.values()].filter((t) => t.hidden);

/** "Not shown: a southbound train 28 miles from Hilltop. ...", or "" (needs ITC: the reasons are wayside tracks). */
export function heldHtml(held, src) {
  if (!held.length || !src.visible("itc")) return "";
  const one = (t) => {
    // a track that does not come nearer can be parked cars or a yard: only possibly a train
    const what = t.hidden === "not_closing" ? "a possible train" : t.direction?.value ? `a ${t.direction.value}bound train` : `a train ${towards(t.direction)}`.trim();
    const mi = t.distance_mi != null ? ` ${miles(t.distance_mi, 0)} from ${stationName()}` : "";
    return esc(`Not shown: ${what}${mi}. ${reasonText(t.hidden)}`);
  };
  return `<p class="held-note">${held.map(one).join("<br>")}</p>`;
}

// ---------------------------------------------------------------- the short list

/** Trains now is a short list from this many trains that fredhub hears. */
const SHORT_FROM = 3;
/** It stays short until fewer were heard for this time: the list does not change back and forth. */
const SHORT_HOLD_MS = 2 * 60_000;
/** The hub drops a silent train after this time (ACTIVE_MS in active.rs). A parked or stopped train can stay longer. */
const HEARD_MS = 10 * 60_000;

/** The trains on the page that fredhub hears now: not held back, not parked, and heard in the last 10 minutes. */
export const heardCount = (s, now = Date.now()) =>
  trainList(s, { parked: false }).filter((t) => t.last_ms == null || now - Math.max(t.last_ms, t.live_eot_ms ?? 0) < HEARD_MS).length;

/** Short list or full cards: the next { short, since }. `since`: when the number went below the limit. */
export function shortList(prev, heard, now = Date.now()) {
  if (heard >= SHORT_FROM) return { short: true, since: null };
  if (!prev?.short) return { short: false, since: null };
  const since = prev.since ?? now;
  return now - since < SHORT_HOLD_MS ? { short: true, since } : { short: false, since: null };
}

/** The label on the map band: "◀ XR 4417 +3" (the arrow: the way it moves on the track diagram). */
export function bandLabel(t, src) {
  const arrow = t.position?.rising_mileposts == null ? "" : t.position.rising_mileposts ? "▶" : "◀";
  const name = trainName(t, src);
  return t.position?.rising_mileposts ? `${name} ${arrow}` : `${arrow} ${name}`.trim();
}

/** The label beside a bar on the track diagram: "XR 4417 · 47 mph". */
export function diagramLabel(t, src) {
  const name = trainName(t, src, { more: false });
  const v = t.speeds?.wayside?.mph;
  return v != null && !t.parked ? `${name} · ${Math.round(v)} mph` : name;
}

const miles = (v, d = 1) => `${num(v, d)} ${num(v, d) === "1" ? "mile" : "miles"}`;

// ---------------------------------------------------------------- state of a train

let place = {}; // where the station is on its line: { mp: signed milepost, cont: continuous }; `lines`: on each of its lines
export function setPlace(p) { place = p || {}; }
/** The place on the line of the train; empty when the station is not on that line. */
const placeOn = (t) => (t.line && place.lines?.length ? place.lines.find((l) => l.railroad === t.line.railroad && l.line === t.line.line) || {} : place);

/**
 * Moves away: the hub counts a train as passing when its position is past the station, also when
 * fredhub first heard it there. Its first signal site is then already on the far side, and there is
 * no time at the station to show.
 */
export function movesAway(t) {
  const { mp } = placeOn(t);
  if (t.at_station || t.eot?.closest || mp == null || t.position?.rising_mileposts == null) return false;
  if (t.state !== "passing" && t.state !== "leaving") return false;
  const first = (t.waysides || []).filter((w) => w.milepost != null).sort((a, b) => a.head_ms - b.head_ms)[0];
  return !!first && (first.milepost - mp) * (t.position.rising_mileposts ? 1 : -1) > 0;
}

/** The state that the page shows: parked, approaching, passing, leaving, nearby, away or heard. */
export function stateOf(t) {
  if (t.parked) return "parked";
  if (movesAway(t)) return "away";
  if (t.nearby) return "nearby"; // stopped near the station after it passed
  // passed, was parked, moves again: a repeater carries its rear device for many miles, so "heard" is not "near"
  if (t.was_parked && t.state === "heard" && t.clear_ms != null && t.position?.milepost != null) return "away";
  if (t.state === "passing" && t.head_ms == null) return "heard"; // on a line without the station
  return STATES[t.state] ? t.state : "heard";
}

/** Counts for the header chips. */
export function counts(s) {
  const c = { approaching: 0, passing: 0, leaving: 0, nearby: 0, parked: 0, away: 0, heard: 0 };
  for (const t of s.trains.values()) {
    const k = t.hidden ? "held" : stateOf(t); // held: not shown (too far out, not getting closer)
    c[k] = (c[k] || 0) + 1;
  }
  return c;
}

/** The state as a chip with its explanation. `text`: other words for it ("2 on the way"). */
export const stateBadge = (k, text) => {
  const st = STATES[k];
  return `<span class="state ${k}"${tip(WORDS[st.word].text, { word: st.word })}>${esc(text || st.label)}</span>`;
};

// ---------------------------------------------------------------- naming

/** Locomotives in handover order (ITC does not say which leads; the first is shown large). */
export function locosInOrder(t) {
  return [...(t.locos || [])].sort((a, b) => (a.handover?.ms ?? Infinity) - (b.handover?.ms ?? Infinity));
}

/** The locomotive that names the train: the first with a number, a likely one before a possible one. */
const namedLoco = (all) => all.find((l) => l.number && l.confidence !== "possible") || all.find((l) => l.number);

/** "XR 4417 and 2 more"; "Number unknown" when fredhub heard only the radio; "" without a locomotive. */
export function locosText(t, src, { past = false, cls = "" } = {}) {
  const all = src.visible("itc", { past }) ? locosInOrder(t) : [];
  if (!all.length) return "";
  const lead = namedLoco(all), rest = all.filter((l) => l !== lead);
  const guess = lead ? null : all.find((l) => l.inferred);
  if (guess) return `${roadHtml(guess, cls)}${all.length > 1 ? ` <span class="more">and ${all.length - 1} more</span>` : ""}`;
  if (!lead) return `<span class="muted">${all.length > 1 ? `${all.length}, numbers unknown` : "Number unknown"}</span>`;
  const others = rest.map((l) => (l.number || l.inferred ? plainRoad(l) : `number unknown (radio ID ${l.radio_id})`)).join(", ");
  return `${fmtValue(roadHtml(lead, cls), { source: "itc", ...lead })}${rest.length ? ` <span class="more term"${tip(`Other locomotives: ${others}.`)}>and ${rest.length} more</span>` : ""}`;
}

/** The mark of a number that comes from the radio ID (`inferred`), not from a message. */
const INFERRED = ` <span class="muted term"${tip("fredhub worked out this number from the radio ID. No message gave the number yet, so it can be wrong.", { word: "estimated" })}>estimated</span>`;

/** A locomotive number: "XR 4417" with the railroad small; the inferred one with its mark; the radio ID when no number is known. */
export function roadHtml(l, cls = "") {
  if (!l.number && l.inferred) return `${roadHtml(l.inferred, cls)}${INFERRED}`;
  if (!l.number) return `<span class="road${cls ? ` ${cls}` : ""}"><span class="rr">number unknown, radio</span> <span class="mono">${esc(l.radio_id)}</span></span>`;
  return `<span class="road${cls ? ` ${cls}` : ""}"><span class="rr">${esc(String(l.railroad || "").toUpperCase())}</span>${esc(l.number)}</span>`;
}

/** As plain text: the caller escapes it. */
export const plainRoad = (l) => (l.number ? `${String(l.railroad || "").toUpperCase()} ${l.number}` : l.inferred ? `${plainRoad(l.inferred)} (estimated)` : `radio ${l.radio_id}`);

/** The name of a train without a locomotive number: its rear device, else its record number. "" when it has a number. */
function otherName(t, src) {
  if (src.visible("itc") && namedLoco(locosInOrder(t))) return "";
  return t.unit_addr != null && src.visible("eot") ? `Rear device ${t.unit_addr}` : `#${t.id}`;
}

/** The short name that tells trains apart: "XR 4417 +2", "Rear device 13579" or "Southbound #5271". Plain text. */
export function trainName(t, src, { more = true } = {}) {
  const other = otherName(t, src);
  if (other) return other[0] !== "#" ? other : `${src.visible("itc") && t.direction?.value ? bound(t.direction.value) : "Train"} ${other}`;
  const n = t.locos.length - 1;
  return `${plainRoad(namedLoco(locosInOrder(t)))}${more && n ? ` +${n}` : ""}`;
}

// ---------------------------------------------------------------- fields

const DIR_ARROW = { true: "▶", false: "◀" };

/** ▶ North / ◀ South: the arrow points the way the train moves on the line diagram (rising mileposts to the right). */
export function dirText(t) {
  const d = t.direction;
  if (!d?.value) return null;
  const rising = t.position?.rising_mileposts;
  const arrow = rising == null ? "" : `${DIR_ARROW[rising]} `;
  const name = d.value.charAt(0).toUpperCase() + d.value.slice(1);
  return `<span class="dir">${arrow}${esc(name)}</span>${d.disagree ? disagreeBadge("", "Two methods gave different directions.") : ""}`;
}

/** "in about 12 minutes (6 to 18 minutes)". */
export function etaText(s, err) {
  if (s < 60) return "in less than 1 minute";
  const m = Math.round(s / 60), lo = Math.max(0, Math.round((s - (err || 0)) / 60)), hi = Math.round((s + (err || 0)) / 60);
  return `in about ${count(m, "minute")}${hi > lo ? ` <span class="err">(${lo} to ${hi} minutes)</span>` : ""}`;
}

const LEARNED_DIR = "fredhub learned the order of the signal sites from the trains. It does not know the compass direction.";
/** A train on a line without line data: the last signal site that it passed, or "". */
const lastSite = (t) => {
  const w = t.line?.learned && [...(t.waysides || [])].sort((a, b) => a.head_ms - b.head_ms).at(-1);
  return w ? `It passed ${esc(siteWord(w))} at ${fmtHm(w.head_ms)}.` : "";
};

/**
 * The street at the front of the train, from the nearest rail crossing (`near`): now, or with the time of the last
 * signal. "" without one, and when that signal is from before the train passed the receiver.
 */
export function nearLine(t) {
  const n = t.near;
  if (!n?.street || (n.ms != null && n.ms < t.head_ms)) return "";
  return n.ms == null ? `The front is near ${esc(n.street)}.` : `The front was near ${esc(n.street)} at ${fmtHm(n.ms)}.`;
}
/** Where a train stands: the mile marker, and the street when fredhub knows it. */
function standsAt(t) {
  const mp = t.position?.milepost == null ? "" : `mile marker ${num(t.position.milepost, 0)}`;
  if (mp && t.near?.street && t.near.ms == null) return `The front is near ${esc(t.near.street)}, at about ${mp}.`;
  return [mp && `The front is near ${mp}.`, nearLine(t)].filter(Boolean).join(" ");
}

/** State chip and the sentence that tells where the train is. */
export function stateParts(t, src) {
  const itc = src.visible("itc"), at = esc(stationName());
  let k = itc || t.state === "heard" ? stateOf(t) : t.state;
  if (k === "away" && !itc) k = "heard"; // the place comes from the signals
  const out = [];
  const passed = t.clear_ms != null && t.eot?.closest && src.visible("eot") ? `The rear passed ${at} at ${fmtWhen(t.clear_ms)}.`
    : t.head_ms != null && itc ? `The front passed ${at} at ${fmtWhen(t.head_ms)}.` : "";
  if (k === "approaching" && itc) {
    if (t.distance_mi != null) out.push(`${miles(t.distance_mi)} from ${at}.`);
    out.push(lastSite(t), nearLine(t));
    if (t.eta_s != null) out.push(`The front arrives ${etaText(t.eta_s, t.eta_error_s)}.`);
  } else if (k === "away") {
    const p = placeOn(t), c = p.cont ?? p.mp, d = t.position?.mp_cont != null ? Math.abs(t.position.mp_cont - c) : null;
    out.push(d != null ? `It is ${miles(d)} from ${at}.` : "", nearLine(t), t.was_parked ? passed : "fredhub did not hear it pass.");
  } else if (k === "leaving" && passed) {
    out.push(passed, itc ? nearLine(t) : "");
  } else if (k === "passing" && t.head_ms != null && itc) {
    out.push(`The front passed ${at} at ${fmtWhen(t.head_ms)}.`, nearLine(t));
  } else if (k === "nearby" && t.nearby && src.visible("eot")) {
    out.push(`The rear passed ${at} at ${fmtWhen(t.clear_ms)}, then the train stopped at ${fmtWhen(t.nearby.stopped_ms)}.`, `Last heard nearby: ${fmtWhen(t.nearby.last_ms)}.`, itc ? standsAt(t) : "");
  } else if (k === "parked") {
    if (src.visible("eot")) out.push(`The rear device reports no motion since ${fmtWhen(t.parked.since_ms)}.`);
    if (itc) out.push(standsAt(t));
    if (itc) out.push(lastSite(t));
  } else if (k === "heard") {
    if (itc) out.push(lastSite(t));
    if (t.was_parked && t.clear_ms != null) out.push(passed);
    if (itc && t.position?.milepost != null) out.push(`Near mile marker ${num(t.position.milepost, 0)}.`);
    const eot = t.eot && src.visible("eot"), dpu = !eot && t.dpu && src.visible("dpu");
    if (eot && !eotRecent(t)) out.push(`Rear device last heard: ${fmtWhen(eotHeard(t))}.`);
    else if (eot || dpu) out.push(`fredhub hears the ${eot ? "rear device" : "remote locomotives"} of this train.`, `First heard: ${fmtWhen(eot ? t.eot.first_ms ?? t.eot.start_ms : t.dpu.start_ms)}.`);
  }
  if (t.was_parked && k !== "parked" && src.visible("eot")) out.push(`The train was parked until ${fmtWhen(t.was_parked.last_ms)}.`);
  return { key: k, badge: stateBadge(STATES[k] ? k : "heard"), line: out.filter(Boolean).join(" ") };
}

const why = (code, fallback) => noneMark(code || fallback);

/** Speed between signal sites with its error, and ≠ when the rear device gives a different speed (needs EOT too). */
export function speedHtml(t, src, opts = {}) {
  const w = t.speeds?.wayside;
  if (!w?.mph && w?.mph !== 0) return why(t.none?.speed_wayside, "not_measured");
  const dis = t.speeds?.compare?.disagree && src.visible("eot", opts) && t.speeds?.doppler?.mph != null;
  const html = fmtValue(fmtMph(w.mph, w.error_mph), w);
  const d = dis && Math.round(t.speeds.doppler.mph);
  return dis ? html + disagreeBadge(String(d), `The rear device gives a different speed: ${d} mph.`) : html;
}

/** Length for the main pages: never a number that is more exact than the data. */
export function lengthHtml(t) {
  const b = t.length?.block;
  if (b?.miles == null) return why(t.none?.length, "not_measured");
  const text = lengthPhrase(b.miles, b.error_miles);
  if (!text) return `<span class="none"${tip("The result is too long for a train. A signal probably stayed red for a different reason.", { word: "length" })}>Not reliable</span>`;
  return fmtValue(text, b);
}

/** The newest message of the rear device itself. `eot.end_ms` is not that: it also counts commands (HOT) to it. */
const eotHeard = (t) => t.live_eot_ms ?? t.eot?.heard_ms ?? null;
/** The rear device was heard in the last 10 minutes (the time after which a train leaves Live). */
const eotRecent = (t) => { const ms = eotHeard(t); return ms != null && Date.now() - ms < 600_000; };

/** Rear device (with its join confidence), brake air pressure with its time, motion (only from a recent message). */
export function eotParts(t) {
  if (t.unit_addr == null || !t.eot) return null;
  // joined at its closest approach: probable; joined while the train approached (presence overlap): possible
  const conf = ["probable", "possible"].includes(t.eot.confidence) ? t.eot.confidence : "confirmed";
  const note = t.eot.join === "presence_overlap" ? "fredhub matched the device when the train came nearer." : "";
  const unit = fmtValue(esc(t.unit_addr), { confidence: conf, source: "eot", note });
  // from the radio message as the sender wrote it: only a number goes on the page
  const bpMs = t.live_bp_ms ?? t.eot.heard_ms;
  const bp = Number.isFinite(t.last_pressure) ? `${esc(t.last_pressure)} psi${bpMs != null ? ` at ${fmtWhen(bpMs)}` : ""}` : null;
  const moving = eotRecent(t) ? t.live_motion ?? t.eot.motion ?? null : null;
  return { unit, bp, moving, motion: moving == null ? null : moving ? "The rear of the train moves." : "The rear of the train does not move." };
}

export function hotHtml(t) {
  if (t.hot_frames > 0 && t.unit_addr != null) return `Speaks to rear device ${esc(t.unit_addr)}`;
  return noneMark("no_hot_command");
}

/** Remote locomotives and the power of the lead: { notch: "power level 6 of 8", n: 1 }. */
export function dpuParts(t) {
  const d = t.dpu;
  if (!d) return null;
  const lead = (d.units || []).find((u) => u.role === "lead");
  const n = (d.units || []).filter((u) => u.role === "remote").length;
  const p = lead?.state?.throttle || lead?.state?.lead_mode;
  return { notch: p ? powerText(p) : "", n };
}

/** Which fields the live decoders allow now (the hide rule, strict for the Live page). */
export function liveFields(src) {
  return {
    locos: src.visible("itc"), direction: src.visible("itc"), speed: src.visible("itc"), length: src.visible("itc"),
    waysides: src.visible("itc"), eot: src.visible("eot"), bp: src.visible("eot"), hot: src.visible("hot"), dpu: src.visible("dpu"),
  };
}

/** Information left out now, for "Not shown now: ..." */
export function hiddenNow(src) {
  const out = [];
  if (!src.visible("itc")) out.push("locomotive numbers", "direction", "speed", "length");
  if (!src.visible("eot")) out.push("rear device", "brake air pressure");
  if (!src.visible("hot")) out.push("front device");
  if (!src.visible("dpu")) out.push("remote locomotives");
  return out;
}

const trainLink = (t) => `#/train/${t.id}${t.anchor_ms != null ? `?t=${t.anchor_ms}` : ""}`;

// ---------------------------------------------------------------- full view: cards

const ARROWS = {
  true: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12 8 4v16z"/></svg>`,
  false: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 12 16 4v16z"/></svg>`,
};

const phraseOf = (t, f) => (f.direction ? trainPhrase(t.direction) : "Train");

/** The fold with device numbers and radio data: [label, html] rows of the receivers that are on. */
export function techRows(t, src) {
  const f = liveFields(src), rows = [];
  if (f.locos && t.locos?.length) rows.push(["Locomotives heard", locosInOrder(t).map((l) => fmtValue(roadHtml(l), l)).join(", ")]);
  if (f.eot) {
    const e = eotParts(t);
    rows.push(["Rear device (EOT)", e ? e.unit : noneMark(t.none?.eot || "not_heard_yet")]);
    if (e?.bp) rows.push(["Brake air pressure at the rear", e.bp]);
  }
  if (f.hot) rows.push(["Front device (HOT)", hotHtml(t)]);
  if (f.dpu) {
    const d = dpuParts(t);
    rows.push(["Remote locomotives (DPU)", d ? fmtValue(d.n ? String(d.n) : "Heard", t.dpu) : noneMark("no_dpu")]);
    if (d?.notch) rows.push(["Lead locomotive", esc(cap(d.notch))]);
  }
  const n = (t.waysides || []).length;
  if (f.waysides && n) rows.push(["Signal sites passed", String(n)]);
  return rows;
}

/** The second line of a train on the short list: "Southbound · 2.7 mi · in 3 min", without a direction that the name has. */
export function shortPlace(t, src, key = stateParts(t, src).key) {
  const itc = src.visible("itc"), out = [];
  if (itc && t.direction?.value && otherName(t, src)[0] !== "#") out.push(bound(t.direction.value));
  if (key === "approaching" && itc) {
    if (t.distance_mi != null) out.push(`${num(t.distance_mi, 1)} mi`);
    if (t.eta_s != null) out.push(t.eta_s < 60 ? "in less than 1 min" : `in ${Math.round(t.eta_s / 60)} min`);
  } else if (key === "parked") out.push(`since ${fmtWhen(t.parked.since_ms)}`);
  else if (t.clear_ms != null && t.clear_ms <= Date.now() && t.eot?.closest && src.visible("eot")) out.push(`rear passed at ${fmtWhen(t.clear_ms)}`);
  else if (t.head_ms != null && itc && key !== "away") out.push(`front passed at ${fmtWhen(t.head_ms)}`);
  else if (t.position?.milepost != null && itc) out.push(`near mile marker ${num(t.position.milepost, 0)}`);
  else if (t.last_ms != null) out.push(`last heard at ${fmtWhen(Math.max(t.last_ms, t.live_eot_ms ?? 0))}`);
  return out.join(" · ");
}

/** The short list: one line for each train; `open` has the IDs of the trains that show their full card. */
export function shortHtml(trains, src, { fresh = new Set(), open = new Set(), tech = false, onMap = new Map() } = {}) {
  return `<div class="tcs short">${trains.map((t) => cardHtml(t, src, { fresh: fresh.has(t.id), tech, fold: true, open: open.has(t.id), onMap: onMap.has(t.id) })).join("")}</div>`;
}

/** One train card. `tech`: the fold "Technical details" is open. `fold`: a line of the short list that opens the card.
 * `onMap`: the map shows the train. */
export function cardHtml(t, src, { fresh = false, tech = false, fold = false, open = false, onMap = false } = {}) {
  const f = liveFields(src);
  const st = stateParts(t, src);
  const rising = t.position?.rising_mileposts;
  const dirTile = f.direction && rising != null && t.direction?.value ? `<div class="dirbig">${ARROWS[rising]}</div>` : "";
  const facts = [], notes = [];
  const locos = locosText(t, src);
  const fact = (label, body) => facts.push(`<div><small>${label}</small><b>${body}</b></div>`);
  if (locos) fact("Locomotives", locos);
  const speed = t.speeds?.wayside?.mph != null, length = t.length?.block?.miles != null;
  if (f.speed && speed && !t.parked) fact("Speed", `about ${speedHtml(t, src)}`);
  if (f.length && length) fact("Length", lengthHtml(t));
  if (f.speed && st.key === "approaching" && !t.line?.learned && !(speed && length)) {
    const what = !speed && !length ? "the speed and the length" : speed ? "the length" : "the speed";
    notes.push(`fredhub measures ${what} when the train passes ${esc(stationName())}.`);
  }
  const e = f.eot ? eotParts(t) : null;
  if (e?.motion && !t.parked) notes.push(e.motion);
  const rows = techRows(t, src);
  const other = otherName(t, src);
  // the page calls some trains "Position unknown" although the map can draw them: no button beside these words
  const go = onMap && st.key !== "heard" ? `<button type="button" class="go" data-id="${esc(t.id)}" aria-label="${esc(`Go to train ${trainName(t, src)}`)}">Go to train</button>` : "";
  const cls = `tc${fresh ? " arrive" : ""} st-${esc(st.key)}`;
  const body = `${st.line ? `<p class="st-line">${st.line}</p>` : ""}
    ${facts.length ? `<div class="facts">${facts.join("")}</div>` : ""}
    ${notes.length ? `<p class="notes">${notes.join(" ")}</p>` : ""}
    <div class="ft">${rows.length ? `<details class="tech"${tech ? " open" : ""}><summary>Technical details</summary><dl class="kv">${rows.map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join("")}</dl></details>` : ""}<a class="open" href="${trainLink(t)}">Train details →</a></div>`;
  if (fold) {
    const place = shortPlace(t, src, st.key);
    return `<details class="${cls}" data-id="${esc(t.id)}"${open ? " open" : ""}><summary class="hd">${dirTile}<div class="who">${esc(trainName(t, src))}${place ? `<small>${esc(place)}</small>` : ""}</div><div class="right">${st.badge}${go}</div></summary>
    ${body}</details>`;
  }
  return `<article class="${cls}" data-id="${esc(t.id)}">
    <div class="hd">${dirTile}<div class="who">${esc(phraseOf(t, f))}${other ? `<small>${esc(other)}</small>` : ""}</div><div class="right">${st.badge}${go}</div></div>
    ${body}
  </article>`;
}

// ---------------------------------------------------------------- map off: rows

/** The "Trains now" table (map off): columns of receivers without a report are left out. */
export function tableHtml(trains, src, { fresh = new Set() } = {}) {
  const f = liveFields(src);
  const cols = [
    ["Train", (t) => `<b>${esc(phraseOf(t, f))}</b>${otherName(t, src) ? ` <span class="muted">${esc(otherName(t, src))}</span>` : ""}`, "c1"],
    ["Position", (t) => { const s = stateParts(t, src); return `${s.badge} <span class="st-line">${s.line}</span>`; }, "wrap"],
    f.locos && ["Locomotives", (t) => locosText(t, src) || noneMark("not_heard_yet"), "", "Locomotives"],
    f.speed && ["Speed", (t) => (t.parked ? noneMark("parked") : speedHtml(t, src)), "", "Speed"],
    f.length && ["Length", (t) => lengthHtml(t), "", "Length"],
  ].filter(Boolean);
  const head = cols.map(([h]) => `<th>${h}</th>`).join("") + "<th></th>";
  const rows = trains.map((t) => `<tr class="row${fresh.has(t.id) ? " new" : ""} st-${esc(stateOf(t))}" data-id="${esc(t.id)}">${cols.map(([, cell, cls, l]) =>
    `<td${cls ? ` class="${cls}"` : ""}${l ? ` data-l="${l}"` : ""}>${cell(t)}</td>`).join("")}<td><a href="${trainLink(t)}">Train details →</a></td></tr>`).join("");
  return `<div class="scroll"><table class="cards now-table"><thead><tr>${head}</tr></thead><tbody>${rows}</tbody></table></div>`;
}

// ---------------------------------------------------------------- locomotives on no train

export function locosHtml(locos, now = Date.now()) {
  if (!locos.length) return "";
  const rows = locos.map((l) => {
    const heard = l.parked ? `First heard: ${fmtHm(l.start_ms)}` : `${fmtHm(l.last_ms)} · ${ago(l.last_ms, now)}`;
    const parked = l.parked ? ` <span class="muted"${tip("fredhub heard this locomotive for more than 1 hour, and it used the same radio tower.", { word: "possible" })}>Possibly parked</span>` : "";
    const ids = `Radio ID: ${l.radio_id}.${l.base ? ` Radio tower: ${l.base}.` : ""}`;
    const name = l.number ? roadHtml(l) : l.inferred ? roadHtml(l.inferred) : `<span class="muted">Number unknown</span>`;
    return `<tr class="row"><td class="c1"><span class="term"${tip(ids, { word: "radio-id" })}>${name}</span>${!l.number && l.inferred ? INFERRED : ""}${parked}</td><td data-l="Last heard">${heard}</td></tr>`;
  }).join("");
  return `<table class="cards"><thead><tr><th>Locomotive</th><th>Last heard</th></tr></thead><tbody>${rows}</tbody></table>`;
}

// ---------------------------------------------------------------- earlier today

/** Records of today (station zone) that are trains, not active now: newest first. */
export function earlierToday(records, activeIds, now = Date.now()) {
  const today = dayKey(now);
  return records
    .filter((r) => !activeIds.has(r.id) && r.kind !== "polling" && !onlyVisits(r))
    .filter((r) => r.anchor_ms != null && r.anchor_ms <= now && dayKey(r.anchor_ms) === today)
    .sort((a, b) => b.anchor_ms - a.anchor_ms);
}

export const onlyVisits = (r) => Array.isArray(r.parts) && r.parts.length > 0 && r.parts.every((k) => String(k).startsWith("visit:"));

/** Direction as a word: "Southbound", "Towards CP Hilltop" (learned from the trains), or "Unknown". */
export const directionHtml = (t) => (t.direction?.value ? `<span class="dir">${esc(bound(t.direction.value))}</span>${t.direction.disagree ? disagreeBadge("", "Two methods gave different directions.") : ""}`
  : towards(t.direction) ? `<span class="dir"${tip(LEARNED_DIR, { word: "direction" })}>${esc(cap(towards(t.direction)))}</span>` : `<span class="none">Unknown</span>`);

/**
 * When the train was at the station: { ms, note }. The front passed (signal sites), else the rear
 * (rear device); without either, the time when fredhub heard it, with a note that says so.
 */
export function timeAt(t) {
  if (t.at_station?.head_ms != null) return { ms: t.at_station.head_ms, note: "" };
  if (t.eot?.closest?.ms != null) return { ms: t.eot.closest.ms, note: "Rear passed" };
  return { ms: t.anchor_ms, note: "First heard" };
}

/** "Earlier today" table. Past records show what was recorded, also when that receiver is off now. */
export function earlierHtml(records, src) {
  const past = { past: true };
  const rows = records.map((t) => {
    const at = timeAt(t);
    return `<tr class="row"><td class="c1"><a href="${trainLink(t)}"><b>${fmtHm(at.ms)}</b></a>${at.note ? ` <span class="muted">${at.note}</span>` : ""}</td>`
      + `<td>${directionHtml(t)}</td><td data-l="Locomotives">${locosText(t, src, past) || noneMark("not_heard")}</td>`
      + `<td data-l="Speed">${t.speeds?.wayside ? speedHtml(t, src, past) : noneMark(t.none?.speed_wayside || "not_measured")}</td>`
      + `<td data-l="Length">${t.length?.block ? lengthHtml(t) : noneMark(t.none?.length || "not_measured")}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>Time at ${esc(stationName())}</th><th>Direction</th><th>Locomotives</th><th>Speed</th><th>Length</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** Empty "Trains now": "No trains near Hilltop now. The last train went north at 1:05 PM (locomotive XR 6021)." */
export function emptyText(last, src) {
  const none = `No trains near ${esc(stationName())} now.`;
  if (!last) return none;
  const at = timeAt(last), dir = last.direction?.value;
  const lead = locosInOrder(last).find((l) => l.number);
  const loco = lead ? ` (locomotive ${esc(plainRoad(lead))})` : "";
  if (at.note === "First heard") return `${none} fredhub first heard the last train at ${fmtHm(at.ms)}${loco}.`;
  return `${none} The last train ${dir ? `went ${esc(dir)}` : towards(last.direction) ? `went ${esc(towards(last.direction))}` : "passed"} at ${fmtHm(at.ms)}${loco}.`;
}
