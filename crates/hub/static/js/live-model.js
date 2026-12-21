// Live page model and rendering (docs/ui-design.md, "Live"): the active-train reducer that
// applies `train` / `loco` / frame events to the /api/trains/active state, and the HTML of the
// train cards (full view), the "Passing now" table (table view), "Locomotives heard, not on a
// train" and "Earlier today". Pure: no DOM, no fetch; `src` is the source store (or any object
// with visible / isLive / chipLive), so node --test can render with any subset of sources.

import { esc, num, fmtTime, fmtMph, fmtValue, disagreeBadge, noneMark, srcChip, ago, dayKey, REASONS, withStation, stationName } from "./fmt.js";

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
        if (e.pressure_psig != null) t.last_pressure = e.pressure_psig;
        t.live_motion = !!e.motion;
        t.live_eot_ms = m.ts_ms;
        hit = true;
      }
    }
    return hit;
  }
  return false;
}

/** Active trains in page order: the newest evidence first. Trains the hub holds back (`hidden`: too far out, not getting closer) are left out. */
export const trainList = (s) => [...s.trains.values()].filter((t) => !t.hidden).sort((a, b) => (b.last_ms ?? 0) - (a.last_ms ?? 0));

/** The trains held back, for the line under "Passing now". */
export const heldList = (s) => [...s.trains.values()].filter((t) => t.hidden);

/** "Not shown: a southbound train 28 mi out (further out than ...)", or "" (needs ITC: the reasons are wayside tracks). */
export function heldHtml(held, src) {
  if (!held.length || !src.visible("itc")) return "";
  const one = (t) => {
    const dir = t.direction?.value ? `${esc(t.direction.value)}bound ` : "";
    const mi = t.distance_mi != null ? ` ${num(t.distance_mi, 0)} mi out` : "";
    return `a ${dir}wayside track${mi} (${esc(withStation(REASONS[t.hidden] || t.hidden))})`;
  };
  return `<p class="held-note">Not shown: ${held.map(one).join("; ")}.</p>`;
}

/** The label on the map band: "◀ XR 4417 +3" (the arrow: the way it moves on the line diagram). */
export function bandLabel(t, src) {
  const n = trainName(t, src);
  const arrow = t.position?.rising_mileposts == null ? "" : t.position.rising_mileposts ? "▶" : "◀";
  const name = n.unnamed ? "train" : n.text ? n.text : `${plainRoad(n.lead)}${n.more.length ? ` +${n.more.length}` : ""}`;
  return t.position?.rising_mileposts ? `${name} ${arrow}` : `${arrow} ${name}`.trim();
}

/** The label beside a bar on the line diagram: "XR 4417 · 47 mph". */
export function diagramLabel(t, src) {
  const n = trainName(t, src);
  const name = n.unnamed ? "train" : n.text ? n.text : plainRoad(n.lead);
  const v = t.speeds?.wayside?.mph;
  return v != null ? `${name} · ${Math.round(v)} mph` : name;
}

/** Counts for the header chips. */
export function counts(s) {
  const c = { approaching: 0, passing: 0, leaving: 0, heard: 0 };
  for (const t of s.trains.values()) {
    const k = t.hidden ? "held" : t.state; // held: not shown (too far out, not getting closer)
    c[k] = (c[k] || 0) + 1;
  }
  return c;
}

// ---------------------------------------------------------------- naming

/** Locomotives in handover order (ITC does not say which leads; the first is shown large). */
export function locosInOrder(t) {
  return [...(t.locos || [])].sort((a, b) => (a.handover?.ms ?? Infinity) - (b.handover?.ms ?? Infinity));
}

/** A road number: "XR 4417" with the railroad small; the radio ID when no number is known. */
export function roadHtml(l, cls = "") {
  if (!l.number) return `<span class="road${cls ? ` ${cls}` : ""}"><span class="rr">radio</span><span class="mono">${esc(l.radio_id)}</span></span>`;
  return `<span class="road${cls ? ` ${cls}` : ""}"><span class="rr">${esc(String(l.railroad || "").toUpperCase())}</span>${esc(l.number)}</span>`;
}

