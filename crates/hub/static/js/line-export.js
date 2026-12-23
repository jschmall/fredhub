// Download the imported data of one line as the files of the import (Signals, card "Rail information";
// docs/line-data.md, "Export a line"). The hub writes the files (`line_export.rs`): this makes the links.
// Pure: no DOM, testable with node.

import { esc } from "./fmt.js";
import { cap } from "./words.js";

const IMPORTED = ["name", "subdivision", "milepost", "lat", "lon", "position_source", "position_confidence", "position_error_m", "layout_override"];

/** The lines with imported data, heard or not. `waysides`: /api/itc/waysides; `lines`: `lines` of /api/itc/waysides/history. */
export function exportRows(waysides, lines) {
  return (lines || []).map((l) => ({
    key: l.key, railroad: l.railroad, line: l.line, label: l.label, directions: !!l.line_data,
    sites: (waysides || []).some((w) => w.railroad === l.railroad && w.line === l.line && IMPORTED.some((k) => w[k] != null)),
  })).filter((r) => r.sites || r.directions);
}

/** The part of the card; empty when nothing was imported. */
export function exportHtml(rows) {
  if (!rows.length) return "";
  const link = (r, path, text, more = "") => `<a class="btn" download href="api/itc/${path}/export?line=${encodeURIComponent(r.key)}${more}">${text}</a>`;
  return `<div class="body su-help rail-todo rail-export"><h3>Export a line</h3>`
    + `<p>Download what you imported for a line, to keep it or to give it to someone. The files do not have your position, the trains, or the signal sites that you only heard. They do show a line near you. Read them before you share them, because they have the names and sources that you wrote.</p>`
    + rows.map((r) => `<p class="links"><b>${esc(cap(r.label))} <span class="muted">Railroad ${esc(r.railroad)}, line ${esc(r.line)}</span></b>`
      + (r.sites ? link(r, "waysides", "Signal sites") : "")
      + (r.directions ? link(r, "lines", "Directions") + link(r, "lines", "Directions with your note", "&amp;notes=1") : "") + "</p>").join("")
    + "</div>";
}
