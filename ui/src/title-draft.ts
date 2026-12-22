// What a Title's page has changed and not saved: every edit, what `title_save` is asked, and what Preview says Save does.
import { asks } from "./scope-adding.ts";
import type { SavePart, Title, TitleFile, TitleGetOutput, TitleMetadata, TitleMoveOutput, TitleSaveInput, TitleSaveOutput, TitleSeason } from "./types.ts";
import { countOf, isShow, nameAndYear, seasonLabel } from "./words.ts";

export type Picked = { name: string; sizeText: string };

export type SeasonEdit = { wanted?: boolean; delete?: boolean; release?: Picked };

export type TagEdits = { added: string[]; removed: string[] };

export type TitleEdits = {
  /** "" is no Profile. */
  profile?: string;
  locked?: boolean;
  tags?: TagEdits;
  /** A film's; a show is wanted by its seasons. */
  wanted?: boolean;
  newEpisodes?: boolean;
  seasons?: Record<number, SeasonEdit>;
  release?: Picked;
  /** The plan it was picked by: Save moves only what it showed. */
  move?: TitleMoveOutput;
  match?: TitleMetadata;
};

/** One change: what is counted, and what a refusal stands under. */
export type EditKey = Exclude<keyof TitleEdits, "seasons"> | `season.${number}`;

type Got = Pick<TitleGetOutput, "title" | "want" | "seasons" | "media_files" | "downloads" | "parts_available" | "parts_out_all">;

const NO_TAGS: TagEdits = { added: [], removed: [] };

const seasonAt = (got: Pick<Got, "seasons">, season: number) => got.seasons.find((group) => group.season === season);

const newEpisodesNow = ({ want }: Pick<Got, "want">): boolean => !asks(want) && want.scope.future;

/** `edits` against what is saved now: a value as saved is no edit. */
export function pending(got: Got, edits: TitleEdits): TitleEdits {
  const { title } = got;
  const next: TitleEdits = { ...edits };
  if (next.profile === (title.profile_id ?? "")) delete next.profile;
  if (next.locked === title.locked) delete next.locked;
  if (next.wanted === !asks(got.want)) delete next.wanted;
  if (next.newEpisodes === newEpisodesNow(got)) delete next.newEpisodes;
  const added = (next.tags?.added ?? []).filter((tag) => !title.tags.includes(tag));
  const removed = (next.tags?.removed ?? []).filter((tag) => title.tags.includes(tag));
  next.tags = added.length + removed.length > 0 ? { added, removed } : undefined;
  const seasons = Object.entries(next.seasons ?? {}).flatMap(([season, edit]): [string, SeasonEdit][] => {
    const wanted = edit.wanted === !!seasonAt(got, Number(season))?.wanted ? undefined : edit.wanted;
    const kept = defined({ ...edit, wanted });
    return Object.keys(kept).length > 0 ? [[season, kept]] : [];
  });
  next.seasons = seasons.length > 0 ? Object.fromEntries(seasons) : undefined;
  return defined(next);
}

const defined = <T extends object>(of: T): T => Object.fromEntries(Object.entries(of).filter(([, value]) => value !== undefined)) as T;

export function changesOf(edits: TitleEdits): EditKey[] {
  const { seasons, ...rest } = edits;
  return [...(Object.keys(rest) as Exclude<keyof TitleEdits, "seasons">[]), ...Object.keys(seasons ?? {}).map((season): EditKey => `season.${Number(season)}`)];
}

/** `now` without the edits `sent`, but for any edited again since. */
export function unsent(now: TitleEdits, sent: TitleEdits): TitleEdits {
  const own = Object.entries(now).filter(([key, value]) => key !== "seasons" && value !== sent[key as keyof TitleEdits]);
  const seasons = Object.entries(now.seasons ?? {}).filter(([season, edit]) => edit !== sent.seasons?.[Number(season)]);
  return { ...Object.fromEntries(own), ...(seasons.length > 0 ? { seasons: Object.fromEntries(seasons) } : {}) };
}

// ---- Tags.

