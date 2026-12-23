// What the Import screen makes of each path a scan listed. Apart from import-screen.tsx so node --test can import it.
import type {
  ExternalIds,
  Fit,
  Kind,
  LibraryAdoptInput,
  LibraryUnmatchedOutput,
  MediaPathUnmatched,
  PartNumber,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
} from "./types";
import { isShow } from "./words.ts";

/** A film or show, or a video a person can say is one. The rest cannot be imported as it lies. */
export const IMPORTABLE: Unmatchable[] = ["not_imported", "no_title", "no_year", "no_episode", "no_show_folder", "auto_adopt_off", "unscanned"];

export type Listed = Pick<MediaPathUnmatched, "media_path_id" | "path" | "reason" | "found">;

/** What a row is taken as. `sure`: the source's own answer, or `picked` once a person chose; absent until it answered. */
export type Match = { sure?: Fit["sure"] | "picked"; title?: TitleMetadata; several?: number; episode?: PartNumber };

export const rowId = (row: Pick<Listed, "media_path_id" | "path">) => `${row.media_path_id}/${row.path}`;

/** What the names on disk give to look a row up by; a film with no year by its name. Undefined where they say nothing. */
export function clues(row: Listed): Clues | undefined {
  if (row.found) return row.found;
  const read = row.reason === "no_year" ? guess(row.path) : undefined;
  return read?.kind === "film" && read.name ? { kind: "film", name: read.name, year: null } : undefined;
}

type Clues = { kind: Kind; name: string; year: number | null; ids?: ExternalIds };

/** The key two rows read as the same Title share; undefined where nothing can be looked up. */
export function asked(row: Listed): string | undefined {
  const read = clues(row);
  return read && JSON.stringify([read.kind, read.name, read.year, read.ids]);
}

export const hasId = (ids: ExternalIds) => ids.tmdb_id != null || ids.tvdb_id != null || ids.imdb_id != null;

const sameIds = (a: ExternalIds, b: ExternalIds) => a.tmdb_id === b.tmdb_id && a.tvdb_id === b.tvdb_id && a.imdb_id === b.imdb_id;

const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

/** What a row is called: a film's folder where no other row lies in it, else its own path. */
export function shortPaths(rows: Pick<Listed, "media_path_id" | "path">[]): (row: Pick<Listed, "media_path_id" | "path">) => string {
  const folder = (row: Pick<Listed, "media_path_id" | "path">) => `${row.media_path_id}/${folderOf(row.path)}`;
  const held = new Map<string, number>();
  for (const row of rows) held.set(folder(row), (held.get(folder(row)) ?? 0) + 1);
  return (row) => (folderOf(row.path) && held.get(folder(row)) === 1 ? folderOf(row.path) : row.path);
}

export function matchOf({ titles, fit }: Pick<TitleSearchOutput, "titles" | "fit">): Match {
  if (!fit || fit.sure === "none") return { sure: "none" };
  if (fit.sure === "several") return { sure: "several", several: fit.ids.length };
  const title = titles.find((one) => fit.ids.some((ids) => sameIds(ids, one.title.ids)))?.title;
  return title ? { sure: fit.sure, title } : { sure: "none" };
}

/** It waits on a person: nothing to take it as, or not surely. */
export const needsMatch = (match: Match) => match.sure === "no" || match.sure === "several" || match.sure === "none";

/** A sure or chosen match starts ticked; one a person has to look at does not. */
export const startsTicked = (match: Match) => match.sure === "yes" || match.sure === "picked";

/** Why a match is not sure, against what the names on disk say. */
export function unsureWords(row: Listed, title: TitleMetadata): string {
  const year = row.found?.year;
  if (year == null) return "No year";
  return title.year === year ? "Other name" : `${year} on disk`;
}

export function adoptInput(row: Listed, match: Match, profile: string): LibraryAdoptInput | undefined {
  const { title, episode } = match;
  if (!title) return undefined;
  return {
    media_path_id: row.media_path_id,
    path: row.path,
    profile_id: profile,
    kind: title.kind,
    name: title.name,
    year: title.year ?? undefined,
    ids: title.ids,
    episode: isShow(title.kind) ? episode : undefined,
  };
}

/** Paths library_ignore set aside, in every Media path. */
export const ignoredPaths = (listed: Pick<LibraryUnmatchedOutput, "ignored">): { media_path_id: string; path: string }[] =>
  Object.entries(listed.ignored).flatMap(([media_path_id, paths]) => paths.map((path) => ({ media_path_id, path })));

/** A season's episodes out by now, against those on disk. */
export function seasonAired(parts: TitleMetadata["parts"], out: boolean[], season: number): { out: number; year?: string } {
  const own = parts.map((part, at) => ({ part, out: out[at] })).filter(({ part }) => part.season === season);
  const first = own.map(({ part }) => part.release_dates.air).find((air) => !!air);
  return { out: own.filter((one) => one.out).length, year: first?.slice(0, 4) };
}

/** A name and year to search by, from what the path says before release words begin. */
export function guess(path: string): { name: string; kind: Kind } {
  const parts = path.split("/");
  const file = (parts[parts.length - 1] ?? "").replace(/\.[^.]+$/, "");
  const episode = /\bS\d{1,2}E\d{1,3}\b|\b\d{1,2}x\d{2}\b/i.test(file);
  // A folder with a year in it names the film; otherwise the file is the better clue.
  const folder = parts.length > 1 ? (parts[0] ?? "") : "";
  const words = (/\b(19|20)\d\d\b/.test(folder) ? folder : file).replace(/[._]+/g, " ");
  const cut = words.search(/[([]|\b(19|20)\d\d\b|\b(480|576|720|1080|2160)p\b|\bS\d{1,2}E\d{1,3}\b|\bseason\b/i);
  return { name: (cut > 0 ? words.slice(0, cut) : words).trim(), kind: episode ? "show" : "film" };
}
