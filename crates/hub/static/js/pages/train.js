// Train (#/train/{id}): everything known about one passage, with the evidence (docs/technical/web-ui.md,
// "Train"). Data: /api/trains/{id} (the record with its class, reasons, aspects, continuous
// mileposts, join notes, and `active` while the train is in range). An id that went away (the
// record's parts changed) is looked up with /api/trains/lookup?id=&t= and the page moves to the
// record holding the train now. A `train` message for this record reloads it, at most every 5 s.

import { api, onLive, onReconnect } from "../api.js";
import { reloader, whenShown } from "../hidden.js";
import { sources, config } from "../store.js";
import { burstChart } from "../charts.js";
import { onWidth, widthFor } from "../fit.js";
import { fmtDateTime } from "../fmt.js";
import { setPlace } from "../live-model.js";
import { stationPlace } from "../line-view.js";
import { pageHtml } from "../train-model.js";

let el = null;
let rec = null;
let unsub = [];
const open = new Set(); // the open folds, kept while the page draws again

const onScreen = () => el && el.isConnected && el.dataset.page === "train" && rec && el.dataset.id === String(rec.id);
const is404 = (e) => e?.status === 404 || /: 404$/.test(e?.message || "");

const reload = reloader(async () => {
  if (!onScreen()) return;
  const id = rec.id;
  try {
    const r = await load(id);
    if (rec?.id === id) { rec = r; draw(); }
  } catch (_) { /* gone: keep the last form */ }
});

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  reload.stop();
}

/** The width in a card of this page (28 px: the sides of the card). */
const chartWidth = () => widthFor(el, { min: 340, pad: 30 });

function draw() {
  if (!onScreen() || whenShown(draw)) return;
  document.getElementById("page-sub").textContent = fmtDateTime(rec.anchor_ms, { seconds: false });
  document.getElementById("page-right").innerHTML = `<a class="btn" href="#/trains">← Trains</a>`;
  el.querySelectorAll("[data-fold]").forEach((d) => (d.open ? open.add(d.dataset.fold) : open.delete(d.dataset.fold)));
  setPlace(stationPlace(config.current));
  el.innerHTML = pageHtml(rec, sources, { chartWidth: chartWidth() });
  el.querySelectorAll("[data-fold]").forEach((d) => { d.open = open.has(d.dataset.fold); });
}

async function load(id) {
  return api(`api/trains/${encodeURIComponent(id)}`);
}

export async function renderTrain(page, id, q = {}) {
  stop();
  el = page;
  el.dataset.page = "train";
  el.dataset.id = String(id);
  try {
    const r = await load(id);
    if (!page.isConnected) return; // another page is open now
    rec = r;
  } catch (e) {
    if (!is404(e) || !page.isConnected) throw e;
    // an id that went away: the record that holds this train now (else the nearest the time)
    const p = new URLSearchParams({ id });
    if (q.t) p.set("t", q.t);
    const hit = await api(`api/trains/lookup?${p}`).catch(() => null);
    if (page.isConnected && hit?.id != null && String(hit.id) !== String(id)) return location.replace(`#/train/${hit.id}?t=${hit.anchor_ms}`);
    throw e;
  }
  draw();
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-act=doppler]");
    if (!b || !rec) return;
    const box = el.querySelector("#tp-doppler");
    if (box.innerHTML) { box.innerHTML = ""; b.textContent = "Show the radio frequency data"; return; }
    b.textContent = "Hide the radio frequency data";
    box.innerHTML = `<div style="margin-top:8px">${burstChart(rec.bursts || [], "offset_hz", "Frequency error of each transmission, Hz", rec.speed?.fit, Math.max(480, chartWidth()))}</div>`;
  });
  unsub.push(onWidth(draw));
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onLive((m) => {
    if (!el || !el.isConnected || el.dataset.page !== "train") return stop();
    if (m.kind === "train" && String(m.id) === String(rec?.id)) reload.soon(5_000);
  }));
  unsub.push(onReconnect(reload.now));
}
