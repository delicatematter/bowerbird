import type { Nudge, ScanProgress } from "./types";
import { wholeCountOf, wholeNumber } from "./words.ts";

/** "184 of 1,615 files"; `one` left out where its place says what is counted. */
export const doneOf = (done: number, total: number, one?: string): string => `${wholeNumber(done)} of ${one ? wholeCountOf(total, one) : wholeNumber(total)}`;

/**
 * How far each running scan is once `nudge` came, by Media path. Only a start clears it: after an end or a reload the page
 * still holds an older `media_path_list`, whose count would wind the reels back until the next one is read.
 */
export function scansReached(now: ReadonlyMap<string, ScanProgress>, nudge: Nudge): ReadonlyMap<string, ScanProgress> {
  if (nudge.name === "scan" && nudge.running) return new Map([...now].filter(([id]) => id !== nudge.media_path_id));
  if (nudge.name === "scan_progress") return new Map(now).set(nudge.media_path_id, { files: nudge.files, done: nudge.done ?? undefined });
  return now;
}
