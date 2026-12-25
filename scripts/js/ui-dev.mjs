// Serves crates/hub/static/ and proxies /api (REST and the /api/live WebSocket) to a hub, so a
// page can be tried against real data without building or deploying. Read-only by default: only
// GET and HEAD reach the hub. No npm packages. Usage: scripts/ui-dev.sh HUB_URL [PORT] [--allow-writes]
// [--records DIR]: serve /api/trains/{id} from DIR/{id}.json when the file is there (records of an
// older hub run through a newer `train_page::detail`, see the ignored Rust test `prod_records_detail`).
// [--api DIR]: serve GET /api/{path} from DIR/{path}.json when the file is there, query ignored (answers
// of a newer hub's code on an older hub's data, e.g. the ignored Rust test `prod_equipment`).
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const writes = args.includes("--allow-writes");
const recIdx = args.indexOf("--records");
const records = recIdx >= 0 ? args.splice(recIdx, 2)[1] : null;
const apiIdx = args.indexOf("--api");
const apiDir = apiIdx >= 0 ? path.resolve(args.splice(apiIdx, 2)[1]) : null;
const [hubArg, portArg] = args.filter((a) => !a.startsWith("--"));
if (!hubArg) { console.error("usage: scripts/ui-dev.sh HUB_URL [PORT] [--allow-writes]"); process.exit(2); }
const hub = new URL(hubArg.endsWith("/") ? hubArg : hubArg + "/");
const port = +(portArg || 8090);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../crates/hub/static");
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
  ".webmanifest": "application/manifest+json", ".png": "image/png", ".svg": "image/svg+xml", ".json": "application/json",
  ".woff": "font/woff", ".woff2": "font/woff2" };
// paths of an older index.html (as the hub serves them)
const alias = (p) => p === "/vendor/leaflet.js" ? "/vendor/leaflet/leaflet.js" : p === "/vendor/leaflet.css" ? "/vendor/leaflet/leaflet.css"
  : p.startsWith("/vendor/images/") ? "/vendor/leaflet/images/" + p.slice(15) : p;

const target = (url) => new URL(url.replace(/^\//, ""), hub);

const server = http.createServer((req, res) => {
  const u = new URL(req.url, "http://x");
  const rec = records && u.pathname.match(/^\/api\/trains\/(\d+)$/);
  if (rec && fs.existsSync(path.join(records, `${rec[1]}.json`))) {
    res.writeHead(200, { "content-type": "application/json" }).end(fs.readFileSync(path.join(records, `${rec[1]}.json`)));
    return;
  }
  const file = apiDir && u.pathname.startsWith("/api/") && path.join(apiDir, path.normalize(decodeURIComponent(u.pathname.slice(5))) + ".json");
  if (file && file.startsWith(apiDir + path.sep) && fs.existsSync(file)) {
    res.writeHead(200, { "content-type": "application/json" }).end(fs.readFileSync(file));
    return;
  }
  if (u.pathname.startsWith("/api/")) {
    if (!writes && !["GET", "HEAD"].includes(req.method)) { res.writeHead(405).end("ui-dev is read-only (--allow-writes to pass writes on)\n"); return; }
    const t = target(req.url);
    const up = http.request(t, { method: req.method, headers: { ...req.headers, host: t.host } }, (r) => { res.writeHead(r.statusCode, r.headers); r.pipe(res); });
    up.on("error", (e) => { res.writeHead(502).end(`hub: ${e.message}\n`); });
    req.pipe(up);
    return;
  }
  let p = alias(decodeURIComponent(u.pathname));
  if (p === "/") p = "/index.html";
  const f = path.join(root, path.normalize(p));
  if (!f.startsWith(root + path.sep)) { res.writeHead(403).end(); return; }
  fs.readFile(f, (err, body) => {
    if (err) { res.writeHead(404).end("not found\n"); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(f)] || "application/octet-stream", "cache-control": "no-store" });
    res.end(body);
  });
});

// WebSocket: pass the upgrade through to the hub and pipe both ways
server.on("upgrade", (req, sock, head) => {
  if (!req.url.startsWith("/api/live")) { sock.destroy(); return; }
  const t = target(req.url);
  const up = http.request(t, { headers: { ...req.headers, host: t.host } });
  up.on("upgrade", (r, hubSock, hubHead) => {
    sock.write(`HTTP/1.1 101 Switching Protocols\r\n${Object.entries(r.headers).map(([k, v]) => `${k}: ${v}`).join("\r\n")}\r\n\r\n`);
    if (hubHead.length) sock.write(hubHead);
    if (head.length) hubSock.write(head);
    hubSock.pipe(sock).pipe(hubSock);
    const end = () => { sock.destroy(); hubSock.destroy(); };
    sock.on("error", end); hubSock.on("error", end); sock.on("close", end); hubSock.on("close", end);
  });
  up.on("response", (r) => { sock.end(`HTTP/1.1 ${r.statusCode} ${r.statusMessage}\r\n\r\n`); });
  up.on("error", () => sock.destroy());
  up.end();
});

server.listen(port, "127.0.0.1", () => console.log(`ui-dev: http://127.0.0.1:${port}/ -> ${hub.href}${writes ? "" : " (read-only)"}`));