const plainRoad = (l) => (l.number ? `${String(l.railroad || "").toUpperCase()} ${l.number}` : `radio ${l.radio_id}`);

/** The train's name, by what the live decoders can say: road number, else EOT unit, else DPU, else time. */
export function trainName(t, src, { past = false } = {}) {
  const locos = locosInOrder(t);
  if (locos.length && src.visible("itc", { past })) return { lead: locos[0], more: locos.slice(1) };
  if (t.unit_addr != null && src.visible("eot", { past })) return { text: `EOT ${t.unit_addr}` };
  if (t.dpu?.train_key != null && src.visible("dpu", { past })) return { text: `DPU train ${t.dpu.train_key}` };
  return { unnamed: true }; // no road number, EOT unit or DPU train yet: "—", never a time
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
  return `<span class="dir">${arrow}${esc(name)}</span>${d.disagree ? disagreeBadge("", "the direction sources disagree") : ""}`;
}

const minutes = (s) => (s < 60 ? "<1 min" : `~${Math.round(s / 60)} min`);

/** State badge and its line ("2.7 mi out · ~3 min ±1", "head at station 14:29:40"). */
export function stateParts(t, src) {
  const itc = src.visible("itc");
  const label = { approaching: "Approaching", passing: "Passing", leaving: "Leaving", heard: "In range" }[t.state] || "In range";
  let line = "";
  if (t.state === "approaching" && itc) {
    const bits = [];
    if (t.distance_mi != null) bits.push(`${num(t.distance_mi, 1)} mi out`);
    if (t.eta_s != null) bits.push(`${minutes(t.eta_s)}${t.eta_error_s >= 60 ? ` <span class="err">±${Math.round(t.eta_error_s / 60)}</span>` : ""}`);
    line = bits.join(" · ");
  } else if ((t.state === "passing" || t.state === "leaving") && t.head_ms != null && itc) {
    line = `${esc(withStation("head at station"))} ${fmtTime(t.head_ms)}`;
  } else if (t.state === "leaving" && t.clear_ms != null && t.eot?.closest && src.visible("eot")) {
    line = `EOT passed ${fmtTime(t.clear_ms)}`;
  } else if (t.state === "heard") {
    const what = t.eot && src.visible("eot") ? "EOT" : t.dpu && src.visible("dpu") ? "DPU" : null;
    if (what) line = `${what} heard since ${fmtTime((what === "EOT" ? t.eot.start_ms : t.dpu.start_ms), { seconds: false })}`;
  }
  return { badge: `<span class="state ${esc(t.state || "heard")}">${label}</span>`, line };
}

const why = (code, fallback) => noneMark(code || fallback);
/** "not heard yet" as words (the EOT of a train on its way); other reasons as "—" with the reason on hover. */
const noneWords = (code) => (code === "not_heard_yet"
  ? `<span class="none" title="EOT decoder live; no EOT unit heard for this train yet" tabindex="0">not heard yet</span>`
  : noneMark(code));

/** Wayside speed with ±error, and ≠ Doppler when the two disagree (needs EOT too). */
export function speedHtml(t, src, opts = {}) {
  const w = t.speeds?.wayside;
  if (!w?.mph && w?.mph !== 0) return why(t.none?.speed_wayside, "not_measured");
  const dis = t.speeds?.compare?.disagree && src.visible("eot", opts) && t.speeds?.doppler?.mph != null;
  const html = fmtValue(fmtMph(w.mph, w.error_mph), w);
  return dis ? html + disagreeBadge(String(Math.round(t.speeds.doppler.mph)), `Doppler (EOT) says ${Math.round(t.speeds.doppler.mph)} mph`) : html;
}

export function lengthHtml(t) {
  const b = t.length?.block;
  if (b?.miles == null) return why(t.none?.length, "not_measured");
  return fmtValue(`${num(b.miles, 1)} <span class="err">±${num(b.error_miles, 1)}</span> mi`, b);
}

