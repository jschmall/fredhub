// What fredhub learned about each line from the trains (Signals, card "Rail information"): the order of the signal
// sites, which way each signal faces, and which way the trains went. From /api/itc/lines/learned. Always estimated:
// an order has two ends, but no north or south. Pure: no DOM, testable with node.

import { esc, fmtDate, fmtHm } from "./fmt.js";
import { cap, count } from "./words.js";

/** The short name of a site: its imported name (not "intermediate", which many have), else its number. */
export const shortSite = (w) => { const n = String(w?.name || "").trim(); return n && !/^intermediate\b/i.test(n) ? n : String(w?.wiu || "?"); };

const WHY = {
  few_trains: "too few trains",
  not_linked: "its signals do not follow those of other sites",
  other_track: "it shares almost no trains with the sites near it, so it is possibly on another track",
};

const signalsHtml = (w, facing) => {
  const s = (w.signals || []).filter((x) => x.facing === facing);
  return s.length ? s.map((x) => `${x.n} <span class="muted">(${count(x.trains, "train")})</span>`).join(", ") : `<span class="muted">—</span>`;
};

/** One part of a line: its waysides in order, and its newest trains. */
export function partHtml(p) {
  const first = shortSite(p.waysides[0]), last = shortSite(p.waysides[p.waysides.length - 1]);
  const unknown = (w) => (w.signals || []).filter((x) => !x.facing).map((x) => x.n).join(", ");
  const rows = p.waysides.map((w) => `<tr class="row"><td class="c1"><b>${esc(shortSite(w))}</b></td><td data-l="Minutes">${Math.round(w.minutes)}</td>`
    + `<td data-l="To ${esc(last)}">${signalsHtml(w, "rising")}</td><td data-l="To ${esc(first)}">${signalsHtml(w, "falling")}</td>`
    + `<td data-l="Direction unknown">${unknown(w) || `<span class="muted">—</span>`}</td></tr>`).join("");
  const trains = (p.trains || []).slice(0, 5).map((t) => `<li>${esc(fmtDate(t.start_ms))}, ${esc(fmtHm(t.start_ms))} to ${esc(fmtHm(t.end_ms))}: towards ${esc(t.direction === "rising" ? last : first)}, past ${count(t.waysides, "signal site")}</li>`).join("");
  const differs = (p.differs || []).map((d) => `<li>${esc(shortSite(d))}, signal ${esc(d.n)}: the trains show the other direction (${count(d.trains, "train")})</li>`).join("");
  return `<p><b>${count(p.waysides.length, "signal site")} in order</b>, from ${esc(first)} to ${esc(last)}. ${count(p.trains_rising + p.trains_falling, "train")}: ${p.trains_rising} towards ${esc(last)}, ${p.trains_falling} towards ${esc(first)}.</p>`
    + (differs ? `<p class="bad">Not the same as the imported directions. fredhub uses the imported ones:</p><ul>${differs}</ul>` : "")
    + (trains ? `<p>Newest trains:</p><ul>${trains}</ul>` : "")
    + `<div class="scroll learned-sites"><table class="cards"><thead><tr><th>Signal site</th><th>Minutes from the first</th><th>Signals for trains to ${esc(last)}</th><th>Signals for trains to ${esc(first)}</th><th>Direction unknown</th></tr></thead><tbody>${rows}</tbody></table></div>`;
}

const STATE = {
  no_codes: "The meaning of this railroad's signal codes is not known, so fredhub cannot see its trains.",
  too_few_trains: "Not enough trains yet. fredhub needs at least 4 trains in the same direction past 4 signal sites. On a quiet line this can take some days.",
};

/** The section of the card. `d`: the API answer; `lines`: the names of the lines (`railRows`). */
export function learnedHtml(d, lines = []) {
  if (!d) return `<p class="muted">Please wait…</p>`;
  const intro = `<p>fredhub looks at the times when signals change as trains pass, in the last ${esc(d.days)} days. From these it estimates the order of the signal sites and the direction of each signal. It cannot find mile markers, or which end is north. When the trains do not show something clearly, it stays unknown.</p>`;
  if (!d.lines?.length) return `${intro}<p>fredhub has heard no signal changes.</p>`;
  return intro + d.lines.map((l) => {
    const label = lines.find((r) => r.railroad === l.railroad && r.line === l.line)?.label || `line ${l.line}`;
    const out = (l.unplaced || []).filter(() => l.parts.length);
    const groups = Object.keys(WHY).map((k) => [k, out.filter((u) => u.reason === k)]).filter(([, u]) => u.length);
    return `<h4>${esc(cap(label))} <span class="muted">Railroad ${esc(l.railroad)}, line ${esc(l.line)}</span></h4>`
      + (l.parts.length ? l.parts.map(partHtml).join("") : `<p>${STATE[l.state] || STATE.too_few_trains}</p>`)
      + (l.parts.length > 1 ? `<p>fredhub does not know how these ${l.parts.length} parts connect.</p>` : "")
      + (groups.length ? `<p>Without a place in the order:</p><ul>${groups.map(([k, u]) => `<li>${u.map((w) => esc(shortSite(w))).join(", ")}: ${WHY[k]}</li>`).join("")}</ul>` : "");
  }).join("");
}

/** `first_signal` for the lines file, "railroad:line" -> value: only when one part has the order of the group numbers. */
export function firstSignals(d) {
  const out = {};
  for (const l of d?.lines || []) if (l.parts.length === 1 && l.parts[0].first_signal) out[`${l.railroad}:${l.line}`] = l.parts[0].first_signal;
  return out;
}
