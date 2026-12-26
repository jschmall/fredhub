// The files of this page and those of the hub. The hub serves the files below `f/HASH/`, and the browser keeps
// them. `files` of /api/config is the hash of the hub now: after an update, or a way back to an older version,
// an open page loads again. (Without `f/HASH/`, as with scripts/ui-dev.sh, there is nothing to compare.)

const HASH = /\/f\/([0-9a-f]{16})\//;
export const hashOf = (url) => HASH.exec(url)?.[1] ?? null;

/** The hub has other files than the page `mine`. A hub before 0.39.0 gives no `files`. */
export const isOld = (files, mine = hashOf(import.meta.url)) => mine != null && files !== mine;

/** Somebody writes on the page: a reload would delete the text. */
const writes = () => [...document.querySelectorAll("input, textarea")].some((e) => e.value !== e.defaultValue);

let waits = null; // the reason for a reload that waits

/** For each answer of /api/config: load the page again if the hub has other files. */
export function checkFiles(files) {
  if (!isOld(files)) { waits = null; return; }
  waits = `files ${files}`;
  if (!writes()) loadNew();
}

/** The reload that waits, if there is one; true if the page goes. Another page is a good moment for it. */
export const loadNew = () => waits != null && !!globalThis.fredhubReload?.(waits);
