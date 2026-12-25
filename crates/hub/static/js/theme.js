// Theme: auto (follows the system), light or dark. Sets data-theme and data-dark on <html>; the
// tokens in css/fredhub.css follow data-dark. A "fredhub:theme" event tells the map to swap tiles.

import { paintSystemBar } from "./system-bar.js";

const dark = matchMedia("(prefers-color-scheme: dark)");
const THEMES = ["auto", "light", "dark"];
const LABEL = { auto: "Auto", light: "Light", dark: "Dark" };

export function applyTheme(t) {
  if (!THEMES.includes(t)) t = "auto";
  const root = document.documentElement;
  const d = t === "dark" || (t === "auto" && dark.matches) ? "1" : "0";
  const changed = root.dataset.dark !== d;
  root.dataset.theme = t;
  root.dataset.dark = d;
  document.querySelectorAll("[data-theme-switch] button").forEach((b) => {
    b.classList.toggle("on", b.dataset.t === t);
    b.setAttribute("aria-pressed", String(b.dataset.t === t));
  });
  paintSystemBar();
  if (changed) window.dispatchEvent(new CustomEvent("fredhub:theme", { detail: { dark: d === "1" } }));
}

export function initTheme() {
  for (const el of document.querySelectorAll("[data-theme-switch]")) {
    el.innerHTML = THEMES.map((t) => `<button type="button" data-t="${t}">${LABEL[t]}</button>`).join("");
    el.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-t]");
      if (!b) return;
      localStorage.setItem("fredhub-theme", b.dataset.t);
      applyTheme(b.dataset.t);
    });
  }
  dark.addEventListener("change", () => applyTheme(document.documentElement.dataset.theme));
  applyTheme(document.documentElement.dataset.theme);
}
