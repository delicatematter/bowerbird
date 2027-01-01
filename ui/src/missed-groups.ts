// Misses of a show's last search that came to the same, so a season of them reads as a few lines.
import { trackerAnswers } from "./tracker-answers.ts";
import type { Missed } from "./types";
import { cameTo, closestWords } from "./words.ts";

/** `missed` by what each came to: its lead, its closest Release's quality, and each Tracker's answer. In the order served. */
export function sameMisses(missed: Missed[]): Missed[][] {
  const groups = new Map<string, Missed[]>();
  for (const one of missed) {
    const answers = trackerAnswers(one.terms, one.unsearched).map((answer) => [answer.tracker, cameTo(answer)]);
    const key = JSON.stringify([one.lead, one.best && closestWords(one.best), answers]);
    groups.set(key, [...(groups.get(key) ?? []), one]);
  }
  return [...groups.values()];
}
