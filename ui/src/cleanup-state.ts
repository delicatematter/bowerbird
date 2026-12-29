// What a Title's page says of its marks for cleanup: which stands over a season, and what Keep there would answer.
import type { CleanupState, TitleReadOutput } from "./types.ts";

type Got = Pick<TitleReadOutput, "cleanup">;

const rowOf = (got: Got, season: number | null): CleanupState | undefined => got.cleanup?.find((row) => row.season === season);

const marked = (row: CleanupState | undefined): CleanupState | undefined => (row && !row.keep && row.marked_at ? row : undefined);

/** The mark on the film or the whole show. */
export const titleMark = (got: Got) => marked(rowOf(got, null));

export const isTitleKept = (got: Got): boolean => rowOf(got, null)?.keep ?? false;

/** Whether something of the Title waits for approval or is approved. */
export const hasMark = (got: Got): boolean => got.cleanup?.some(marked) ?? false;

/** The mark a season is under: its own, else the show's, which leaves out a kept season. */
export const seasonMark = (got: Got, season: number | null): CleanupState | undefined =>
  rowOf(got, season)?.keep ? undefined : (marked(rowOf(got, season)) ?? titleMark(got));

/** Whether a season has a Keep of its own: not where the show's row says the same of it. */
export function hasOwnKeep(got: Got, season: number | null): boolean {
  const [show, mark] = [titleMark(got), seasonMark(got, season)];
  return !!mark && (!show || !mark.approved_at !== !show.approved_at || mark.approves_at !== show.approves_at);
}

/** Kept by itself; under a kept show the Cleanup row says it once. */
export const isSeasonKept = (got: Got, season: number | null): boolean => !isTitleKept(got) && (rowOf(got, season)?.keep ?? false);
