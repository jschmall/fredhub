"use strict";
import { esc, time, clock, num } from "./legacy/common.js";

export const TX_COLORS = ["var(--chart)", "var(--accent)", "var(--ok)", "var(--warn)"];
/** Scatter of bursts over time: y = field, colour = transmitter. */
export function burstChart(bursts, field, label, fit) {
  const pts = bursts.filter((b) => b[field] != null);
  if (pts.length < 2) return `<div class="empty">Not enough data for a graph.</div>`;
  const W = 900, H = 220, L = 52, R = 10, T = 10, B = 28;
  const xs = pts.map((b) => b.ts_ms), ys = pts.map((b) => b[field]);
  const x0 = Math.min(...xs), x1 = Math.max(...xs);
  let y0 = Math.min(...ys), y1 = Math.max(...ys);
  if (y1 - y0 < 20) { const m = (y0 + y1) / 2; y0 = m - 10; y1 = m + 10; }
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const grid = [0, 0.5, 1].map((k) => { const v = y0 + k * (y1 - y0); return `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${Math.round(v)}</text>`; }).join("");
  const mark = fit && fit.closest_ms >= x0 && fit.closest_ms <= x1 ? `<line x1="${sx(fit.closest_ms)}" x2="${sx(fit.closest_ms)}" y1="${T}" y2="${H - B}" stroke="var(--muted)" stroke-dasharray="4 4"/>` : "";
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="${esc(label)}">${grid}${mark}
    ${pts.map((b) => `<circle cx="${sx(b.ts_ms)}" cy="${sy(b[field])}" r="3" fill="${TX_COLORS[b.transmitter % TX_COLORS.length]}"><title>${clock(b.ts_ms)}: ${num(b[field], 1)} · ${b.frames} frames${b.motion ? " · moving" : ""}</title></circle>`).join("")}
    <text x="${L}" y="${H - 4}">${clock(x0)}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${clock(x1)}</text>
    <text x="${W / 2}" y="${H - 4}" text-anchor="middle">${esc(label)}</text></svg>`;
}

export function chart(frames) {
  if (frames.length < 2) return `<div class="empty">Not enough frames for a graph.</div>`;
  const W = 900, H = 220, L = 44, R = 10, T = 10, B = 28;
  const xs = frames.map((f) => f.ts_ms), ys = frames.map((f) => f.msg.eot.pressure_psig);
  const x0 = Math.min(...xs), x1 = Math.max(...xs) || x0 + 1;
  const y0 = 0, y1 = Math.max(100, Math.ceil(Math.max(...ys) / 10) * 10);
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const pts = frames.map((f) => `${sx(f.ts_ms).toFixed(1)},${sy(f.msg.eot.pressure_psig).toFixed(1)}`).join(" ");
  const grid = [0, 0.25, 0.5, 0.75, 1].map((k) => { const v = y0 + k * (y1 - y0); return `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${v}</text>`; }).join("");
  const moving = frames.filter((f) => f.msg.eot.motion).map((f) => `<rect x="${sx(f.ts_ms) - 1}" y="${H - B + 4}" width="3" height="6" fill="var(--accent)"/>`).join("");
  return `<svg viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="Brake pipe pressure over the pass">
    ${grid}
    <polyline points="${pts}" fill="none" stroke="var(--chart)" stroke-width="2"/>
    ${frames.map((f) => `<circle cx="${sx(f.ts_ms)}" cy="${sy(f.msg.eot.pressure_psig)}" r="2.5" fill="var(--chart)"><title>${clock(f.ts_ms)}: ${f.msg.eot.pressure_psig} psi</title></circle>`).join("")}
    ${moving}
    <text x="${L}" y="${H - 4}">${clock(x0)}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${clock(x1)}</text>
    <text x="${W / 2}" y="${H - 4}" text-anchor="middle">psi · orange ticks = moving</text>
  </svg>`;
}

/** Lines over time. series: [{ name, color, step, under, points: [[ms, value]] }] (`under`: a wide line behind, as another
 *  often has the same value); opts: { x0, x1, y0, y1, ticks, fmt, value, gap_ms, label }. */
export function tsChart(el, series, opts) {
  series = series.filter((s) => s.points.length);
  const all = series.flatMap((s) => s.points.map((p) => p[0])).sort((a, b) => a - b);
  const { x0, x1 } = opts;
  if (all.length < 2 || x0 >= x1) { el.innerHTML = `<div class="empty">Not enough messages for a graph.</div>`; return; }
  const W = Math.max(300, el.clientWidth), H = 240, L = 64, R = 12, T = 10, B = 26;
  const sx = (x) => L + ((x - x0) / (x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - opts.y0) / (opts.y1 - opts.y0)) * (H - T - B);
  const grid = opts.ticks.map((v) => `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${esc(opts.fmt(v))}</text>`).join("");
  const path = (s) => s.points.map((p, i) => {
    const prev = s.points[i - 1], x = sx(p[0]).toFixed(1), y = sy(p[1]).toFixed(1);
    if (!prev || p[0] - prev[0] > opts.gap_ms) return `M${x} ${y}h0`;
    return s.step ? `H${x}V${y}` : `L${x} ${y}`;
  }).join("");
  el.className = "ts";
  el.innerHTML = `<div style="margin-bottom:6px">${series.map((s) => `<span class="key"><i style="background:${s.color}"></i>${esc(s.name)}</span>`).join("")}</div>
    <svg viewBox="0 0 ${W} ${H}" width="100%" role="img" tabindex="0" aria-label="${esc(opts.label)}; arrow keys move the readout">${grid}
      <line class="cross" y1="${T}" y2="${H - B}" stroke="var(--muted)" visibility="hidden"/>
      ${[...series].sort((a, b) => !!b.under - !!a.under).map((s) => `<path d="${path(s)}" fill="none" stroke="${s.color}" stroke-width="${s.under ? 7 : 2}" opacity="${s.under ? 0.4 : 1}" stroke-linecap="round" stroke-linejoin="round"/>`).join("")}
      <text x="${L}" y="${H - 6}">${clock(x0)}</text><text x="${W - R}" y="${H - 6}" text-anchor="end">${clock(x1)}</text></svg><div class="tip" hidden></div>`;
  const svg = el.querySelector("svg"), cross = el.querySelector(".cross"), tip = el.querySelector(".tip");
  const times = [...new Set(all)];
  let cur = -1;
  const show = (i) => {
    cur = Math.max(0, Math.min(times.length - 1, i));
    const t = times[cur], px = sx(t);
    cross.setAttribute("x1", px); cross.setAttribute("x2", px); cross.setAttribute("visibility", "visible");
    tip.innerHTML = `<div class="muted">${clock(t)}</div>` + series.map((s) => {
      // newest value up to this time, if recent enough
      const p = s.points.filter((q) => q[0] <= t).pop();
      return `<div><i style="background:${s.color}"></i><b>${p && t - p[0] <= opts.gap_ms ? esc(opts.value ? opts.value(p[1]) : opts.fmt(p[1])) : "—"}</b> <span class="muted">${esc(s.name)}</span></div>`;
    }).join("");
    tip.hidden = false;
    const x = (px / W) * el.clientWidth;
    if (px < W / 2) { tip.style.left = `${x + 12}px`; tip.style.right = "auto"; } else { tip.style.left = "auto"; tip.style.right = `${el.clientWidth - x + 12}px`; }
  };
  const hide = () => { cur = -1; tip.hidden = true; cross.setAttribute("visibility", "hidden"); };
  svg.addEventListener("pointermove", (e) => {
    const box = svg.getBoundingClientRect(), t = x0 + (((e.clientX - box.left) / box.width) * W - L) / (W - L - R) * (x1 - x0);
    let best = 0;
    times.forEach((v, i) => { if (Math.abs(v - t) < Math.abs(times[best] - t)) best = i; });
    show(best);
  });
  svg.addEventListener("pointerleave", hide);
  svg.addEventListener("focus", () => { if (cur < 0 && svg.matches(":focus-visible")) show(times.length - 1); });
  svg.addEventListener("blur", hide);
  svg.addEventListener("keydown", (e) => {
    const d = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    if (d) { e.preventDefault(); show(cur < 0 ? times.length - 1 : cur + d); }
  });
}

