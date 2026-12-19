// Live (#/): until the Live table view lands (0.13.0), a placeholder plus the map from before 0.12.0.
// The map follows the source rule: shown in full view only (ITC, EOT and HOT all live).

import { esc, num } from "../fmt.js";
import { config, sources } from "../store.js";
import { showMap } from "../map.js";
import { setRoute } from "../legacy/common.js";

export function liveSub(cfg) {
  const l = cfg?.line;
  if (!l) return "";
  const dir = l.rising && l.falling ? ` · ${esc(l.falling)} ◀ ▶ ${esc(l.rising)}` : "";
  return `Line ${esc(l.railroad)}-${esc(l.line)} · ${esc(cfg.station_label || "station")} at MP ${num(l.station_milepost, 2)}${dir}`;
}

export async function renderLive(el) {
  setRoute("live");
  const full = sources.fullView();
  el.innerHTML = `
    <section class="card placeholder"><h2>Passing now</h2><div class="body">
      <p>The Live page is being rebuilt: train cards and tables with live updates come next, then train positions on the map and the line diagram.</p>
      <p>Until then: <a href="#/trains">every train passage</a>, <a href="#/equipment/locos">locomotives</a>, <a href="#/waysides">waysides</a>.</p>
    </div></section>
    ${full ? `<div id="mapslot"></div>` : `<section class="card placeholder"><h2>Map</h2><div class="body"><p>The map shows while the EOT, HOT and ITC decoders are all live (full view).</p></div></section>`}`;
  document.getElementById("page-sub").innerHTML = liveSub(config.current);
  if (full) await showMap(document.getElementById("mapslot"));
}
