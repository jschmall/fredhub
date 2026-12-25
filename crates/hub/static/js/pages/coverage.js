// The page "What can I hear?" (#/coverage). Asks the public rail map only when the user selects the
// button, and never with the map off (FREDHUB_MAP=off means: no request to other servers).

import { errorHtml, esc } from "../fmt.js";
import { config } from "../store.js";
import { addressPosition, isAddress, parsePosition, parseZip, queryUrl, railroadsNear, resultHtml, zipPosition, zipUrl } from "../coverage-model.js";

const MAX_PAGES = 6; // 2,000 lines each; New York needs one

async function page(url, what = "rail map") {
  const r = await fetch(url, { signal: AbortSignal.timeout(30_000), referrerPolicy: "no-referrer" });
  if (!r.ok) throw new Error(`${what}: ${r.status}`);
  const j = await r.json(); // errors come with status 200
  if (!Array.isArray(j.features)) throw new Error(`${what}: ${j.error?.code ?? "no data"}`);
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

async function zipCode(zip) {
  const ask = () => page(zipUrl(zip), "ZIP codes");
  return zipPosition((await ask().catch(ask)).features);
}

/** The hub asks the Census Bureau: its address service does not answer a page. */
async function address(text) {
  const r = await fetch("api/place", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ address: text.trim() }), signal: AbortSignal.timeout(30_000) });
  return addressPosition(r.status, r.ok ? await r.json() : null);
}

/** The place of this phone or computer, as text for the field. */
const browserPosition = () => new Promise((done, fail) => {
  navigator.geolocation.getCurrentPosition(({ coords: c }) => done(`${c.latitude.toFixed(4)}, ${c.longitude.toFixed(4)}`), fail, { timeout: 20_000, maximumAge: 60_000 });
});

export function renderCoverage(el) {
  const c = config.current;
  if (c?.map_off) {
    el.innerHTML = `<section class="card"><div class="body">The map is off in the settings of fredhub, so this page does not ask the rail map.</div></section>`;
    return;
  }
  const own = c?.lat != null && c?.lon != null ? `${c.lat}, ${c.lon}` : "";
  const geo = window.isSecureContext && "geolocation" in navigator; // browsers give a location to a secure page only
  el.innerHTML = `<section class="card"><form class="filters" id="cov-form"><label for="cov-pos">Position, address or ZIP code</label>
<input class="input" id="cov-pos" autocomplete="off" placeholder="40.00, -100.00" value="${esc(own)}"><button class="btn">Check this place</button>${geo ? `<button type="button" class="btn" id="cov-geo">Use my location</button>` : ""}</form>
<p class="card-intro cov-foot">${geo ? "The buttons send" : "The button sends"} the position to the public rail map of the U.S. Department of Transportation, on a server of Esri. A ZIP code or an address goes to the U.S. Census Bureau first,
and your fredhub passes on the address. It does not store them.${geo ? "" : " To use the location of this phone or computer, open fredhub with an address that starts with https."}</p></section>
<div id="cov-out" aria-live="polite"></div>`;
  const out = el.querySelector("#cov-out");
  let run = 0;
  const field = el.querySelector("#cov-pos");
  const note = (text) => `<section class="card"><div class="body">${esc(text)}</div></section>`;
  const failed = (err, text) => `<section class="card">${errorHtml(err, text)}</section>`;
  /** The answer for the text in the field, as HTML. */
  async function answer(text) {
    const zip = parseZip(text);
    let pos;
    try { pos = zip ? await zipCode(zip) : isAddress(text) ? await address(text) : parsePosition(text); } catch (err) { return failed(err, "The Census Bureau did not answer. Try again in one minute, or write a position."); }
    if (pos.error) return note(pos.error);
    const about = zip ? `<p class="muted cov-src">This is for the middle of ZIP code ${zip} (${pos.lat.toFixed(2)}, ${pos.lon.toFixed(2)}). At your place, the distances can be some miles different.</p>`
      : pos.matched ? `<p class="muted cov-src">This is for ${esc(pos.matched)}.</p>` : "";
    try { return about + resultHtml(railroadsNear(pos, await features(pos))); } catch (err) { return failed(err, "The rail map did not answer. Try again in one minute."); }
  }
  /** Only the newest question gets its answer on the page. */
  async function show(work) {
    const mine = ++run;
    out.innerHTML = `<p class="muted">Please wait…</p>`;
    const html = await work(() => mine === run && out.isConnected);
    if (mine === run && out.isConnected) out.innerHTML = html;
  }
  el.querySelector("#cov-form").addEventListener("submit", (e) => { e.preventDefault(); show(() => answer(field.value)); });
  el.querySelector("#cov-geo")?.addEventListener("click", () => show(async (wanted) => {
    let text;
    try { text = await browserPosition(); } catch (_) { return note("The browser did not give a location. Write a position or a ZIP code."); }
    if (!wanted()) return "";
    field.value = text;
    return answer(text);
  }));
}
