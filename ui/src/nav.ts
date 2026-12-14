// The one place the UI asks the mode (invariant 7). No JSX, so node --test imports it.
import type { Mode } from "./types";

/** In Shadow, Compare takes Activity's place in the header; `/activity` stays a page so links into it work. */
export const showsCompare = (mode: Mode) => mode === "shadow";
