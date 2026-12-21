// Text boxes in place of browser tooltips, which do not open on a phone. Each element with
// data-tip (fmt.js `tip`) opens one: with the mouse on it, a tap, or the keyboard (Tab, Enter).
// data-word adds a link to the term on the words page. Escape or a tap elsewhere closes the box.

import { esc } from "./fmt.js";

let box = null, anchor = null, pinned = false, timer = 0;

function place() {
  const a = anchor.getBoundingClientRect(), b = box.getBoundingClientRect(), gap = 6;
  const w = document.documentElement.clientWidth, h = window.innerHeight;
  const below = a.bottom + gap + b.height <= h - 4 || a.top - gap - b.height < 4;
  box.style.left = `${Math.max(8, Math.min(a.left + a.width / 2 - b.width / 2, w - b.width - 8))}px`;
  box.style.top = `${Math.max(4, below ? a.bottom + gap : a.top - gap - b.height)}px`;
}

function open(el, pin) {
  clearTimeout(timer);
  if (anchor && anchor !== el) anchor.removeAttribute("aria-describedby");
  anchor = el; pinned = pin;
  const word = el.dataset.word;
  box.innerHTML = `<p>${esc(el.dataset.tip)}</p>${word ? `<a href="#/words/${encodeURIComponent(word)}">More about this word →</a>` : ""}`;
  box.hidden = false;
  el.setAttribute("aria-describedby", "tip");
  place();
}

export function closeTip() {
  clearTimeout(timer);
  if (!anchor) return;
  anchor.removeAttribute("aria-describedby");
  anchor = null; pinned = false;
  box.hidden = true;
}

const later = (f, ms) => { clearTimeout(timer); timer = setTimeout(f, ms); };
const tipOf = (t) => (t instanceof Element ? t.closest("[data-tip]") : null);
/** Links, buttons and fields keep their own action; the box only opens on hover or focus. */
const acts = (el, t) => !!t.closest("a, button, summary, input, select, label") || !el.hasAttribute("tabindex");

export function initTips() {
  box = Object.assign(document.createElement("div"), { id: "tip", className: "tip", hidden: true });
  box.setAttribute("role", "tooltip");
  document.body.append(box);
  document.addEventListener("pointerover", (e) => {
    if (e.pointerType !== "mouse") return;
    const el = tipOf(e.target);
    if (el && el === anchor || box.contains(e.target)) clearTimeout(timer);
    else if (el && !pinned) later(() => { if (el.isConnected) open(el, false); }, 200);
    else if (!pinned) later(closeTip, 250);
  });
  // capture: a tap on a term in a table row opens the box, not the row
  document.addEventListener("click", (e) => {
    if (box.contains(e.target)) { if (e.target.closest("a")) closeTip(); return; }
    const el = tipOf(e.target);
    if (!el || acts(el, e.target)) { closeTip(); return; }
    e.preventDefault();
    e.stopPropagation();
    if (anchor === el && pinned) closeTip(); else open(el, true);
  }, true);
  document.addEventListener("focusin", (e) => {
    const el = tipOf(e.target);
    if (el && el === e.target && el.matches(":focus-visible")) open(el, false);
  });
  document.addEventListener("focusout", (e) => { if (!pinned && e.target === anchor && !box.contains(e.relatedTarget)) later(closeTip, 250); });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") closeTip();
    else if ((e.key === "Enter" || e.key === " ") && e.target instanceof Element && e.target.matches("[data-tip][role=button]:not(a, button)")) {
      e.preventDefault();
      e.stopPropagation();
      if (anchor === e.target && pinned) closeTip(); else open(e.target, true);
    }
  }, true);
  addEventListener("scroll", (e) => { if (!box.contains(e.target)) closeTip(); }, true);
  addEventListener("resize", closeTip);
  addEventListener("hashchange", closeTip);
}
