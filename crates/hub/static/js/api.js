// REST and the live socket. Paths are relative, so the hub also works behind a path prefix.

export async function api(path) {
  const r = await fetch(path);
  if (!r.ok) throw Object.assign(new Error(`${path}: ${r.status}`), { status: r.status });
  return r.json();
}

const handlers = new Set();
const states = new Set();
let up = false;

/** Every message of /api/live (parsed JSON) goes to `f`; returns an unsubscribe function. */
export function onLive(f) { handlers.add(f); return () => handlers.delete(f); }

/** `f(up)` on each connect and disconnect. */
export function onLiveState(f) { states.add(f); f(up); return () => states.delete(f); }

export const liveUp = () => up;

/** Open the WebSocket; reconnect 3 s after it closes (as before 0.12.0). */
export function connectLive() {
  const base = location.pathname.replace(/[^/]*$/, "");
  const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${base}api/live`);
  ws.onopen = () => { up = true; states.forEach((f) => f(true)); };
  ws.onclose = () => { up = false; states.forEach((f) => f(false)); setTimeout(connectLive, 3000); };
  ws.onmessage = (ev) => {
    let m;
    try { m = JSON.parse(ev.data); } catch (_) { return; }
    for (const f of handlers) { try { f(m); } catch (e) { console.error(e); } }
  };
}
