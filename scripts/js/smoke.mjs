// Headless-Chromium smoke test: opens every route (old and new) of a running hub or ui-dev server
// and fails if a page throws, shows an error box or stays empty. With --shots DIR also writes
// screenshots of the shell (desktop 1366 px and phone 390 px, light and dark).
// Usage: node scripts/js/smoke.mjs BASE_URL [--shots DIR] [--routes "#/,#/trains"]
// Chromium: $CHROME, else a Playwright download in ~/.cache/ms-playwright, else chromium on PATH.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const args = process.argv.slice(2);
const opt = (k) => { const i = args.indexOf(k); return i >= 0 ? args[i + 1] : null; };
const base = args.find((a) => /^https?:/.test(a));
if (!base) { console.error("usage: smoke.mjs BASE_URL [--shots DIR] [--routes LIST]"); process.exit(2); }

function chrome() {
  if (process.env.CHROME) return process.env.CHROME;
  const pw = path.join(os.homedir(), ".cache/ms-playwright");
  if (fs.existsSync(pw)) {
    for (const d of fs.readdirSync(pw).sort().reverse()) {
      for (const sub of ["chrome-linux/headless_shell", "chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux/chrome"]) {
        const p = path.join(pw, d, sub);
        if (fs.existsSync(p)) return p;
      }
    }
  }
  for (const c of ["chromium", "chromium-browser", "google-chrome", "chrome-headless-shell"]) {
    if (spawnSync("sh", ["-c", `command -v ${c}`]).status === 0) return c;
  }
  return null;
}
const CH = chrome();
if (!CH) { console.log("SKIP smoke: no Chromium (set CHROME)"); process.exit(0); }

// old routes: the pages before 0.12.0, and those kept at ?view=old (and the old DPU and passes lists) until 0.20.0
const OLD = ["#/dashboard", "#/live", "#/map", "#/eot", "#/hot", "#/dpu", "#/dpu/1", "#/passes", "#/pass/1", "#/units", "#/unit/1", "#/locos",
  "#/record/1", "#/train/1/1800000000000", "#/train/1?view=old", "#/trains?view=old", "#/trains?kind=dpu", "#/equipment/locos?view=old",
  "#/equipment/eot?view=old", "#/eot/1?view=old", "#/waysides?view=old", "#/raw/eot?by=pass", "#/no-such-page"];
const NEW = ["#/", "#/trains", "#/train/1", "#/equipment/locos", "#/equipment/eot", "#/equipment/dpu", "#/loco/000000", "#/eot/1",
  "#/equipment/locos?radio=000000", "#/equipment/eot?unit=1", "#/waysides", "#/wayside/1", "#/itc", "#/itc?range=1h", "#/decoders", "#/words", "#/words/rear-device", "#/coverage", "#/setup", "#/playback",
  "#/raw/eot", "#/raw/eot?pass=1", "#/raw/hot", "#/raw/dpu", "#/raw/dpu?by=train", "#/raw/dpu?train=1", "#/raw/itc", "#/raw/itc?type=0x05",
  "#/raw/itc?type=wayside&channel=220.1375", "#/raw/probe"];
const routes = opt("--routes") ? opt("--routes").split(",") : [...NEW, ...OLD];
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "fredhub-smoke-"));
const run = (url, extra) => execFileSync(CH, ["--headless", "--no-sandbox", "--disable-gpu", "--hide-scrollbars", `--user-data-dir=${profile}`,
  "--virtual-time-budget=8000", ...extra, url], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], timeout: 60_000 });

let bad = 0;
for (const r of routes) {
  const dom = run(`${base.replace(/\/$/, "")}/${r}`, ["--window-size=1366,900", "--dump-dom"]);
  const errs = dom.match(/data-js-errors="([^"]*)"/)?.[1];
  const title = dom.match(/<h1 id="page-title">([^<]*)</)?.[1];
  const page = dom.match(/<div id="page"[^>]*>([\s\S]*?)<\/main>/)?.[1] || "";
  const problems = [errs && `js error: ${errs}`, !title && "no page title", /err-box/.test(page) && "error box: " + page.replace(/<[^>]+>/g, " ").trim().slice(0, 160),
    page.replace(/<[^>]+>/g, "").trim().length < 20 && "empty page"].filter(Boolean);
  console.log(`${problems.length ? "FAIL" : "ok  "} ${r.padEnd(22)} ${title || ""}${problems.length ? " · " + problems.join(" · ") : ""}`);
  bad += problems.length ? 1 : 0;
}

const shots = opt("--shots");
if (shots) {
  fs.mkdirSync(shots, { recursive: true });
  const which = (opt("--shot-routes") || "#/,#/trains,#/decoders").split(",");
  for (const r of which) for (const [w, h, name] of [[1366, 900, "desktop"], [390, 844, "phone"]]) for (const theme of ["light", "dark"]) {
    const file = path.join(shots, `${(r.replace(/[#/?=]+/g, "-").replace(/^-|-$/g, "") || "live")}-${name}-${theme}.png`);
    run(`${base.replace(/\/$/, "")}/?theme=${theme}${r}`, [`--window-size=${w},${h}`, `--screenshot=${file}`]);
    console.log(`shot ${file}`);
  }
}
fs.rmSync(profile, { recursive: true, force: true });
console.log(bad ? `${bad} route(s) failed` : `all ${routes.length} routes ok`);
process.exit(bad ? 1 : 0);
