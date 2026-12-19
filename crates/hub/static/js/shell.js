// The shell around every page: left nav in three groups (desktop), top bar + tab bar + "More"
// sheet (phone), decoder-source chips, the full / table view line, connection state with the
// clock in the station's zone, and the banner when the view drops to tables.

import { esc, fmtClock, fmtTime, zoneName } from "./fmt.js";
import { ALL, NAMES, modeText, bannerText, fullView, down } from "./sources.js";

const I = {
  live: '<circle cx="12" cy="12" r="2.5"/><path d="M7.5 7.5a6.4 6.4 0 0 0 0 9M16.5 7.5a6.4 6.4 0 0 1 0 9M4.6 4.6a10.4 10.4 0 0 0 0 14.8M19.4 4.6a10.4 10.4 0 0 1 0 14.8"/>',
  trains: '<rect x="6" y="3" width="12" height="14" rx="3"/><path d="M6 11h12M9 21l1.5-4M15 21l-1.5-4M9.5 14h.01M14.5 14h.01"/>',
  equipment: '<path d="M3 15h18v-4l-3-4H8v4H3z"/><circle cx="7" cy="17.5" r="1.8"/><circle cx="17" cy="17.5" r="1.8"/><path d="M12 7v4"/>',
  waysides: '<rect x="9" y="2.5" width="6" height="11" rx="3"/><circle cx="12" cy="6" r="1"/><circle cx="12" cy="10" r="1"/><path d="M12 13.5V21M8 21h8"/>',
  itc: '<path d="M12 21V11M8.5 21 12 11l3.5 10M7 7.5a7 7 0 0 1 10 0M4.5 5a10.5 10.5 0 0 1 15 0"/>',
  decoders: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 10v4M10 9v6M13 11v2M17 10h1"/>',
  raw: '<path d="M8 6 3 12l5 6M16 6l5 6-5 6M14 4l-4 16"/>',
  more: '<circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/>',
};
const ico = (k) => `<svg viewBox="0 0 24 24" aria-hidden="true">${I[k]}</svg>`;

/** The navigation: three groups, so the purpose of each page is clear from its place. */
export const NAV = [
  ["Trains", [["live", "Live", "#/"], ["trains", "Trains", "#/trains"], ["equipment", "Equipment", "#/equipment/locos"]]],
  ["Railroad", [["waysides", "Waysides", "#/waysides"], ["itc", "ITC network", "#/itc"]]],
  ["Receiver", [["decoders", "Decoders", "#/decoders"], ["raw", "Raw data", "#/raw/eot"]]],
];
const TABS = ["live", "trains", "equipment", "waysides"];
const MORE = ["itc", "decoders", "raw"];
const item = (k) => NAV.flatMap((g) => g[1]).find((x) => x[0] === k);

const navLink = ([k, label, href]) =>
  `<a href="${href}" data-nav="${k}">${ico(k)}${esc(label)}${k === "live" ? '<span class="live-dot" aria-hidden="true"></span>' : k === "decoders" ? '<span class="n" id="dec-cnt"></span>' : ""}</a>`;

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

/** Light the nav entry of the current page (the phone's "More" for the pages in its sheet). */
export function setActive(nav) {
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

/** Source chips, mode line and chip, and the banner, from the source state. */
export function renderSources(s) {
  const chips = ALL.map((k) => {
    const live = s.src[k].live, last = s.src[k].last_ms;
    const tip = live ? `${NAMES[k]} live` : last == null ? `${NAMES[k]}: no stats since the hub started` : `${NAMES[k]} not live: last stats ${fmtTime(last)} ${zoneName(last)}`;
    return `<span class="src${live ? "" : " down"}" title="${esc(tip)}">${NAMES[k]}<span class="skip"> ${live ? "live" : "not live"}</span></span>`;
  }).join("");
  document.querySelectorAll("[data-srcs]").forEach((el) => { el.innerHTML = chips; });
  const [mode, why] = modeText(s).split(" · ");
  document.querySelectorAll("[data-mode-text]").forEach((el) => { el.innerHTML = `<b>${esc(mode)}</b> · ${esc(why)}`; });
  document.querySelectorAll("[data-mode-chip]").forEach((el) => {
    el.textContent = fullView(s) ? "Full view" : "Table view";
    el.className = `mode-chip${fullView(s) ? " full" : ""}`;
    el.title = modeText(s);
  });
  const text = bannerText(s, (ms) => `${fmtTime(ms, { seconds: false })} ${zoneName(ms)}`);
  document.getElementById("banner").innerHTML = text
    ? `<div class="banner"><b>Table view.</b> <span>${esc(text)}</span></div>` : "";
  document.body.dataset.viewMode = s.mode;
  document.body.dataset.sourcesDown = down(s).join(",");
}

let connUp = null;
/** Connection state and the clock ("live · 14:32:07 PST"). */
export function renderConn(up) {
  if (up !== undefined) connUp = up;
  const t = fmtClock();
  document.querySelectorAll("[data-conn]").forEach((el) => {
    el.className = `conn ${connUp == null ? "wait" : connUp ? "" : "down"}`;
    el.textContent = `${connUp == null ? "connecting" : connUp ? "live" : "offline"} · ${t}`;
  });
}
