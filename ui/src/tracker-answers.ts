// What a search came to at each Tracker, from its single searches.
import { readToday } from "./free-text.ts";
import { TRACKER_STEP, type SearchFailure, type SearchTerms, type StepResult } from "./types.ts";

export type TrackerAnswer = {
  tracker: string;
  /** Over all its searches. */
  releases: number;
  /** Null when any of its searches was answered. */
  failed: SearchFailure | null;
  searches: SearchTerms[];
};

/** One per Tracker, in the order asked. `unsearched`: those that failed, of which one that broke has no search of its own. */
export function trackerAnswers(terms: SearchTerms[], unsearched: string[] = []): TrackerAnswer[] {
  const answers = new Map<string, TrackerAnswer>();
  for (const one of terms) {
    const failed = one.failed ?? null;
    const known = answers.get(one.tracker_id);
    if (!known) {
      answers.set(one.tracker_id, { tracker: one.tracker_id, releases: one.releases, failed, searches: [one] });
      continue;
    }
    known.releases += one.releases;
    if (failed === null) known.failed = null;
    known.searches.push(one);
  }
  for (const tracker of unsearched) {
    if (!answers.has(tracker)) answers.set(tracker, { tracker, releases: 0, failed: "failed", searches: [] });
  }
  return [...answers.values()];
}

/** Every Tracker of an open search by its id, so that none moves as they answer. No `answer` while it is asked. */
export function trackerLine(asking: string[], terms: SearchTerms[], unsearched: string[]): { tracker: string; answer?: TrackerAnswer }[] {
  return [
    ...asking.map((tracker) => ({ tracker })),
    ...trackerAnswers(terms, unsearched).map((answer) => ({ tracker: answer.tracker, answer })),
  ].sort((a, b) => (a.tracker < b.tracker ? -1 : 1));
}

/** The searches among a Job's steps; not a Feed's Releases, nor those another Job found. */
export const searchesOf = (steps: StepResult[]): SearchTerms[] =>
  steps.flatMap(({ step, outcome, detail }) =>
    detail?.name === "searched" && readToday(step).startsWith(TRACKER_STEP)
      ? [{ tracker_id: detail.tracker_ids[0], terms: detail.terms ?? null, releases: detail.releases, failed: outcome === "ok" ? null : (detail.failed ?? "failed") }]
      : [],
  );
