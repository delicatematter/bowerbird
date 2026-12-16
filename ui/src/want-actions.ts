// What a Want offers in each state, on every page: an action that would do nothing is not shown (#1863).
import type { WantState } from "./types";

export type WantAction = "search" | "pick" | "episodes" | "cancel" | "forget" | "ask_again";

const OPEN: WantAction[] = ["search", "pick", "episodes", "cancel", "forget"];

/** A canceled Want asks again before anything else; a Done one reopens only by asking for more (BEHAVIORS.md 1.27). */
const BY_STATE: Partial<Record<WantState, WantAction[]>> = {
  canceled: ["ask_again"],
  available: ["pick", "episodes"],
  read_only: ["episodes", "cancel", "forget"],
};

export function offers(state: WantState, action: WantAction): boolean {
  return (BY_STATE[state] ?? OPEN).includes(action);
}
