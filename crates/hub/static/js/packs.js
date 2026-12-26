// Rail data packs: a file with the signal sites and directions of one line, made by another person (Signals, card
// "Rail information"; docs/technical/data-packs.md). A pack comes from outside: all of its text is escaped here.
// Pure: no DOM, testable with node.

import { esc, fmtDate, num } from "./fmt.js";
import { cap, count, siteWord } from "./words.js";

const VALUE = {
  name: "name", milepost: "mile marker", position: "position", layout: "number of switches and signals",
  signal_directions: "signals with a direction of their own",
  rising: "direction of rising numbers", falling: "direction of falling numbers", first_signal: "direction of signal 1", equations: "milepost equations",
};
const SHOWN = 20;

/** A local value or one of the pack, as text. */
export function valueText(what, v) {
  if (v == null || v === "") return "none";
  if (what === "position") return v.map((x) => num(x, 5)).join(", ");
  if (what === "layout") { const [a, b] = String(v).split(","); return `${count(+a, "switch", "switches")}, ${count(+b, "signal")}`; }
  return String(v);
}

/** The local values that are not the same as those of the pack. */
export function differencesHtml(list) {
  if (!list?.length) return "";
  const li = (d) => `<li>${d.wiu ? `${esc(cap(siteWord(d)))}, ` : ""}${VALUE[d.value] || esc(d.value)}: yours is ${esc(valueText(d.value, d.local))}, the pack has ${esc(valueText(d.value, d.pack))}</li>`;
  return `<details><summary>${count(list.length, "value")} of yours ${list.length === 1 ? "is" : "are"} different. fredhub uses yours.</summary><ul>${list.slice(0, SHOWN).map(li).join("")}</ul>`
    + `${list.length > SHOWN ? `<p>And ${list.length - SHOWN} more.</p>` : ""}</details>`;
}

const title = (p) => `<b>${esc(cap(p.name))}</b> <span class="muted">Railroad ${esc(p.railroad)}, line ${esc(p.line)}, revision ${esc(p.revision)}</span>`;

/** One installed pack. `canChange`: the hub has a token, so the page can remove it. */
export function packHtml(p, canChange) {
  const sources = Object.values(p.sources || {});
  return `<div class="rail-pack"><p>${title(p)}</p>`
    + `<p>${count(p.sites, "signal site")}. Directions: ${p.directions === "confirmed" ? "yes" : p.directions ? "yes, estimated" : "not in the pack"}. Installed ${esc(fmtDate(p.imported_ms))}.</p>`
    + `<p class="muted">License: ${esc(p.license)}. ${(p.attribution || []).length ? `${esc(p.attribution.join(", "))}. ` : ""}${sources.length ? `Sources: ${esc(sources.join("; "))}.` : ""}</p>`
    + differencesHtml(p.differences)
    + (canChange ? `<p class="links"><button type="button" class="btn" data-pack-remove="${esc(p.railroad)}:${esc(p.line)}">Remove</button></p>` : "") + "</div>";
}

/** What an import does, from the answer to a check. */
export function checkHtml(c) {
  const { new: added, changed, removed } = c.changes;
  const what = [added && `${added} new`, changed && `${changed} changed`, removed && `${removed} removed`].filter(Boolean).join(", ");
  return `<p>${title(c)}${c.replaces != null ? ` <span class="muted">in place of revision ${esc(c.replaces)}</span>` : ""}</p>`
    + `<p>${count(c.sites, "signal site")}, ${count(c.values, "value")}. ${what ? `Values that fredhub uses: ${what}. It builds the trains again after the import.` : "No value that fredhub uses changes."}</p>`
    + (c.not_used ? `<p>${count(c.not_used, "value")} marked “unknown” in the pack: fredhub does not use ${c.not_used === 1 ? "it" : "them"}.</p>` : "")
    + `<p class="muted">License: ${esc(c.license)}</p>${differencesHtml(c.differences)}`;
}

/** The part of the card. `d`: /api/itc/packs. */
export function packsHtml(d) {
  if (!d) return `<p class="muted">Please wait…</p>`;
  const list = d.packs || [];
  return `<p>A data pack is a file with the mile markers, positions and directions of one line, made by another person. What you imported yourself always comes first, and a pack never changes it. Use only a pack from a person that you trust: wrong values give wrong trains.</p>`
    + (list.length ? list.map((p) => packHtml(p, d.import)).join("") : `<p>No pack is installed.</p>`)
    + (d.import
      ? `<form id="pk-form"><label>Pack file <input type="file" class="input" name="file" accept=".json,application/json"></label>`
        + `<label>Import token <input type="password" class="input" name="token" autocomplete="off" spellcheck="false"></label>`
        + `<p class="muted">The token is the value of <code>FREDHUB_INGEST_TOKEN</code>. Removing a pack needs it too.</p>`
        + `<p class="links"><button type="submit" class="btn">Check the file</button></p></form>`
      : `<p>To import or remove a pack on this page, set <code>FREDHUB_INGEST_TOKEN</code>. Without it, use the command <code>fredhub --import-pack FILE</code>.</p>`)
    + `<div id="pk-check" hidden></div><p id="pk-msg" role="status"></p>`;
}

/** Why the hub refused. */
export function refusal(status, text) {
  if (status === 400) return `Refused: ${text}`;
  if (status === 401) return "The token is not correct.";
  if (status === 413) return "The file is too large for a pack.";
  if (status === 404) return "Not found. Load this page again.";
  return `fredhub answered with an error (${status}).`;
}