/** EOT unit (with its join confidence), brake pipe, motion. */
export function eotParts(t) {
  if (t.unit_addr == null || !t.eot) return null;
  // joined at its closest approach: probable; joined while the train approached (presence overlap): possible
  const conf = ["probable", "possible"].includes(t.eot.confidence) ? t.eot.confidence : "confirmed";
  const note = t.eot.join === "presence_overlap" ? "EOT unit address; joined while the train approached, confirmed at its closest approach" : "EOT unit address";
  const unit = fmtValue(esc(t.unit_addr), { confidence: conf, source: "eot", note });
  const bp = t.last_pressure != null ? `${t.last_pressure} psi` : null;
  const moving = t.live_motion ?? (t.moving_frames > 0 ? true : null);
  return { unit, bp, motion: moving == null ? null : moving ? "moving" : "stopped" };
}

export function hotHtml(t) {
  if (t.hot_frames > 0 && t.unit_addr != null) return `polling ${esc(t.unit_addr)}`;
  return noneMark("no_hot_command");
}

/** Lead throttle and remotes: "N6 · 1 remote". */
export function dpuParts(t) {
  const d = t.dpu;
  if (!d) return null;
  const lead = (d.units || []).find((u) => u.role === "lead");
  const remotes = (d.units || []).filter((u) => u.role === "remote").length;
  const notch = lead?.state?.throttle || lead?.state?.lead_mode || "heard";
  return { notch: fmtValue(esc(notch), d), more: remotes ? `${remotes} remote${remotes > 1 ? "s" : ""}` : "" };
}

export function dotsHtml(n, total = n) {
  const k = Math.min(n, 12), o = Math.max(0, Math.min(total, 12) - k);
  return `<span class="dots" title="${n} waysides passed">${"<i></i>".repeat(k)}${'<i class="o"></i>'.repeat(o)}</span>`;
}

/** Which fields the live decoders allow now (the hide rule, strict for the Live page). */
export function liveFields(src) {
  return {
    locos: src.visible("itc"), direction: src.visible("itc"), speed: src.visible("itc"), length: src.visible("itc"),
    waysides: src.visible("itc"), eot: src.visible("eot"), bp: src.visible("eot"), hot: src.visible("hot"), dpu: src.visible("dpu"),
  };
}

/** Field labels left out now, for "Hidden now: ..." */
export function hiddenNow(src) {
  const out = [];
  if (!src.visible("itc")) out.push("road numbers", "direction", "speed", "length", "waysides");
  if (!src.visible("eot")) out.push("EOT unit", "brake pipe");
  if (!src.visible("hot")) out.push("head-end link");
  if (!src.visible("dpu")) out.push("distributed power");
  return out;
}

const trainLink = (t) => `#/train/${t.id}${t.anchor_ms != null ? `?t=${t.anchor_ms}` : ""}`;

// ---------------------------------------------------------------- full view: cards

function nameBlock(t, src, big = "big") {
  const n = trainName(t, src);
  if (n.unnamed) return `<div class="road ${big}">${noneMark("not_heard_yet")}</div>`;
  if (n.text) return `<div class="road ${big}">${esc(n.text)}</div>`;
  const more = n.more.length ? `<div class="more">${n.more.map((l) => roadHtml(l)).join(" · ")}</div>` : "";
  return `<div>${roadHtml(n.lead, big)}</div>${more}`;
}

const ARROWS = {
  true: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12 8 4v16z"/></svg>`,
  false: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 12 16 4v16z"/></svg>`,
};

