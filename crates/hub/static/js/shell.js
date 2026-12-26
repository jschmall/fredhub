// The shell around every page: left nav in groups (desktop), top bar + tab bar + "More"
// sheet (phone), the status of the receivers, connection state with the
// clock in the station's zone, and the banner when the view drops to tables.

import { esc, fmtClock, fmtHm, tip, zoneName } from "./fmt.js";
import { NO_CONNECTION, bannerText, down, fullView, noneSeen, silent, statusText, statusTip } from "./sources.js";
import { PAGE_WORDS as W } from "./words.js";

const I = {
  live: '<circle cx="12" cy="12" r="2.5"/><path d="M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M4.6 4.6a10.4 10.4 0 0 0 0 14.8M19.4 4.6a10.4 10.4 0 0 1 0 14.8"/>',
  trains: '<rect x="6" y="3" width="12" height="14" rx="3"/><path d="M6 11h12M9 21l1.5-4M15 21l-1.5-4M9.5 14h.01M14.5 14h.01"/>',
  equipment: '<path d="M3 15h18v-4l-3-4H8v4H3z"/><circle cx="7" cy="17.5" r="1.8"/><circle cx="17" cy="17.5" r="1.8"/><path d="M12 7v4"/>',
  waysides: '<rect x="9" y="2.5" width="6" height="11" rx="3"/><circle cx="12" cy="6" r="1"/><circle cx="12" cy="10" r="1"/><path d="M12 13.5V21M8 21h8"/>',
  itc: '<path d="M12 21V11M8.5 21 12 11l3.5 10M7 7.5a7 7 0 0 1 10 0M4.5 5a10.5 10.5 0 0 1 15 0"/>',
  decoders: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10v4M10 9v6M13 11v2M17 10h1"/>',
  raw: '<path d="M8 6 3 12l5 6M16 6l5 6-5 6M14 4l-4 16"/>',
  words: '<circle cx="12" cy="12" r="9"/><path d="M9.4 9.3a2.7 2.7 0 1 1 3.9 2.5c-.9.5-1.3 1-1.3 2M12 17h.01"/>',
  setup: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
  coverage: '<path d="M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11z"/><circle cx="12" cy="10" r="2.4"/>',
  playback: '<path d="M4 12a8 8 0 1 0 2.6-5.9M4 4v4h4"/><path d="M10 9l5 3-5 3z"/>',
  more: '<circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/>',
};
const ico = (k) => `<svg viewBox="0 0 24 24" aria-hidden="true">${I[k]}</svg>`;

/** The navigation: groups, so the purpose of each page is clear from its place. */
const link = (k) => [k, W[k].name, W[k].href];
export const NAV = [
  ["Trains", ["live", "trains", "playback", "equipment"].map(link)],
  ["Railroad", ["waysides"].map(link)],
  ["Technical", ["itc", "decoders", "raw"].map(link)],
  ["Help", ["setup", "coverage", "words"].map(link)],
];
const TABS = ["live", "trains", "equipment", "waysides"];
const MORE = ["playback", "itc", "decoders", "raw", "setup", "coverage", "words"];
const item = (k) => NAV.flatMap((g) => g[1]).find((x) => x[0] === k);

const navLink = ([k, label, href]) =>
  `<a href="${href}" data-nav="${k}">${ico(k)}${esc(label)}${k === "live" ? '<span class="live-dot" aria-hidden="true"></span>' : ""}</a>`;

