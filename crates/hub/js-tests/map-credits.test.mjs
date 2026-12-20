import { test } from "node:test";
import assert from "node:assert/strict";
import { setCredits, addCreditsToggle, OPEN } from "../static/js/map-credits.js";

// a few DOM methods, enough for the toggle
function el(tag = "div") {
  const cls = new Set(), attrs = {}, on = {};
  return {
    tag, id: "", title: "", type: "", textContent: "",
    classList: {
      contains: (c) => cls.has(c),
      toggle: (c, v) => { const x = v ?? !cls.has(c); if (x) cls.add(c); else cls.delete(c); return x; },
      add: (c) => cls.add(c),
    },
    setAttribute: (k, v) => { attrs[k] = String(v); },
    getAttribute: (k) => attrs[k] ?? null,
    addEventListener: (k, f) => { on[k] = f; },
    click() { on.click?.(); },
    className: "",
  };
}

test("setCredits flips, shows and hides, and labels the button", () => {
  const map = el(), btn = el("button");
  assert.equal(setCredits(map, btn, false), false);
  assert.equal(map.classList.contains(OPEN), false);
  assert.equal(btn.getAttribute("aria-expanded"), "false");
  assert.equal(btn.getAttribute("aria-label"), "Show map credits");
  assert.equal(setCredits(map, btn), true);
  assert.equal(map.classList.contains(OPEN), true);
  assert.equal(btn.getAttribute("aria-expanded"), "true");
  assert.equal(btn.title, "Hide map credits");
  assert.equal(setCredits(map, btn), false);
  assert.equal(setCredits(map, null, true), true, "works without a button");
});

test("addCreditsToggle: closed at first, one click opens, the next closes; credits stay linked", () => {
  const container = el(), credits = el(), added = [];
  let control;
  const L = {
    control: (o) => (control = { o, addTo(m) { added.push(this.onAdd(m)); } }),
    DomUtil: { create: (tag, cls) => Object.assign(el(tag), { className: cls }) },
    DomEvent: { disableClickPropagation: () => {} },
  };
  const map = { getContainer: () => container, attributionControl: { getContainer: () => credits } };
  addCreditsToggle(map, L);
  assert.equal(control.o.position, "bottomright");
  const btn = added[0];
  assert.match(btn.className, /credits-btn/);
  assert.equal(btn.type, "button");
  assert.equal(btn.getAttribute("aria-controls"), credits.id);
  assert.ok(credits.id);
  assert.equal(container.classList.contains(OPEN), false);
  btn.click();
  assert.equal(container.classList.contains(OPEN), true);
  btn.click();
  assert.equal(container.classList.contains(OPEN), false);
});
