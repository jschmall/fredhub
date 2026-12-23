// A tab that nobody sees does no work that only the screen needs: no clocks, no polls, no
// redraws. The live socket stays open, so the pages keep their data; what was put off is done
// once when the tab comes back. After more than LONG_MS the socket opens again too (js/api.js):
// a sleeping phone or a frozen tab can lose it without a sign, and the pages then load again.

export const LONG_MS = 30_000;
/** How long a put-off load waits after a long time for the load of the new connection. */
const TAKEOVER_MS = 3_000;

const doc = globalThis.document;
export const isHidden = () => !!doc?.hidden;

let since = isHidden() ? Date.now() : null; // hidden since
const watchers = new Set(); // { hide(), show(ms) }
const waiting = new Set(); // functions to call once when the tab comes back

/** `hide()` when the tab goes out of sight, `show(ms)` when it is back after `ms`. Returns a stop function. */
export function onVisibility(w) { watchers.add(w); return () => watchers.delete(w); }

doc?.addEventListener("visibilitychange", () => {
  const call = (f) => { try { f(); } catch (e) { console.error(e); } };
  if (isHidden()) {
    since ??= Date.now();
    for (const w of [...watchers]) if (w.hide) call(w.hide);
    return;
  }
  if (since == null) return;
  const ms = Date.now() - since;
  since = null;
  const todo = [...waiting];
  waiting.clear();
  todo.forEach(call);
  for (const w of [...watchers]) if (w.show) call(() => w.show(ms));
});

/**
 * For the first line of a function that draws: `if (whenShown(draw)) return;`. In a hidden tab
 * it is true, and `draw` is called once when the tab comes back, however often it was put off.
 */
export function whenShown(f) {
  if (!isHidden()) return false;
  waiting.add(f);
  return true;
}

/**
 * Call `f` every `ms`, but not in a hidden tab: a call that was due then comes at once when the
 * tab is back. With `reloads`, the page loads the same data again after a long time by itself
 * (`onReconnect`), so that call is left out. Returns a stop function.
 */
export function every(f, ms, { reloads = false } = {}) {
  let timer = null;
  let last = Date.now();
  const arm = (wait) => { timer = setTimeout(run, wait); };
  function run() {
    last = Date.now();
    arm(ms);
    f();
  }
  const off = onVisibility({
    hide() { clearTimeout(timer); },
    show(gone) {
      clearTimeout(timer);
      if (reloads && gone > LONG_MS) last = Date.now();
      const left = last + ms - Date.now();
      if (left > 0) arm(left); else run();
    },
  });
  if (!isHidden()) arm(ms);
  return () => { clearTimeout(timer); off(); };
}

/**
 * Loads after live messages: `soon(ms)` calls `f` once in `ms`, whatever else asks for it until
 * then; in a hidden tab, when the tab is back. `now()` calls it at once instead of a call that waits.
 */
export function reloader(f) {
  let timer = null;
  let due = false; // its time came while the tab was hidden
  const run = () => {
    timer = null;
    due = isHidden();
    if (!due) f();
  };
  const stop = () => { clearTimeout(timer); timer = null; due = false; };
  onVisibility({
    show(gone) {
      if (!due) return;
      due = false;
      if (gone > LONG_MS) timer = setTimeout(run, TAKEOVER_MS); else f();
    },
  });
  return {
    soon(ms) { if (timer == null && !due) timer = setTimeout(run, ms); },
    now() { stop(); run(); },
    stop,
  };
}
