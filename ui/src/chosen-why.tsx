// Why a chosen Release won, beside its name: in the words its History has.
import type { ChosenWhy } from "./types";
import { chosenWords } from "./words";

/** The line a `title.matched` event carries. */
export function ChosenReason({ why }: { why: ChosenWhy }) {
  return <span className="muted">{chosenWords(why)}</span>;
}
