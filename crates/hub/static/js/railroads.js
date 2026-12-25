// The optional colors of a railroad (css/railroads.css), a choice apart from light and dark (js/theme.js).
// data-railroad on <html> has the code; without a railroad, the attribute is not there. js/first.js sets
// it before the first paint and has the same codes.

import { paintSystemBar } from "./system-bar.js";

const KEY = "fredhub-railroad";

/** Code and name, in the order of the list. "" is the look of fredhub. */
export const RAILROADS = [["", "fredhub (standard)"], ["amtrak", "Amtrak"], ["bnsf", "BNSF"], ["cn", "CN"], ["cpkc", "CPKC"], ["csx", "CSX"],
  ["ns", "Norfolk Southern"], ["up", "Union Pacific"]];

export function applyRailroad(code) {
  if (!RAILROADS.some(([c]) => c === code)) code = "";
  const root = document.documentElement;
  if (code) root.dataset.railroad = code; else delete root.dataset.railroad;
  document.querySelectorAll("[data-railroad-pick]").forEach((s) => { s.value = code; });
  paintSystemBar();
  return code;
}

export function initRailroad() {
  for (const el of document.querySelectorAll("[data-railroad-pick]")) {
    el.innerHTML = RAILROADS.map(([c, name]) => `<option value="${c}">${name}</option>`).join("");
    el.addEventListener("change", () => {
      const code = applyRailroad(el.value);
      // a browser can refuse storage; the choice then stays until the page loads again
      try { localStorage.setItem(KEY, code); } catch { /* not saved */ }
    });
  }
  applyRailroad(document.documentElement.dataset.railroad || "");
}
