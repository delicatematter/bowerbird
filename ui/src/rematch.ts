// Type-only imports, so `node --test` runs its test without a bundler.
import type { Title, TitleMetadata } from "./types";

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