export const tagAdded = (title: Title, tags: TagEdits = NO_TAGS, tag: string): TagEdits => ({
  added: title.tags.includes(tag) || tags.added.includes(tag) ? tags.added : [...tags.added, tag],
  removed: tags.removed.filter((one) => one !== tag),
});

export const tagRemoved = (title: Title, tags: TagEdits = NO_TAGS, tag: string): TagEdits => ({
  added: tags.added.filter((one) => one !== tag),
  removed: title.tags.includes(tag) && !tags.removed.includes(tag) ? [...tags.removed, tag] : tags.removed,
});

// ---- Seasons.

export const seasonWanted = (got: Pick<Got, "seasons">, edits: TitleEdits, season: number): boolean => edits.seasons?.[season]?.wanted ?? !!seasonAt(got, season)?.wanted;

export const newEpisodesOn = (got: Pick<Got, "want">, edits: TitleEdits): boolean => edits.newEpisodes ?? newEpisodesNow(got);

export const seasonEdited = (edits: TitleEdits, season: number, change: SeasonEdit): TitleEdits => ({
  ...edits,
  seasons: { ...edits.seasons, [season]: { ...edits.seasons?.[season], ...change } },
});

/**
 * A season selected or not. Off while it still airs, it takes New episodes off with it, and on again it gives them back;
 * a finished season leaves them.
 */
export function seasonSelected(got: Got, edits: TitleEdits, group: TitleSeason, on: boolean): TitleEdits {
  if (group.season === null) return edits;
  const next = seasonEdited(edits, group.season, on ? { wanted: true, delete: undefined } : { wanted: false, release: undefined });
  if (!group.airing) return next;
  if (!on) return newEpisodesOn(got, edits) ? { ...next, newEpisodes: false } : next;
  return edits.newEpisodes === false ? { ...next, newEpisodes: undefined } : next;
}

/** Whether a Save leaves the Title wanted. */
export function wantedAfter(got: Got, edits: TitleEdits): boolean {
  if (edits.profile === "") return false;
  if (!isShow(got.title.kind)) return edits.wanted ?? !asks(got.want);
  return newEpisodesOn(got, edits) || got.seasons.some(({ season, wanted }) => (season === null ? wanted : seasonWanted(got, edits, season)));
}

/** What a season's edit does, under its name. */
export function seasonNote(group: TitleSeason, edit: SeasonEdit): string | undefined {
  const have = group.parts_available;
  const missing = Math.max(0, group.parts_out_all - have);
  const its = have === 1 ? "Its file" : `Its ${have} files`;
  if (edit.delete) return `${its} ${have === 1 ? "is" : "are"} deleted`;
  if (edit.release) return edit.release.name;
  if (edit.wanted === false) return have > 0 ? `${its} ${have === 1 ? "stays" : "stay"}` : "Not wanted";
  if (!edit.wanted) return undefined;
  if (missing > 0) return `Searches ${countOf(missing, "missing episode")}`;
  return have > 0 ? "Looks for better files" : "Wanted once it airs";
}

// ---- Save.

/** `title_save`'s input: only what was edited. */
export function saveInput(title: Pick<Title, "id">, edits: TitleEdits): TitleSaveInput {
  const seasons = Object.entries(edits.seasons ?? {}).map(([season, edit]) => ({ season: Number(season), ...edit }));
  const those = (takes: (edit: SeasonEdit) => boolean | undefined) => {
    const its = seasons.filter(takes).map(({ season }) => season);
    return its.length > 0 ? its : undefined;
  };
  const releases = [edits.release, ...seasons.map(({ release }) => release)].flatMap((release) => release?.name ?? []);
  return defined({
    title_id: title.id,
    match_ids: edits.match?.ids,
    tags_added: edits.tags?.added,
    tags_removed: edits.tags?.removed,
    profile_id: edits.profile === undefined ? undefined : edits.profile || null,
    locked: edits.locked,
    wanted: edits.wanted,
    seasons_wanted: those(({ wanted }) => wanted),
    seasons_unwanted: those(({ wanted }) => wanted === false),
    seasons_deleted: those((edit) => edit.delete),
    new_episodes: edits.newEpisodes,
    media_path_id: edits.move?.to,
    release_names: releases.length > 0 ? releases : undefined,
  });
}

