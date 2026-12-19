// Live (#/): trains approaching, passing and just passed, locomotives on no train, and the
// trains of earlier today (docs/ui-design.md, "Live"). Table view (any of ITC, EOT, HOT not
// live): "Passing now" is a table; full view: train cards (the map and the line diagram around
// them come with the full view build). Data: /api/trains/active and /api/trains?hours=24 at
// start and on each socket (re)connect, then `train`, `loco` and frame events; a tick moves the
// ETAs and drops trains whose time is up when no event says so.

import { api, onLive, onLiveState } from "../api.js";
import { esc, num, LEGEND } from "../fmt.js";
import { config, sources, live } from "../store.js";
import { setRoute } from "../legacy/common.js";
import { showMap } from "../map.js";
import {
  fromActive, applyLive, trainList, counts, cardHtml, tableHtml, locosHtml, earlierToday, earlierHtml,
  emptyText, hiddenNow, onlyVisits,
} from "../live-model.js";

export function liveSub(cfg) {
  const l = cfg?.line;
  if (!l) return "";
  const dir = l.rising && l.falling ? ` · ${esc(l.falling)} ◀ ▶ ${esc(l.rising)}` : "";
  return `Line ${esc(l.railroad)}-${esc(l.line)} · ${esc(cfg.station_label || "station")} at MP ${num(l.station_milepost, 2)}${dir}`;
}

let el = null; // the page element while Live is on screen
let unsub = [];
let earlier = []; // /api/trains records (last 24 h)
let activeError = null; // why /api/trains/active failed, if it did
let tickTimer = null;
let refetchTimer = null;

const onScreen = () => el && el.isConnected && el.dataset.page === "live";

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  clearInterval(tickTimer);
  clearTimeout(refetchTimer);
  tickTimer = refetchTimer = null;
}

async function load() {
  // a failed active-train request (a hub before 0.13.0, a server error) leaves the rest of the page working
  const [a, t] = await Promise.all([
    api("api/trains/active").catch((e) => ({ error: String(e?.message || e) })),
    api("api/trains?hours=24").catch(() => ({ trains: [] })),
  ]);
  live.set(fromActive(a));
  activeError = a.error || null;
  earlier = t.trains || [];
}

/** Locomotives on no train change with visits that the events do not carry whole: fetch again, at most every 10 s. */
function refetchSoon(ms = 10_000) {
  if (refetchTimer) return;
  refetchTimer = setTimeout(async () => {
    refetchTimer = null;
    if (!onScreen()) return;
    try {
      const a = await api("api/trains/active");
      const s = live.get();
      s.locos = a.locos || [];
      for (const t of a.trains || []) if (!s.trains.has(t.id)) { s.trains.set(t.id, t); s.fresh.add(t.id); }
      for (const id of [...s.trains.keys()]) if (!(a.trains || []).some((t) => t.id === id)) s.trains.delete(id);
      draw();
    } catch (_) { /* next event or reconnect tries again */ }
  }, ms);
}

function header(s) {
  const c = counts(s);
  const chips = [];
  if (c.passing) chips.push(`<span class="state passing">${c.passing} passing</span>`);
  if (c.approaching) chips.push(`<span class="state approaching">${c.approaching} approaching</span>`);
  if (c.leaving) chips.push(`<span class="state leaving">${c.leaving} leaving</span>`);
  if (c.heard) chips.push(`<span class="state heard">${c.heard} in range</span>`);
  document.getElementById("page-right").innerHTML = chips.join("");
  document.getElementById("page-sub").innerHTML = liveSub(config.current);
}

function draw() {
  if (!onScreen()) return;
  const s = live.get();
  const src = sources;
  const full = src.fullView();
  const trains = trainList(s);
  const activeIds = new Set(s.trains.keys());
  const today = earlierToday([...s.gone.filter((g) => !earlier.some((e) => e.id === g.id)), ...earlier], activeIds);
  const hidden = hiddenNow(src);
  const label = config.current?.station_label || "station";
  let passing;
  if (activeError) passing = `<div class="body"><p class="muted">Active trains unavailable (${esc(activeError)}).</p></div>`;
  else if (!trains.length) passing = `<div class="body"><p class="muted">${emptyText(today[0], src, label)}</p></div>`;
  else if (full) passing = `<div class="tcs">${trains.map((t) => cardHtml(t, src, { fresh: s.fresh.has(t.id) })).join("")}</div>`;
  else passing = tableHtml(trains, src, { fresh: s.fresh })
    + (hidden.length ? `<p class="hidden-now muted">Hidden now: ${esc(hidden.join(", "))}. <a href="#/decoders">Decoders →</a></p>` : "");
  const locos = src.visible("itc") ? locosHtml(s.locos) : "";
  const $ = (id) => el.querySelector(`#${id}`);
  $("ln-now").innerHTML = passing;
  $("ln-locos").innerHTML = locos;
  $("ln-locos-card").hidden = !locos;
  $("ln-earlier").innerHTML = today.length ? earlierHtml(today, src) : `<div class="body"><p class="muted">No trains earlier today.</p></div>`;
  s.fresh.clear();
  s.changed.clear();
  header(s);
}

/** Between events: drop trains whose leave time or silence window has passed (the hub's next update says so too). */
function tick() {
  if (!onScreen()) return stop();
  const s = live.get();
  const now = Date.now() + (s.skew || 0);
  let dropped = false;
  for (const [id, t] of s.trains) {
    const silent = t.last_ms != null && now - t.last_ms > 10 * 60_000 + 30_000;
    const left = t.leave_ms != null && now > t.leave_ms + 30_000;
    if (silent || left) { s.trains.delete(id); s.gone.unshift(t); dropped = true; }
  }
  if (dropped || s.trains.size) draw();
}

export async function renderLive(page) {
  stop();
  setRoute("live");
  el = page;
  el.dataset.page = "live";
  el.className = "stack";
  await load();
  const s = live.get();
  s.skew = s.now_ms ? s.now_ms - Date.now() : 0;
  const full = sources.fullView();
  el.innerHTML = `
    <section class="card live-now"><header>Passing now <span class="right">updates live</span></header><div id="ln-now"></div></section>
    ${full ? `<div id="mapslot"></div>` : ""}
    <section class="card" id="ln-locos-card" hidden><header>Locomotives heard, not on a train <span class="right"><span class="s itc">ITC</span></span></header><div id="ln-locos"></div></section>
    <section class="card"><header>Earlier today <span class="right"><a href="#/trains">All trains →</a></span></header><div id="ln-earlier"></div></section>
    ${LEGEND}`;
  draw();
  if (full) await showMap(el.querySelector("#mapslot"));
  unsub.push(onLive((m) => {
    if (!onScreen()) return stop();
    const st = live.get();
    if (applyLive(st, m)) {
      if (m.kind === "train" && m.event === "leave" && m.record && !onlyVisits(m.record)) {
        earlier = earlier.filter((e) => e.id !== m.id);
      }
      draw();
    }
    if (m.kind === "loco") refetchSoon();
  }));
  // after a reconnect the events in between are lost: load again
  let first = true;
  unsub.push(onLiveState(async (up) => {
    if (first) { first = false; return; }
    if (up && onScreen()) { await load().catch(() => {}); draw(); }
  }));
  unsub.push(sources.subscribe(() => draw()));
  tickTimer = setInterval(tick, 5_000);
}
