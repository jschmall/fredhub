// fredhub browser entry (native ES modules, no build step). Builds the shell, keeps the source
// state current (/api/config every 30 s + `decoder` events + a tick) and routes the hash. The
// pages subscribe to the live socket messages they use.

import { api, connectLive, onLive, onLiveState } from "./api.js";
import { esc, setZone, setSpeedUnits, setStationLabel } from "./fmt.js";
import { redirectFor, resolve } from "./router.js";
import { fromConfig, applyDecoder, tick, ALL } from "./sources.js";
import { sources, config } from "./store.js";
import { initTheme } from "./theme.js";
import { buildShell, setActive, setTitle, renderSources, renderConn } from "./shell.js";
import { PAGES } from "./pages.js";
import { onLiveBeacon, parkMap } from "./map.js";

const $page = document.getElementById("page");
let current = null; // resolved route on screen
let seq = 0;

async function render() {
  const to = redirectFor(location.hash);
  if (to) { location.replace(to); return; } // replace: Back does not bounce through the old route
  const r = resolve(location.hash);
  const n = ++seq;
  current = { ...r, hash: location.hash };
  const P = PAGES[r.page] || PAGES.live;
  parkMap();
  setActive(r.nav);
  setTitle(P.title);
  $page.className = "";
  delete $page.dataset.page;
  const right = document.getElementById("page-right");
  right.innerHTML = "";
  right.onclick = null;
  try {
    await P.render(r.params, r.query, $page);
  } catch (e) {
    if (n !== seq) return;
    $page.innerHTML = /: 404$/.test(e.message) || e.status === 404
      ? `<section class="card placeholder"><h2>Not found</h2><div class="body"><p>The hub has no such item (it may have been pruned, or the link is from another hub).</p><p class="mono faint">${esc(e.message)}</p></div></section>`
      : `<section class="card"><div class="body err-box">${esc(e.message)}</div></section>`;
  }
}

async function loadConfig() {
  try {
    const c = await api("api/config");
    config.current = c;
    setZone(c.timezone);
    setSpeedUnits(c.speed_units);
    setStationLabel(c.station_label);
    const ver = c.version ?? (await api("api/stats").catch(() => ({}))).version; // hubs before 0.12.0
    document.getElementById("ver").textContent = ver ? `v${ver}` : "";
    sources.set(fromConfig(c));
    return true;
  } catch (_) { return false; }
}

// the shell follows the source state; a page re-renders when the view mode changes
sources.subscribe((s, wasMode) => {
  renderSources(s);
  // the nav count of Decoders: decoders that reported and are not live now
  const down = ALL.filter((k) => s.src[k].last_ms != null && !s.src[k].live).length;
  const dc = document.getElementById("dec-cnt");
  if (dc) dc.innerHTML = down ? `<span class="bad">${down} not live</span>` : "";
  if (current && wasMode && wasMode !== s.mode) render();
});

onLive((m) => {
  if (m.kind === "decoder") sources.set(applyDecoder(sources.get(), m));
  else if (m.kind === "itc") onLiveBeacon(m);
  // the pages that use the other messages subscribe themselves
});
onLiveState((up) => { renderConn(up); if (up) loadConfig(); });

buildShell();
initTheme();
renderConn();
setInterval(() => renderConn(), 1000);
setInterval(() => sources.set(tick(sources.get())), 10_000);
setInterval(loadConfig, 30_000);
window.addEventListener("hashchange", () => { window.scrollTo(0, 0); render(); });

await loadConfig();
render();
connectLive();
