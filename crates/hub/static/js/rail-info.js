// The rail information that fredhub needs to find trains from the signals, and what of it is missing
// (Signals, card "Rail information"; docs/technical/web-ui.md). Only for signal sites that were heard.
// Pure: no DOM, testable with node.

import { esc } from "./fmt.js";
import { cap, count } from "./words.js";
import { copyHtml } from "./copy.js";

const DOCS = "https://github.com/jschmall/fredhub/blob/main/docs/";
const docLink = (path, text) => `<a href="${DOCS}${path}" target="_blank" rel="noreferrer">${text} →</a>`;

/** The meaning of the signal codes heard from these sites: "known", "part", "unknown", or "none" (no code heard). */
export function codesState(sites) {
  const heard = sites.flatMap((w) => w.devices || []).filter((d) => d.device === "signal" && d.code != null);
  if (!heard.length) return "none";
  const known = heard.filter((d) => d.aspect).length;
  return known === heard.length ? "known" : known ? "part" : "unknown";
}

const hasPos = (w) => w.lat != null && w.lon != null;

/**
 * One row for each line with a heard signal site. `waysides`: /api/itc/waysides; `lines`: `lines` of
 * /api/itc/waysides/history (the names, the imported directions, and the order).
 */
export function railRows(waysides, lines) {
  return (lines || []).map((l) => {
    const sites = (waysides || []).filter((w) => w.last_ms != null && w.railroad === l.railroad && w.line === l.line);
    return {
      railroad: l.railroad, line: l.line, label: l.label, heard: sites.length,
      miles: sites.filter((w) => w.milepost != null).length, positions: sites.filter(hasPos).length,
      directions: !!l.line_data, codes: codesState(sites),
      missing: sites.filter((w) => w.milepost == null || !hasPos(w)),
    };
  }).filter((r) => r.heard);
}

const cell = (s) => String(s ?? "").replace(/\s+/g, " ").trim();
/** The start of waysides-in.tsv (docs/line-data.md): the sites without a mile marker or position, with what fredhub has. */
export const sitesTsv = (rows) => ["wiu\tname\tmilepost", ...rows.flatMap((r) => r.missing).map((w) => [w.wiu, cell(w.name), w.milepost ?? ""].join("\t"))].join("\n");
/** The start of lines.tsv: the import refuses a row without `first_signal`. `first`: the learned ones (`firstSignals`). */
export const linesTsv = (rows, first = {}) => ["railroad\tline\trising\tfalling\tfirst_signal", ...rows.filter((r) => !r.directions).map((r) => `${r.railroad}\t${r.line}\t\t\t${first[`${r.railroad}:${r.line}`] || ""}`)].join("\n");

const CODES = { known: "Known", part: "Some are unknown", unknown: "Unknown", none: "No code heard" };

/** What is missing, for the title of the card; [] when nothing is. `station`: the position of the receiver is configured. */
export function missingParts(rows, station) {
  return [
    !station && "position of the receiver",
    rows.some((r) => r.miles < r.heard) && "mile markers",
    rows.some((r) => r.positions < r.heard) && "positions",
    rows.some((r) => !r.directions) && "directions",
    rows.some((r) => r.codes === "unknown" || r.codes === "part") && "signal codes",
  ].filter(Boolean);
}

/** The text at the right of the title. */
export function railSummary(rows, station) {
  const m = missingParts(rows, station);
  if (m.length) return `Missing: ${m.join(", ")}`;
  return rows.length ? "Complete" : "No signal site heard";
}

/** The body of the card. `first`: see `linesTsv`. */
export function railHtml(rows, station, first = {}) {
  const part = (n, of) => `<span class="${n < of ? "bad" : "ok"}">${n} of ${of}</span>`;
  const table = rows.length ? `<div class="scroll"><table class="cards"><thead><tr><th>Line</th><th>Signal sites heard</th><th>With mile marker</th><th>With position</th><th>Directions</th><th>Signal codes</th></tr></thead><tbody>${rows.map((r) => `<tr class="row">`
    + `<td class="c1"><b>${esc(cap(r.label))}</b> <span class="muted">Railroad ${esc(r.railroad)}, line ${esc(r.line)}</span></td>`
    + `<td data-l="Signal sites heard">${r.heard}</td><td data-l="With mile marker">${part(r.miles, r.heard)}</td><td data-l="With position">${part(r.positions, r.heard)}</td>`
    + `<td data-l="Directions"><span class="${r.directions ? "ok" : "bad"}">${r.directions ? "Yes" : "Missing"}</span></td>`
    + `<td data-l="Signal codes"><span class="${r.codes === "known" ? "ok" : r.codes === "none" ? "muted" : "bad"}">${CODES[r.codes]}</span></td></tr>`).join("")}</tbody></table></div>`
    : `<p class="card-intro">fredhub has heard no signal site. When it hears one, this list shows what is missing for its line.</p>`;
  const sites = rows.reduce((n, r) => n + r.missing.length, 0);
  const noDir = rows.filter((r) => !r.directions).length;
  const todo = [];
  if (!station) todo.push(`<h3>Position of the receiver</h3><p>fredhub needs it to find the line near you. <a href="#/setup">Go to Setup →</a></p>`);
  if (sites) {
    todo.push(`<h3>Mile markers and positions</h3><p>${count(sites, "signal site")} without a mile marker or a position. These are the first lines of the file for signal sites. Add the mile markers that you know. Write ~ before a number that is not exact.</p>${copyHtml("ri-sites", sitesTsv(rows))}`);
  }
  if (noDir) {
    todo.push(`<h3>Directions</h3><p>${count(noDir, "line")} without directions. These are the first lines of the file for lines. Fill in the empty columns.${rows.some((r) => !r.directions && first[`${r.railroad}:${r.line}`]) ? " fredhub estimated <code>first_signal</code> from the trains." : ""}</p>${copyHtml("ri-lines", linesTsv(rows, first))}`);
  }
  if (sites || noDir) todo.push(`<p>The guide tells you where to find this information, how to calculate the positions, and how to import the files. ${docLink("line-data.md", "Open the guide")}</p>`);
  if (rows.some((r) => r.codes === "unknown" || r.codes === "part")) {
    todo.push(`<h3>Signal codes</h3><p>You cannot import the meaning of signal codes. If all codes of a line are unknown, fredhub cannot find its trains, also with the other information. ${docLink("technical/itc-railroads.md", "See how to help")}</p>`);
  }
  return `<p class="card-intro">The radio messages do not tell where a signal is. Without this information, fredhub cannot show the positions, arrival times or compass directions of trains.</p>${table}${todo.length ? `<div class="body su-help rail-todo">${todo.join("")}</div>` : ""}`;
}