/** The edits a refused part of a save is about. */
export function refusedKeys(edits: TitleEdits, part: SavePart): EditKey[] {
  const keys = changesOf(edits);
  const seasons = (takes: (edit: SeasonEdit) => unknown) => keys.filter((key) => key.startsWith("season.") && takes(edits.seasons![Number(key.slice("season.".length))]));
  switch (part) {
    case "wanted":
      return [...keys.filter((key) => key === "wanted" || key === "newEpisodes"), ...seasons(({ wanted }) => wanted !== undefined)];
    case "delete":
      return seasons((edit) => edit.delete);
    case "release":
      return [...keys.filter((key) => key === "release"), ...seasons(({ release }) => release)];
    default:
      return [part];
  }
}

// ---- Preview: only what Save will do, by `title_save`'s plan.

export type SettingChange = { name: string; now: string; after: string };

/** The files of a season, as its Delete takes them. */
export function seasonFiles(got: Pick<Got, "seasons" | "media_files">, season: number): TitleFile[] {
  const ids = new Set(seasonAt(got, season)?.parts?.map((part) => part.id));
  return got.media_files.filter((file) => ids.has(file.part_id));
}

/** A film's one file whole, else the Title's folder. */
export const movedAs = (plan: Pick<TitleMoveOutput, "files" | "folder">, show: boolean): string => (!show && plan.files.length === 1 ? plan.files[0].path : plan.folder);

/** "season 12", "seasons 11 and 12", "7 seasons". */
function seasonsSaid(seasons: number[]): string {
  if (seasons.length > 2) return countOf(seasons.length, "season");
  const named = [...seasons].sort((a, b) => a - b);
  if (named.includes(0)) return named.map((season) => seasonLabel(season).toLowerCase()).reverse().join(" and ");
  return `season${named.length > 1 ? "s" : ""} ${named.join(" and ")}`;
}

/** "Will search for season 12": one line, no Tracker asked. */
export function searchLine({ search, title }: Pick<TitleSaveOutput, "search"> & { title: Pick<Title, "name" | "year"> }): string | undefined {
  if (!search) return undefined;
  return `Will search for ${search.seasons.length > 0 ? seasonsSaid(search.seasons) : nameAndYear(title.name, title.year)}`;
}

const onOff = (on: boolean) => (on ? "On" : "Off");

/** Each edited setting as it is and as Save leaves it; `saved` is the plan's Title, whose new match brings Tags of its own. */
export function settingsOf(got: Got, edits: TitleEdits, saved: Pick<Title, "tags">): SettingChange[] {
  const { title } = got;
  const rows: SettingChange[] = [];
  const row = (name: string, now: string, after: string) => void rows.push({ name, now, after });
  if (edits.match) row("Match", nameAndYear(title.name, title.year), nameAndYear(edits.match.name, edits.match.year));
  if (edits.profile !== undefined) row("Profile", title.profile_id ?? "None", edits.profile || "None");
  if (edits.wanted !== undefined) row("Wanted", onOff(!edits.wanted), onOff(edits.wanted));
  if (edits.move) row("Media path", edits.move.from, edits.move.to);
  const tags = [title.tags, saved.tags].map((all) => [...all].sort().join(", ") || "None");
  if (tags[0] !== tags[1]) row("Tags", tags[0], tags[1]);
  for (const group of [...got.seasons].sort((a, b) => (b.season ?? 0) - (a.season ?? 0))) {
    const edit = group.season === null ? undefined : edits.seasons?.[group.season];
    if (group.season === null || !edit || (edit.wanted === undefined && !edit.delete)) continue;
    const of = (wanted: boolean, have: number) => `${wanted ? "Wanted" : "Not wanted"}, ${have} of ${group.parts_out_all || group.parts_total}`;
    row(seasonLabel(group.season), of(group.wanted, group.parts_available), of(edit.wanted ?? group.wanted, edit.delete ? 0 : group.parts_available));
  }
  if (edits.newEpisodes !== undefined) row("New episodes", onOff(!edits.newEpisodes), onOff(edits.newEpisodes));
  if (edits.locked !== undefined) row("Locked", onOff(!edits.locked), onOff(edits.locked));
  return rows;
}
