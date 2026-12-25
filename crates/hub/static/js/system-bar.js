// The bar of the phone or the browser above the page: <meta name="theme-color">.

/** The bar of the system above the page gets the color of the top bar (it changes with the theme and the railroad). */
export function paintSystemBar() {
  const bar = document.querySelector(".mob-top");
  if (!bar) return;
  const color = getComputedStyle(bar).backgroundColor;
  document.querySelectorAll('meta[name="theme-color"]').forEach((m) => { m.content = color; });
}
