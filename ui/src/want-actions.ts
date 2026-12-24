// What a Want offers in each state, on every page: an action that would do nothing is not shown.
import type { DatedPart, WantState } from "./types";

export type WantAction = "search" | "pick" | "forget" | "ask_again";

const OPEN: WantAction[] = ["search", "pick", "forget"];

/** A canceled Want asks again before anything else; a Done one reopens only by asking for more (BEHAVIORS.md 1.27). */
const BY_STATE: Partial<Record<WantState, WantAction[]>> = {
  canceled: ["ask_again"],
  available: ["pick"],
  not_loaded: ["forget"],
  read_only: ["forget"],
};

export function offers(state: WantState, action: WantAction): boolean {
  return (BY_STATE[state] ?? OPEN).includes(action);
}

/**
 * Search now on a Title's page. A choosing Part takes it: asking ends a Feed's wait (BEHAVIORS.md 4.6). A film being
 * searched keeps the button, off, so it does not come and go.
 */
export function searchNow(want: { matched: boolean; state: WantState } | null, film: boolean, parts: Pick<DatedPart, "id" | "state" | "choosing">[], planned: string[]): "on" | "off" | undefined {
  // Nothing is searched until the Want is matched (BEHAVIORS.md 1.2).
  if (want && !want.matched) return undefined;
  const asked = !!want && offers(want.state, "search");
  if (asked && parts.some((part) => part.state === "missing" || part.choosing)) return "on";
  if (parts.some((part) => part.state === "available" && planned.includes(part.id))) return "on";
  return asked && film && parts.some((part) => part.state === "searching") ? "off" : undefined;
}
