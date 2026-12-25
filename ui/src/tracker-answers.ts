// What a search came to at each Tracker, from its single searches. Type-only imports, so the tests run it alone.
import type { SearchFailure, SearchTerms, StepResult } from "./types";

export type TrackerAnswer = {
  tracker: string;
  /** Over all its searches. */
  releases: number;
  /** Null when any of its searches was answered. */
  failed: SearchFailure | null;
  searches: SearchTerms[];
};

/** One per Tracker, in the order asked. `unsearched`: those that failed, which an older build stored without their searches. */
export function trackerAnswers(terms: SearchTerms[], unsearched: string[] = []): TrackerAnswer[] {
  const answers = new Map<string, TrackerAnswer>();
  for (const one of terms) {
    const failed = one.failed ?? null;
    const known = answers.get(one.indexer_id);
    if (!known) {
      answers.set(one.indexer_id, { tracker: one.indexer_id, releases: one.releases, failed, searches: [one] });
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

/** Every Tracker of an open search by its id, so that none moves as they answer. */
export function trackerLine(asking: string[], terms: SearchTerms[], unsearched: string[]): { tracker: string; mark: "asking" | "answered" | "failed" }[] {
  return [
    ...asking.map((tracker) => ({ tracker, mark: "asking" as const })),
    ...trackerAnswers(terms, unsearched).map(({ tracker, failed }) => ({ tracker, mark: failed ? ("failed" as const) : ("answered" as const) })),
  ].sort((a, b) => (a.tracker < b.tracker ? -1 : 1));
}

/** The searches among a Job's steps; not a Feed's Releases, nor those another Job found. */
export const searchesOf = (steps: StepResult[]): SearchTerms[] =>
  steps.flatMap(({ step, outcome, detail }) =>
    detail?.name === "searched" && step.startsWith("indexer ")
      ? [{ indexer_id: detail.indexer_ids[0], terms: detail.terms ?? null, releases: detail.releases, failed: outcome === "ok" ? null : (detail.failed ?? "failed") }]
      : [],
  );
