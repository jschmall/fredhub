// A text with a button that copies it.

import { esc } from "./fmt.js";

export const copyHtml = (id, text) => `<div class="su-copy"><pre id="${id}">${esc(text)}</pre><button type="button" class="btn" data-copy="${id}">Copy</button></div>`;

/** Copy the text of a `[data-copy]` button inside `root`. */
export async function copyFrom(root, button) {
  const pre = root.querySelector(`#${button.dataset.copy}`);
  let ok = false;
  try { await navigator.clipboard.writeText(pre.textContent); ok = true; } catch (_) {
    // without HTTPS there is no clipboard: select the text, so that the keyboard can copy it
    getSelection().selectAllChildren(pre);
  }
  button.textContent = ok ? "Copied" : "Selected";
  setTimeout(() => { button.textContent = "Copy"; }, 2000);
}
