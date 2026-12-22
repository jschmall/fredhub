// The page Setup (#/setup): saves settings with the setup code, then waits while fredhub restarts.
// The receivers part follows the `decoder` messages.

import { api, onLive } from "../api.js";
import { esc } from "../fmt.js";
import { config } from "../store.js";
import { rxName } from "../words.js";
import { ROLES, changesOf, composeHtml, composeText, formHtml, receiversHtml, refusal } from "../setup-model.js";

const SAVED = "fredhub-setup-saved"; // for the text after the page loads again
const RESTART_MS = 90_000;
let el = null;
let unsub = null;

const onScreen = () => el && el.isConnected && el.dataset.page === "setup";
const sleep = (ms) => new Promise((f) => setTimeout(f, ms));

/** True when a new start of fredhub answers. The old one can still answer for some seconds. */
async function restarted(startedMs) {
  const end = Date.now() + RESTART_MS;
  while (Date.now() < end) {
    await sleep(1000);
    try {
      const r = await fetch("api/setup", { cache: "no-store", signal: AbortSignal.timeout(5000) });
      if (r.ok && (await r.json()).started_ms !== startedMs) return true;
    } catch (_) { /* it restarts */ }
  }
  return false;
}

function values(form) {
  const v = (n) => form.elements[n].value;
  return { position: v("position"), map: v("map"), station_label: v("station_label"), timezone: v("timezone"), speed_units: v("speed_units") };
}

async function save(form, settings) {
  const msg = el.querySelector("#su-msg"), button = el.querySelector(".su-save");
  const say = (text, cls = "") => { msg.className = cls; msg.textContent = text; };
  const { body, error, field } = changesOf(values(form), settings);
  if (error) {
    say(error, "bad");
    (field === "map" ? form.querySelector("[name=map]") : field && form.elements[field])?.focus();
    return;
  }
  const code = form.elements.code.value.trim();
  if (!code) { say("Type the setup code.", "bad"); form.elements.code.focus(); return; }
  if (!/^[\w\s-]+$/.test(code)) { say(refusal(401), "bad"); return; }
  button.disabled = true;
  say("Please wait…");
  try {
    const r = await fetch("api/setup", { method: "POST", headers: { "Content-Type": "application/json", "X-Fredhub-Setup-Code": code }, body: JSON.stringify(body) });
    if (!r.ok) { say(refusal(r.status, r.status === 400 ? await r.text() : ""), "bad"); return; }
    const a = await r.json();
    if (a.restart) {
      say("Saved. fredhub restarts now. This can take 30 seconds.");
      if (!(await restarted(a.started_ms))) { say("The settings are saved, but fredhub does not answer. Look at its log.", "bad"); return; }
    }
    try { sessionStorage.setItem(SAVED, "1"); } catch (_) { /* no text then */ }
    location.reload(); // each page starts again with the new settings
  } catch (_) {
    say("fredhub did not answer. Load this page again to see if the settings are saved.", "bad");
  } finally {
    button.disabled = false;
  }
}

function locate(form) {
  const msg = el.querySelector("#su-msg");
  navigator.geolocation.getCurrentPosition(
    ({ coords: c }) => { form.elements.position.value = `${c.latitude.toFixed(5)}, ${c.longitude.toFixed(5)}`; },
    () => { msg.className = "bad"; msg.textContent = "The browser did not give a location. Type the position."; },
    { timeout: 20_000 },
  );
}

async function copy(button) {
  const pre = el.querySelector(`#${button.dataset.copy}`);
  let ok = false;
  try { await navigator.clipboard.writeText(pre.textContent); ok = true; } catch (_) {
    // without HTTPS there is no clipboard: select the text, so that the keyboard can copy it
    getSelection().selectAllChildren(pre);
  }
  button.textContent = ok ? "Copied" : "Selected";
  setTimeout(() => { button.textContent = "Copy"; }, 2000);
}

export async function renderSetup(page) {
  unsub?.();
  el = page;
  el.dataset.page = "setup";
  el.className = "stack";
  const [{ settings }, decoders] = await Promise.all([api("api/setup"), api("api/decoders").catch(() => [])]);
  let saved = false;
  try { saved = sessionStorage.getItem(SAVED) === "1"; sessionStorage.removeItem(SAVED); } catch (_) { /* no storage */ }
  const zones = Intl.supportedValuesOf?.("timeZone") ?? [];
  el.innerHTML = `${saved ? `<p class="banner su-ok">fredhub saved the settings and uses them now.</p>` : ""}
${formHtml(settings, { geo: window.isSecureContext && "geolocation" in navigator, zones })}
<div id="su-rx"></div>${composeHtml(rxName)}`;
  const byKey = new Map(decoders.map((d) => [d.key, d]));
  const draw = () => { el.querySelector("#su-rx").innerHTML = receiversHtml([...byKey.values()], { liveMs: config.current?.source_live_ms }); };
  draw();
  const form = el.querySelector("#su-form");
  form.addEventListener("submit", (e) => { e.preventDefault(); save(form, settings); });
  el.querySelector("#su-geo")?.addEventListener("click", () => locate(form));
  const role = el.querySelector("#su-role"), serial = el.querySelector("#su-serial");
  const compose = () => {
    const { service } = ROLES[role.value];
    el.querySelector("#su-compose").textContent = composeText(role.value, serial.value);
    el.querySelector("#su-service").textContent = service;
    el.querySelector("#su-cmd-up").textContent = `docker compose up -d ${service}`;
  };
  role.addEventListener("change", compose);
  serial.addEventListener("input", compose);
  el.onclick = (e) => { const b = e.target.closest("[data-copy]"); if (b && onScreen()) copy(b); };
  unsub = onLive((m) => {
    if (!onScreen()) { unsub?.(); unsub = null; return; }
    if (m.kind === "decoder") { byKey.set(m.key, { key: m.key, received_ms: m.received_ms, stats: m.stats }); draw(); }
  });
}
