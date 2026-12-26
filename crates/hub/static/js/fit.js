// Diagrams are drawn for the width that they get: one unit of the SVG is one pixel. Thus their text keeps
// its size on a phone and a tablet. Below `min` the diagram keeps that width, and its box scrolls.

/** The width to draw a diagram that goes in `box`. `pad`: what else is lost on both sides. `other`: before the box is on screen. */
export function widthFor(box, { min = 600, pad = 0, other = 1000 } = {}) {
  if (!box?.clientWidth) return other;
  const css = globalThis.getComputedStyle?.(box);
  const w = Math.floor(box.clientWidth - pad - (parseFloat(css?.paddingLeft) || 0) - (parseFloat(css?.paddingRight) || 0));
  return w > 0 ? Math.max(min, w) : other;
}

/** Calls `draw` when the width of the window changed (not its height: the bars of a phone browser come and go). Returns a stop function. */
export function onWidth(draw, win = window) {
  let last = win.innerWidth, timer = null;
  const f = () => {
    if (win.innerWidth === last) return;
    last = win.innerWidth;
    clearTimeout(timer);
    timer = setTimeout(draw, 120);
  };
  win.addEventListener("resize", f);
  return () => { clearTimeout(timer); win.removeEventListener("resize", f); };
}

/** The labels at `x` that have room: at least `gap` pixels from the one before. */
export function thin(ticks, gap) {
  let last = -Infinity;
  return ticks.filter((k) => (k.x - last >= gap ? ((last = k.x), true) : false));
}
