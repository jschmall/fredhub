// Finds the text that a person can read in the web pages: the string and template literals of
// static/js and the text of index.html, without code, comments, and HTML tags. Used by
// words.test.mjs. The lexer is small: strings, templates with ${}, comments, and regular expressions.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const STATIC = path.join(path.dirname(fileURLToPath(import.meta.url)), "../static");

/** The literals of a module: [{ line, text }]; `${...}` in a template becomes "\u0001". */
export function literals(src) {
  const out = [];
  let i = 0, line = 1, prev = "";
  const step = () => { if (src[i] === "\n") line++; return src[i++]; };
  function code(inTemplate) {
    let depth = 0;
    while (i < src.length) {
      const c = src[i], two = src.slice(i, i + 2);
      if (two === "//") { while (i < src.length && src[i] !== "\n") i++; continue; }
      if (two === "/*") { while (i < src.length && src.slice(i, i + 2) !== "*/") step(); i += 2; continue; }
      if (c === '"' || c === "'") { string(c); prev = '"'; continue; }
      if (c === "`") { template(); prev = '"'; continue; }
      if (c === "/" && (!prev || /[=(,:[!&|?{};>+\n]/.test(prev) || /\breturn$/.test(src.slice(Math.max(0, i - 8), i).trimEnd()))) { regex(); prev = '"'; continue; }
      if (c === "{") depth++;
      if (c === "}") { if (inTemplate && depth === 0) { i++; return; } depth--; }
      if (!/\s/.test(c)) prev = c;
      step();
    }
  }
  function string(q) {
    const at = line;
    let t = "";
    i++;
    while (i < src.length && src[i] !== q) { if (src[i] === "\\") { i++; t += src[i] === "n" ? "\n" : src[i]; i++; } else t += step(); }
    i++;
    out.push({ line: at, text: t });
  }
  function template() {
    const at = line;
    let t = "";
    i++;
    while (i < src.length && src[i] !== "`") {
      if (src[i] === "\\") { i++; t += step(); continue; }
      if (src.slice(i, i + 2) === "${") { i += 2; prev = "{"; code(true); t += "\u0001"; continue; }
      t += step();
    }
    i++;
    out.push({ line: at, text: t });
  }
  function regex() {
    let cls = false;
    i++;
    while (i < src.length && (src[i] !== "/" || cls)) { if (src[i] === "\\") i++; else if (src[i] === "[") cls = true; else if (src[i] === "]") cls = false; i++; }
    i++;
    while (/[a-z]/.test(src[i])) i++;
  }
  code(false);
  return out;
}

/** The readable parts of an HTML text: the text between tags, and the attributes that a person reads. */
export function readable(html) {
  const parts = [];
  for (const m of html.matchAll(/(?:aria-label|title|placeholder|alt|data-tip|data-l)="([^"]*)"/g)) parts.push(m[1]);
  parts.push(...html.replace(/<(svg|style|script)\b[^>]*>(?=[^<]*<\/\1>)[^<]*/g, "|").replace(/<\/?(?:b|i|a|em|span|small|code)\b[^>]*>/g, "").split(/<[^>]*>|\||\n\s*\n/));
  return parts.map((p) => p.replace(/&middot;/g, "·").replace(/&[a-z]+;/g, " ").replace(/\s+/g, " ").trim()).filter(Boolean);
}

/** True for a literal that is text and not a key, a class, a path, CSS, or an attribute. */
export function isText(t) {
  const words = t.replace(/\u0001/g, "x");
  if (!/[A-Za-z]{2}/.test(words)) return false;
  if (/^[\w./:#?&=%@+*,[\]>()"'$-]*$/.test(words) && !/^[A-Z][a-z]+[.:?]?$/.test(words) && !/^[A-Z]{3,4}$/.test(words)) return false; // one token
  if (/^[MLACHVZ\d\s.,a-z-]+$/.test(words) && /\d/.test(words) && !/[a-z]{3}/.test(words)) return false; // SVG path
  if (/^\s*[\w-]+\s*:\s*[^.]*;/.test(words) || /^\s?(?:[a-z-]+ ?){1,4}=?"?$/.test(words) && /^(?: |class|data-|aria-|hidden|on$|sel|new|open)/.test(words)) return false;
  return true;
}

/** Each readable text of the web pages: [{ file, line, text }]. */
export function uiText() {
  const out = [];
  const add = (file, line, text) => readable(text).filter(isText).forEach((t) => out.push({ file, line, text: t }));
  for (const f of fs.readdirSync(path.join(STATIC, "js"), { recursive: true }).map(String).sort()) {
    if (f.endsWith(".js")) for (const l of literals(fs.readFileSync(path.join(STATIC, "js", f), "utf8"))) add(`js/${f}`, l.line, l.text);
  }
  add("index.html", 1, fs.readFileSync(path.join(STATIC, "index.html"), "utf8").replace(/<!--[\s\S]*?-->|<script\b[\s\S]*?<\/script>/g, ""));
  return out;
}
