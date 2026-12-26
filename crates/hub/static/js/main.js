// fredhub browser entry (native ES modules, no build step). Builds the shell, keeps the source
// state current (/api/config every 30 s + `decoder` events + a tick) and routes the hash. The
// pages subscribe to the live socket messages they use.

import { api, connectLive, onLive, onLiveState, onReconnect } from "./api.js";
import { esc, setZone, setSpeedUnits, setMaxMiles, setStationLabel, withStation } from "./fmt.js";
import { redirectFor, resolve } from "./router.js";
import { fromConfig, applyDecoder, tick } from "./sources.js";
import { sources, config } from "./store.js";
import { initRailroad } from "./railroads.js";
import { initTheme } from "./theme.js";
import { buildShell, setActive, setTitle, setIntro, renderSources, renderConn, renderVersion } from "./shell.js";
import { initTips } from "./tips.js";
import { PAGES } from "./pages.js";
import { every, whenShown } from "./hidden.js";
import { checkFiles, loadNew } from "./update.js";
import { onLiveBeacon, parkMap } from "./map.js";

let $page = document.getElementById("page");
let current = null; // resolved route on screen
let seq = 0;
let failed = false; // the page on screen could not load
const errDetails = (e) => `<details><summary>Technical details</summary><p class="mono faint">${esc(e.message)}</p></details>`;

const is404 = (e) => e.status === 404 || /: 404$/.test(e.message);
const retry = () => { if (failed) render(); };

async function render() {
  const to = redirectFor(location.hash);
  if (to) { location.replace(to); return; } // replace: Back does not bounce through the old route
  const r = resolve(location.hash);
  if (current && current.page !== r.page && loadNew()) return;
  const n = ++seq;
  failed = false;
  current = { ...r, hash: location.hash };
  const P = PAGES[r.page] || PAGES.live;
  parkMap();
  setActive(r.nav);
  setTitle(P.title);
  setIntro(withStation(P.intro || ""));
  // A new element for each page: the handlers of the last page go with the old one, and an answer that
  // comes late finds that its element is not in the document any more (`isConnected`).
  const old = $page;
  $page = old.cloneNode(true); // the old content stays in view until the new page draws
  $page.className = "";
  for (const k of Object.keys($page.dataset)) delete $page.dataset[k];
  old.replaceWith($page);
  const right = document.getElementById("page-right");
  right.innerHTML = "";
  right.onclick = right.onchange = null;
  try {
    await P.render(r.params, r.query, $page);
  } catch (e) {
    if (n !== seq) return;
    failed = !is404(e); // a hub that starts needs some time before it has everything
    if (failed) setTimeout(() => { if (n === seq && !whenShown(retry)) retry(); }, 10_000);
    $page.innerHTML = is404(e)
      ? `<section class="card placeholder"><h2>Not found</h2><div class="body"><p>fredhub does not have this item. fredhub deletes old data after some time.</p>${errDetails(e)}</div></section>`
      : `<section class="card"><div class="body err-box"><p>fredhub cannot show this page now. It tries again automatically.</p>${errDetails(e)}</div></section>`;
  }
}

async function loadConfig() {
  try {
    const c = await api("api/config");
    config.current = c;
    setZone(c.timezone);
    setSpeedUnits(c.speed_units);
    setStationLabel(c.station_label);
    setMaxMiles(c.approach_max_mi);
    checkFiles(c.files);
    const ver = c.version ?? (await api("api/stats").catch(() => ({}))).version; // hubs before 0.12.0
    renderVersion(ver);
    sources.set(fromConfig(c));
    return true;
  } catch (_) { return false; }
}

function showSources() {
  if (!whenShown(showSources)) renderSources(sources.get());
}

// the shell follows the source state; a page re-renders when the view mode changes
sources.subscribe((s, wasMode) => {
  showSources();
  if (current && wasMode && wasMode !== s.mode) render();
});

onLive((m) => {
  if (m.kind === "decoder") sources.set(applyDecoder(sources.get(), m));
  else if (m.kind === "itc") onLiveBeacon(m);
  // the pages that use the other messages subscribe themselves
});
onLiveState((up) => { renderConn(up); if (up) loadConfig(); });
onReconnect(retry);

PAGES[resolve(location.hash).page]?.load?.().catch(() => {}); // at the same time as the settings
buildShell();
initTips();
initTheme();
initRailroad();
renderConn();
every(() => renderConn(), 1000);
every(() => sources.set(tick(sources.get())), 10_000, { reloads: true });
every(loadConfig, 30_000, { reloads: true });
window.addEventListener("hashchange", () => { window.scrollTo(0, 0); render(); });

await loadConfig();
render();
connectLive();
