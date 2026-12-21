// The page "What do these words mean?" (#/words, one term: #/words/rear-device).

import { wordsHtml } from "../words-model.js";

export function renderWords(el, key) {
  el.innerHTML = wordsHtml();
  const find = el.querySelector("#word-find");
  find.addEventListener("input", () => {
    const q = find.value.trim().toLowerCase();
    let n = 0;
    for (const w of el.querySelectorAll(".w")) { w.hidden = !!q && !w.dataset.find.includes(q); if (!w.hidden) n++; }
    for (const s of el.querySelectorAll("[data-topic]")) s.hidden = !s.querySelector(".w:not([hidden])");
    el.querySelector("#word-none").hidden = n > 0;
  });
  const hit = key && document.getElementById(`word-${key}`);
  if (hit) { hit.classList.add("sel"); requestAnimationFrame(() => hit.scrollIntoView({ block: "center" })); }
}
