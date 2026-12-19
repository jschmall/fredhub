// Train (#/train/{id}): everything known about one passage, with the evidence (docs/ui-design.md,
// "Train"). Data: /api/trains/{id} (the record with its class, reasons, aspects, continuous
// mileposts, join notes, and `active` while the train is in range). An id that went away (the
// record's parts changed) is looked up with /api/trains/lookup?id=&t= and the page moves to the
// record holding the train now. A `train` message for this record reloads it, at most every 5 s.

import { api, onLive } from "../api.js";
import { sources, config } from "../store.js";
import { setRoute } from "../legacy/common.js";
import { burstChart } from "../charts.js";
import { visibility, trainTitle, pageHtml } from "../train-model.js";

let el = null;
let rec = null;
let unsub = [];
let reloadTimer = null;

const onScreen = () => el && el.isConnected && el.dataset.page === "train" && rec && el.dataset.id === String(rec.id);
const is404 = (e) => e?.status === 404 || /: 404$/.test(e?.message || "");

function stop() {
  unsub.forEach((f) => f());
  unsub = [];
  clearTimeout(reloadTimer);
  reloadTimer = null;
}

function draw() {
  if (!onScreen()) return;
  const t = trainTitle(rec, visibility(rec, sources));
  document.getElementById("page-sub").textContent = `${t.text} · record ${rec.id}`;
  document.getElementById("page-right").innerHTML = `<a class="btn" href="#/trains">← Trains</a>`;
  el.innerHTML = pageHtml(rec, sources, { stationLabel: config.current?.station_label || "station" });
}

async function load(id) {
  return api(`api/trains/${encodeURIComponent(id)}`);
}

export async function renderTrain(page, id, q = {}) {
  stop();
  el = page;
  el.dataset.page = "train";
  el.dataset.id = String(id);
  setRoute("train", id);
  try {
    rec = await load(id);
  } catch (e) {
    if (!is404(e)) throw e;
    // an id that went away: the record that holds this train now (else the nearest the time)
    const p = new URLSearchParams({ id });
    if (q.t) p.set("t", q.t);
    const hit = await api(`api/trains/lookup?${p}`).catch(() => null);
    if (hit?.id != null && String(hit.id) !== String(id)) return location.replace(`#/train/${hit.id}?t=${hit.anchor_ms}`);
    throw e;
  }
  draw();
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button[data-act=doppler]");
    if (!b || !rec) return;
    const box = el.querySelector("#tp-doppler");
    if (box.innerHTML) { box.innerHTML = ""; b.textContent = "Show Doppler data"; return; }
    b.textContent = "Hide Doppler data";
    box.innerHTML = `<div style="margin-top:8px">${burstChart(rec.bursts || [], "offset_hz", "carrier offset per burst, Hz", rec.speed?.fit)}</div>`;
  });
  unsub.push(sources.subscribe(() => draw()));
  unsub.push(onLive((m) => {
    if (!el || !el.isConnected || el.dataset.page !== "train") return stop();
    if (m.kind !== "train" || String(m.id) !== String(rec?.id) || reloadTimer) return;
    reloadTimer = setTimeout(async () => {
      reloadTimer = null;
      try { rec = await load(rec.id); draw(); } catch (_) { /* gone: keep the last form */ }
    }, 5_000);
  }));
}
