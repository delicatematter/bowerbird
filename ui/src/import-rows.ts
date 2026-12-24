// What the Import screen makes of each path a scan listed. Apart from import-screen.tsx so node --test can import it.
import type {
  ExternalIds,
  Fit,
  Kind,
  LibraryAdoptInput,
  LibraryUnmatchedOutput,
  MediaPathUnmatched,
  PartNumber,
  SeasonOnDisk,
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

/** A row with a match is ticked, the suggested one or one a person gave, unless a person ticked it otherwise by hand. */
export const isTicked = (match: Match, byHand?: boolean) => !!match.title && (byHand ?? true);

/** None passes over a row with no match, so it still ticks once a person gives it one. It holds for one not answered yet. */
export const noneUnticks = (match: Match) => !!match.title || match.sure === undefined;

/** Rows that wait on a person first: with no sure suggestion, or whose import failed. Each part keeps its order. */
export function waitingFirst<T extends Listed>(rows: T[], suggested: (row: T) => Match, failed: (row: T) => boolean): T[] {
  const waits = (row: T) => failed(row) || suggested(row).sure === undefined || needsMatch(suggested(row));
  return [...rows.filter(waits), ...rows.filter((row) => !waits(row))];
}

/** Why a match is not sure, against what the names on disk say. */
export function unsureWords(row: Listed, title: TitleMetadata): string {
  const year = row.found?.year;
  if (year == null) return "No year";
  return title.year === year ? "Other name" : `${year} on disk`;
}

/** What a person changed of what a show's row asks for: `seasons` in full. With neither, each season on disk and New episodes. */
export type Ask = { seasons?: number[]; newEpisodes?: boolean };

export function adoptInput(row: Listed, match: Match, profile: string, ask: Ask = {}): LibraryAdoptInput | undefined {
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
    seasons: isShow(title.kind) ? ask.seasons : undefined,
    new_episodes: isShow(title.kind) ? ask.newEpisodes : undefined,
  };
}

/** Paths library_ignore set aside, in every Media path. */
export const ignoredPaths = (listed: Pick<LibraryUnmatchedOutput, "ignored">): { media_path_id: string; path: string }[] =>
  Object.entries(listed.ignored).flatMap(([media_path_id, paths]) => paths.map((path) => ({ media_path_id, path })));

type Known = { title: Pick<TitleMetadata, "parts" | "status">; out: boolean[] };

export type SeasonAsk = {
  season: number;
  /** Episodes on disk. */
  held: number;
  /** Of its files, where their names say the season. */
  disk?: SeasonOnDisk;
  /** Episodes out by now, once the show is looked up. */
  out?: number;
  year?: string;
  /** Not all out, and no later season listed: as `season_airing` says it. */
  airing: boolean;
};

/** Each season on disk, and once the show is looked up each season it has, newest first. */
export function seasonAsks(row: Listed, match: Match, known?: Known): SeasonAsk[] {
  const parts = known?.title.parts ?? [];
  const held = new Map<number, number>(Object.entries(row.found?.seasons ?? {}).map(([season, { episodes }]) => [Number(season), episodes]));
  const add = (season: number | null | undefined) => season != null && held.set(season, (held.get(season) ?? 0) + 1);
  const { aired = [], absolute = [] } = row.found ?? {};
  aired.forEach((day) => add(parts.find((part) => part.release_dates.air === day)?.season));
  if (absolute.length > 0) {
    const seasons = absoluteSeasons(parts);
    absolute.forEach((number) => add(seasons.get(number)));
  }
  if (!row.found) add(match.episode?.season ?? seasonNamed(row.path));
  const listed = parts.map((part) => part.season).filter((season) => season !== null);
  const last = Math.max(...listed);
  return [...new Set([...held.keys(), ...listed])]
    .sort((a, b) => b - a)
    .map((season) => {
      const own = parts.map((part, at) => ({ part, out: known?.out[at] })).filter(({ part }) => part.season === season);
      const out = own.filter((one) => one.out).length;
      return {
        season,
        held: held.get(season) ?? 0,
        disk: row.found?.seasons[season],
        out: known && out,
        year: own.map(({ part }) => part.release_dates.air).find((air) => !!air)?.slice(0, 4),
        airing: season > 0 && season === last && known?.title.status !== "ended" && out < own.length,
      };
    });
}

/** The season of each Absolute number, as the server's `AbsoluteNumbers` has it: the source's own, else counted. */
function absoluteSeasons(parts: TitleMetadata["parts"]): Map<number, number> {
  const own = parts.flatMap(({ absolute, season }) => (absolute != null && season !== null ? [[absolute, season] as const] : []));
  if (own.length > 0) return new Map(own);
  const counted = parts.flatMap(({ season, number }) => (season && number !== null ? [{ season, number }] : [])).sort((a, b) => a.season - b.season || a.number - b.number);
  return new Map(counted.map(({ season }, at) => [at + 1, season]));
}

function seasonNamed(path: string): number | undefined {
  const named = /\bS(\d{1,2})E\d|\b(\d{1,2})x\d{2}\b/i.exec(path);
  return named ? Number(named[1] ?? named[2]) : undefined;
}

/** Whether what is on disk says its seasons: without that, no tick could be trusted. */
export const saysSeasons = (row: Listed, match: Match) =>
  row.found ? isShow(row.found.kind) : !!match.title && isShow(match.title.kind) && (match.episode?.season ?? seasonNamed(row.path)) !== undefined;

/** Wanted whole: what a person chose, else each season with a file, the specials like any other. */
export const seasonAsked = (ask: Ask, { season, held }: SeasonAsk) => ask.seasons?.includes(season) ?? held > 0;

/** A season ticked or not. One still airing takes New episodes off with it and gives them back, as on the show's page. */
export function withSeason(ask: Ask, seasons: SeasonAsk[], one: SeasonAsk, on: boolean): Ask {
  const wanted = seasons.filter((other) => (other === one ? on : seasonAsked(ask, other))).map(({ season }) => season);
  return { seasons: wanted, newEpisodes: one.airing ? (on ? undefined : false) : ask.newEpisodes };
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

const TABS = ["all", "match", "ignored", "left"] as const;

/** Import's tab and name filter, as its address holds them, on the Library's tab and in setup (`/?unmatched=match&path=heat`). */
export type ImportFilter = { tab: (typeof TABS)[number]; name: string };

export const importFilterOf = (query: URLSearchParams): ImportFilter => ({
  tab: TABS.find((tab) => tab === query.get("unmatched")) ?? "all",
  name: query.get("path") ?? "",
});

/** The tab that is open: the one asked for, or in the Library with nothing to import and none asked for, the first with rows. */
export function openTab(query: URLSearchParams, counts: { all: number; match: number; left: number }): ImportFilter["tab"] {
  const opensItself = query.get("unmatched") === "" && counts.all === 0;
  return (opensItself && (["match", "left"] as const).find((tab) => counts[tab] > 0)) || importFilterOf(query).tab;
}

/** The address's query with `next` in it, whatever else it holds kept. */
export function withImportFilter(query: URLSearchParams, next: Partial<ImportFilter>): string {
  const { name } = { ...importFilterOf(query), ...next };
  const kept = new URLSearchParams(query);
  if (next.tab) kept.set("unmatched", next.tab);
  if (name) kept.set("path", name);
  else kept.delete("path");
  return kept.toString().replace(/=(?=&|$)/g, "");
}
