// The one place the UI asks the mode (invariant 7). No JSX, so node --test imports it.
import type { Mode } from "./types";

/** In Shadow the header says so, and Compare takes Activity's place; `/activity` stays a page so links into it work. */
export const inShadow = (mode: Mode) => mode === "shadow";

/** The Config item's id after `base` in an address; nothing when it does not decode, as in `/settings/trackers/%E0`. */
export function addressedId(path: string, base: string): string | undefined {
  const part = path.startsWith(`${base}/`) ? path.slice(base.length + 1) : "";
  if (part === "" || part.includes("/")) return undefined;
  try {
    return decodeURIComponent(part);
  } catch {
    return undefined;
  }
}
