// A classic script in <head>, not a module, so that it runs before the first paint. (The content policy
// of the hub allows no script in the page itself.)
//
// before the first paint: the saved theme (or ?theme= for screenshots), so the page does not flash
(function () {
  var q = new URLSearchParams(location.search).get("theme");
  var t = /^(auto|light|dark)$/.test(q || "") ? q : (localStorage.getItem("fredhub-theme") || "auto");
  var r = document.documentElement;
  r.dataset.theme = t;
  r.dataset.dark = t === "dark" || (t === "auto" && matchMedia("(prefers-color-scheme: dark)").matches) ? "1" : "0";
  // the colors of a railroad (or ?railroad=); a value that is not in the list gives the look of fredhub
  var known = /^(amtrak|bnsf|cn|cpkc|csx|ns|up)$/, c = new URLSearchParams(location.search).get("railroad");
  if (c === null) try { c = localStorage.getItem("fredhub-railroad"); } catch (e) { /* no storage */ }
  if (known.test(c || "")) r.dataset.railroad = c;
  // errors are also written to <html data-js-errors>, for the headless smoke test (scripts/js-test.sh)
  var note = function (m) { r.dataset.jsErrors = (r.dataset.jsErrors ? r.dataset.jsErrors + " | " : "") + m; };
  addEventListener("error", function (e) { note(e.message || "error"); });
  addEventListener("unhandledrejection", function (e) { note(String(e.reason && e.reason.message || e.reason)); });
})();