export function buildShell() {
  document.getElementById("nav").innerHTML = NAV.map(([g, items]) => `<div class="grp">${esc(g)}</div>${items.map(navLink).join("")}`).join("");
  document.getElementById("more-nav").innerHTML = MORE.map((k) => item(k)).map(([k, label, href]) => `<a href="${href}" data-nav="${k}">${ico(k)}${esc(label)}</a>`).join("");
  document.getElementById("tabbar").innerHTML = TABS.map((k) => item(k)).map(([k, label, href]) => `<a href="${href}" data-nav="${k}">${ico(k)}${esc(label)}</a>`).join("")
    + `<a href="#more" role="button" data-nav="more" aria-expanded="false" aria-controls="more">${ico("more")}More</a>`;
  const sheet = document.getElementById("more"), moreBtn = document.querySelector('#tabbar [data-nav="more"]');
  const setMore = (open) => {
    sheet.classList.toggle("open", open);
    sheet.setAttribute("aria-hidden", String(!open));
    moreBtn.setAttribute("aria-expanded", String(open));
  };
  moreBtn.addEventListener("click", (e) => { e.preventDefault(); setMore(!sheet.classList.contains("open")); });
  sheet.addEventListener("click", (e) => { if (e.target.closest("a")) setMore(false); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape") setMore(false); });
  document.getElementById("view").addEventListener("click", () => setMore(false));
  return { closeMore: () => setMore(false) };
}

let nowNav = "", mapOff = false, connUp = null, shown = null;
/** The "Map off" chip. Not on Playback: that page has a map of its own, also while a receiver is off. */
function showChip() {
  document.querySelectorAll("[data-mode-chip]").forEach((el) => { el.textContent = mapOff && nowNav !== "playback" ? "Map off" : ""; });
}

/** Light the nav entry of the current page (the phone's "More" for the pages in its sheet). */
export function setActive(nav) {
  nowNav = nav;
  showChip();
  document.querySelectorAll("[data-nav]").forEach((a) => {
    const on = a.dataset.nav === nav || (a.dataset.nav === "more" && MORE.includes(nav));
    a.classList.toggle("on", on);
    if (a.dataset.nav !== "more") { if (on) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current"); }
  });
}

export function setTitle(title, sub = "") {
  document.getElementById("page-title").textContent = title;
  document.getElementById("page-sub").innerHTML = sub;
  document.getElementById("page-right").innerHTML = "";
  document.title = title ? `${title} · fredhub` : "fredhub";
}

/** The line under the title that tells what the page shows. */
export function setIntro(text = "") { document.getElementById("page-intro").textContent = text; }

/** The receiver status, the "Map off" chip and the banner, from the source state. */
export function renderSources(s) {
  shown = s;
  const off = connUp === false; // then nobody knows what the receivers do
  document.querySelectorAll("[data-srcs]").forEach((el) => {
    el.innerHTML = `<a class="src${off || silent(s).length ? " down" : noneSeen(s) ? " new" : ""}" href="#/decoders"${tip(off ? NO_CONNECTION.tip : statusTip(s), { link: true })}>${esc(off ? NO_CONNECTION.text : statusText(s))}</a>`;
  });
  mapOff = !fullView(s);
  showChip();
  const text = bannerText(s, (ms) => `${fmtHm(ms)} ${zoneName(ms)}`);
  document.getElementById("banner").innerHTML = text ? `<div class="banner"><span>${esc(text)}</span></div>` : "";
  document.body.dataset.viewMode = s.mode;
  document.body.dataset.sourcesDown = down(s).join(",");
}

/** Connection state and the clock ("Connected · 2:32 PM PST"). */
export function renderConn(up) {
  if (up !== undefined && up !== connUp) {
    connUp = up;
    if (shown) renderSources(shown);
  }
  const t = fmtClock();
  document.querySelectorAll("[data-conn]").forEach((el) => {
    el.className = `conn ${connUp == null ? "wait" : connUp ? "" : "down"}`;
    el.textContent = `${connUp == null ? "Connects…" : connUp ? "Connected" : "Not connected"} · ${t}`;
  });
}

/** The version of the hub, in the sidebar and the "More" sheet; empty if the hub gives none. */
export function renderVersion(ver) {
  document.querySelectorAll("[data-ver]").forEach((el) => { el.textContent = ver ? `v${ver}` : ""; });
}
