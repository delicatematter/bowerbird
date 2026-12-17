// Type-only imports, so `node --test` runs its test without a bundler.
import type { Title, TitleFile, TitleMetadata } from "./types";

/**
 * want_add finds the Title by its ids; without them it is the Match panel's to settle.
 * Here because Change match is the one tested gate; Want, Ask and Cancel share it.
 */
export function isWantable(title: Title): boolean {
  const { tmdb_id, tvdb_id, imdb_id } = title.ids;
  return !title.needs_pick && (tmdb_id != null || tvdb_id != null || imdb_id != null);
}

/** Change match is offered once a match is settled: a Want still matching has none to change. */
export const offersRematch = (title: Title, want: { matched: boolean } | null | undefined) =>
  isWantable(title) && (!want || want.matched);

/** `title_refresh` onto the picked entry: the Title stays, only its ids change. */
export const rematchInput = (title: Title, picked: TitleMetadata) => ({ title_id: title.id, ...picked.ids });

/** The held film's running time by its headers, its pieces added up; none while one is unread. */
export function heldRunningSeconds(files: TitleFile[]): number | undefined {
  // Without pieces a film holds one copy; the first stands for it.
  const pieces = files.some((file) => file.piece != null) ? files.filter((file) => file.piece != null) : files.slice(0, 1);
  let sum = 0;
  for (const file of pieces) {
    if (file.not_found || !file.running_seconds) return undefined;
    sum += file.running_seconds;
  }
  return sum || undefined;
}

/** How an entry's listed running time stands to the held film's, when more than a tenth off. */
export function lengthAgainst(held: number, listedMinutes: number): "shorter" | "longer" | undefined {
  const listed = listedMinutes * 60;
  if (Math.abs(listed - held) <= held / 10) return undefined;
  return listed < held ? "shorter" : "longer";
}
