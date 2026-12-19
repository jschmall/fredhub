// Shared state of the shell: the source store (js/sources.js) and the latest /api/config.
import { createStore } from "./sources.js";

export const sources = createStore();
export const config = { current: null };
