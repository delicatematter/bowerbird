// The one place the UI asks the mode (invariant 7). No JSX, so node --test imports it.
import type { Mode } from "./types";

/** In Shadow the header says so, and Compare takes Activity's place; `/activity` stays a page so links into it work. */
export const inShadow = (mode: Mode) => mode === "shadow";
