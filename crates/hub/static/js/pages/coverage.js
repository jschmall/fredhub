// The page "What can I hear?" (#/coverage). Asks the public rail map only when the user selects the
// button, and never with the map off (FREDHUB_MAP=off means: no request to other servers).

import { errorHtml, esc } from "../fmt.js";
import { config } from "../store.js";
import { parsePosition, queryUrl, railroadsNear, resultHtml } from "../coverage-model.js";

const MAX_PAGES = 6; // 2,000 lines each; New York needs one

async function page(url) {
  const r = await fetch(url, { signal: AbortSignal.timeout(30_000), referrerPolicy: "no-referrer" });
  if (!r.ok) throw new Error(`rail map: ${r.status}`);
  const j = await r.json(); // errors come with status 200
  if (!Array.isArray(j.features)) throw new Error(`rail map: ${j.error?.code ?? "no data"}`);
  return j;
}

async function features(pos) {
  const out = [];
  for (let i = 0; i < MAX_PAGES; i++) {
    const url = queryUrl(pos, out.length);
    const j = await page(url).catch(() => page(url)); // the server fails sometimes: try one more time
    out.push(...j.features);
    if (!j.exceededTransferLimit || !j.features.length) return out;
  }
  throw new Error("rail map: too much data");
}

export function renderCoverage(el) {
  const c = config.current;
  if (c?.map_off) {
    el.innerHTML = `<section class="card"><div class="body">The map is off in the settings of fredhub, so this page does not ask the rail map.</div></section>`;
    return;
  }
  const own = c?.lat != null && c?.lon != null ? `${c.lat}, ${c.lon}` : "";
  el.innerHTML = `<section class="card"><form class="filters" id="cov-form"><label for="cov-pos">Position</label>
<input class="input" id="cov-pos" autocomplete="off" placeholder="40.00, -100.00" value="${esc(own)}"><button class="btn">Check this position</button></form>
<p class="card-intro cov-foot">The button sends this position to the public rail map of the U.S. Department of Transportation, on a server of Esri.</p></section>
<div id="cov-out" aria-live="polite"></div>`;
  const out = el.querySelector("#cov-out");
  let run = 0;
  el.querySelector("#cov-form").addEventListener("submit", async (e) => {
    e.preventDefault();
    const mine = ++run;
    const pos = parsePosition(el.querySelector("#cov-pos").value);
    if (pos.error) { out.innerHTML = `<section class="card"><div class="body">${esc(pos.error)}</div></section>`; return; }
    out.innerHTML = `<p class="muted">Please wait…</p>`;
    let html;
    try { html = resultHtml(railroadsNear(pos, await features(pos))); } catch (err) {
      html = `<section class="card">${errorHtml(err, "The rail map did not answer. Try again in one minute.")}</section>`;
    }
    if (mine === run && out.isConnected) out.innerHTML = html;
  });
}