/** One train card (full view). */
export function cardHtml(t, src, { fresh = false } = {}) {
  const f = liveFields(src);
  const st = stateParts(t, src);
  const rising = t.position?.rising_mileposts;
  const dirTile = f.direction && rising != null
    ? `<div class="dirbig" title="${esc(t.direction?.value || "")} (${rising ? "rising" : "falling"} mileposts)">${ARROWS[rising]}</div>` : "";
  const facts = [];
  const fact = (label, s, body) => facts.push(`<div><small>${label}${s ? ` ${srcChip(s, src.chipLive(s))}` : ""}</small>${body}</div>`);
  if (f.direction) fact("Direction", "itc", t.direction?.value ? `<b>${dirText(t)}</b>` : `<b>${noneMark("not_measured")}</b>`);
  if (f.speed) fact("Speed", "itc", `<b>${speedHtml(t, src)}</b>`);
  if (f.length) fact("Length", "itc", `<b>${lengthHtml(t)}</b>`);
  if (f.eot) {
    const e = eotParts(t);
    fact("EOT", "eot", e ? `<b>${e.unit}</b> <span class="muted">${[e.bp, e.motion].filter(Boolean).join(" · ")}</span>`
      : `<b>${noneWords(t.none?.eot || "not_heard_yet")}</b>`);
  }
  if (f.hot) fact("Head-end link", "hot", `<b>${hotHtml(t)}</b>`);
  if (f.dpu) {
    const d = dpuParts(t);
    fact("Distributed power", "dpu", d ? `<b>${d.notch}</b>${d.more ? ` <span class="muted">· ${d.more}</span>` : ""}` : `<b>${noneMark("no_dpu")}</b>`);
  }
  const nws = (t.waysides || []).length;
  const ft = f.waysides && nws ? `${dotsHtml(nws)} ${nws} wayside${nws > 1 ? "s" : ""} passed` : "";
  return `<article class="tc${fresh ? " arrive" : ""} st-${esc(t.state)}" data-id="${esc(t.id)}">
    <div class="hd">${dirTile}<div>${nameBlock(t, src)}</div>
      <div class="right">${st.badge}<span class="muted st-line">${st.line}</span></div></div>
    ${facts.length ? `<div class="facts">${facts.join("")}</div>` : ""}
    <div class="ft">${ft}<a href="${trainLink(t)}">Open train →</a></div>
  </article>`;
}

// ---------------------------------------------------------------- table view: rows

/** The "Passing now" table (table view): columns of decoders that are not live are left out. */
export function tableHtml(trains, src, { fresh = new Set() } = {}) {
  const f = liveFields(src);
  const cols = [
    ["State", "", null, (t) => { const s = stateParts(t, src); return `${s.badge} <span class="muted st-line">${s.line}</span>`; }, "c1"],
    ["Locomotives", "", f.locos || f.eot || f.dpu, (t) => {
      const n = trainName(t, src);
      if (n.unnamed) return noneMark("not_heard_yet");
      if (n.text) return `<span class="road mid">${esc(n.text)}</span>`;
      return `${roadHtml(n.lead, "mid")}${n.more.length ? ` <span class="more">${n.more.map(plainRoad).map(esc).join(" · ")}</span>` : ""}`;
    }],
    ["Direction", "", f.direction, (t) => dirText(t) || noneMark("not_measured")],
    ["Speed", "num", f.speed, (t) => speedHtml(t, src), null, "speed"],
    ["Length", "num", f.length, (t) => lengthHtml(t), null, "length"],
    ["EOT", "", f.eot, (t) => { const e = eotParts(t); return e ? `${e.unit}${e.motion ? ` <span class="muted">${e.motion}</span>` : ""}` : noneWords(t.none?.eot || "not_heard_yet"); }, null, "EOT"],
    ["Brake pipe", "num", f.bp, (t) => (t.last_pressure != null && t.eot ? `${t.last_pressure} psi` : noneMark()), null, "BP"],
    ["Head-end link", "", f.hot, (t) => hotHtml(t), null, "HOT"],
    ["DPU", "", f.dpu, (t) => { const d = dpuParts(t); return d ? `${d.notch}${d.more ? ` · ${d.more}` : ""}` : noneMark("no_dpu"); }, null, "DPU"],
    ["Waysides", "", f.waysides, (t) => ((t.waysides || []).length ? dotsHtml(t.waysides.length) : noneMark("not_measured")), null, "waysides"],
  ].filter((c) => c[2] !== false);
  const head = cols.map(([h, cls]) => `<th${cls ? ` class="${cls}"` : ""}>${h}</th>`).join("") + "<th></th>";
  const rows = trains.map((t) => `<tr class="row${fresh.has(t.id) ? " new" : ""} st-${esc(t.state)}" data-id="${esc(t.id)}">${cols.map(([, cls, , cell, c1, l]) =>
    `<td${[cls, c1].filter(Boolean).length ? ` class="${[cls, c1].filter(Boolean).join(" ")}"` : ""}${l ? ` data-l="${l}"` : ""}>${cell(t)}</td>`).join("")}
    <td class="hide-n"><a href="${trainLink(t)}">Open →</a></td></tr>`).join("");
  return `<div class="scroll"><table class="cards"><thead><tr>${head}</tr></thead><tbody>${rows}</tbody></table></div>`;
}

