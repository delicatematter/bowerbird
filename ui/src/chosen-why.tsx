// Why a chosen Release won, beside its name: in the words its History has.
import type { ChosenWhy } from "./types";
import { chosenWords } from "./words";

/** The line a `release_chosen` event carries; an event logged by an older build has none. */
export function ChosenReason({ why }: { why: ChosenWhy }) {
  return <span className="muted">{chosenWords(why)}</span>;
}
