// SVG chart of the Train page: frequency error per transmission of the rear device (colour = sender).
import { esc, num, fmtTime as clock } from "./fmt.js";
import { count } from "./words.js";

/** Sender of a burst (`via`): colour and name. */
const SENDERS = { direct: ["var(--src-eot)", "From the train"], repeater: ["var(--passing)", "From a repeater"], unknown: ["var(--muted)", "Unknown sender"] };
const sender = (b) => SENDERS[b.via] || SENDERS.unknown;
/** Scatter of bursts over time: y = field, colour = sender. */
export function burstChart(bursts, field, label, fit) {
  const pts = bursts.filter((b) => b[field] != null);
  if (pts.length < 2) return `<div class="muted">Not sufficient data for a graph.</div>`;
  const W = 900, H = 220, L = 52, R = 10, T = 10, B = 28;
  const xs = pts.map((b) => b.ts_ms), ys = pts.map((b) => b[field]);
  const x0 = Math.min(...xs), x1 = Math.max(...xs);
  let y0 = Math.min(...ys), y1 = Math.max(...ys);
  if (y1 - y0 < 20) { const m = (y0 + y1) / 2; y0 = m - 10; y1 = m + 10; }
  const sx = (x) => L + ((x - x0) / Math.max(1, x1 - x0)) * (W - L - R);
  const sy = (y) => T + (1 - (y - y0) / (y1 - y0)) * (H - T - B);
  const grid = [0, 0.5, 1].map((k) => { const v = y0 + k * (y1 - y0); return `<line x1="${L}" x2="${W - R}" y1="${sy(v)}" y2="${sy(v)}" stroke="var(--line)"/><text x="${L - 6}" y="${sy(v) + 4}" text-anchor="end">${Math.round(v)}</text>`; }).join("");
  const mark = fit && fit.closest_ms >= x0 && fit.closest_ms <= x1 ? `<line x1="${sx(fit.closest_ms)}" x2="${sx(fit.closest_ms)}" y1="${T}" y2="${H - B}" stroke="var(--muted)" stroke-dasharray="4 4"/>` : "";
  return `<div class="scroll"><svg style="fill:var(--muted);min-width:640px" viewBox="0 0 ${W} ${H}" width="100%" role="img" aria-label="${esc(label)}">${grid}${mark}
    ${pts.map((b) => `<circle cx="${sx(b.ts_ms)}" cy="${sy(b[field])}" r="3" fill="${sender(b)[0]}"><title>${clock(b.ts_ms)}: ${num(b[field], 1)} · ${count(b.frames, "message")}${b.motion ? " · The rear moves" : ""} · ${sender(b)[1]}</title></circle>`).join("")}
    <text x="${L}" y="${H - 4}">${clock(x0)}</text><text x="${W - R}" y="${H - 4}" text-anchor="end">${clock(x1)}</text>
    <text x="${W / 2}" y="${H - 4}" text-anchor="middle">${esc(label)}</text></svg></div>
    <div class="muted">${Object.values(SENDERS).filter((s) => pts.some((b) => sender(b) === s)).map(([c, name]) => `<span style="color:${c}">●</span> ${name}`).join(" &nbsp; ")}</div>`;
}
