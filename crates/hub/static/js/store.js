// Shared state of the shell: the source store (js/sources.js) and the latest /api/config.
import { createStore } from "./sources.js";

export const sources = createStore();
export const config = { current: null };

/** The Live page's active trains (js/live-model.js state), kept across page visits. */
let liveState = null;
export const live = { get: () => liveState, set: (s) => { liveState = s; } };