// ---------------------------------------------------------------- locomotives on no train

export function locosHtml(locos, now = Date.now()) {
  if (!locos.length) return "";
  const rows = locos.map((l) => {
    const heard = l.parked ? `since ${fmtTime(l.start_ms, { seconds: false })}` : `${fmtTime(l.last_ms, { seconds: false })} · ${ago(l.last_ms, now)}`;
    const parked = l.parked ? ` ${fmtValue("parked", { confidence: "possible", source: "itc", note: "heard for over an hour without a handover" })}` : "";
    const name = l.number ? roadHtml(l) : `<span class="muted">radio only</span>`;
    return `<tr class="row"><td class="c1">${name}${parked}</td><td class="mono" data-l="radio">${esc(l.radio_id)}</td>`
      + `<td data-l="base">${l.base ? esc(l.base) : noneMark("not_heard")}</td><td data-l="heard">${heard}</td></tr>`;
  }).join("");
  return `<table class="cards"><thead><tr><th>Locomotive</th><th>Radio</th><th>Serving base</th><th>Heard</th></tr></thead><tbody>${rows}</tbody></table>`;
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

/** "Earlier today" table. Past records show what was recorded (chips dashed when that decoder is down now). */
export function earlierHtml(records, src) {
  const past = { past: true };
  const chip = (s) => srcChip(s, src.chipLive(s));
  const rows = records.map((t) => {
    const n = trainName(t, src, past);
    // the EOT and DPU columns name those; this column has road numbers or "—"
    const name = n.lead ? `${roadHtml(n.lead)}${n.more.length ? ` <span class="more">+${n.more.length}</span>` : ""}` : noneMark("not_heard");
    const head = t.at_station?.head_ms ?? t.eot?.closest?.ms ?? t.anchor_ms;
    const e = eotParts(t), d = dpuParts(t);
    return `<tr class="row"><td class="c1"><a href="${trainLink(t)}"><b>${fmtTime(head, { seconds: false })}</b></a></td>`
      + `<td data-l="direction">${dirText(t) || noneMark(t.waysides ? "not_measured" : null)}</td><td>${name}</td>`
      + `<td class="num" data-l="speed">${t.speeds?.wayside ? speedHtml(t, src, past) : noneMark(t.none?.speed_wayside)}</td>`
      + `<td class="num" data-l="length">${t.length?.block ? lengthHtml(t) : noneMark(t.none?.length)}</td>`
      + `<td data-l="EOT">${e ? e.unit : noneMark(t.none?.eot)}</td><td data-l="DPU">${d ? d.notch : noneMark()}</td>`
      + `<td data-l="sources">${(t.sources || []).map(chip).join(" ")}</td></tr>`;
  }).join("");
  return `<div class="scroll"><table class="cards"><thead><tr><th>${esc(withStation("Head at station"))}</th><th>Direction</th><th>Locomotives</th><th class="num">Speed</th><th class="num">Length</th><th>EOT</th><th>DPU</th><th>Sources</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

/** Empty "Passing now": "No trains near the station. Last: XR 6021 north at 13:05." */
export function emptyText(last, src, label = stationName()) {
  const near = label === "station" ? "the station" : esc(label);
  if (!last) return `No trains near ${near}.`;
  const n = trainName(last, src, { past: true });
  const name = n.unnamed ? "a train" : n.text ? esc(n.text) : esc(plainRoad(n.lead));
  const dir = last.direction?.value ? ` ${esc(last.direction.value)}bound` : "";
  const at = last.at_station?.head_ms ?? last.anchor_ms;
  return `No trains near ${near}. Last: ${name}${dir} at ${fmtTime(at, { seconds: false })}.`;
}
