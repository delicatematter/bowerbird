// What a Title's page has changed and not saved: every edit, what `title_update` is asked, and what Preview says Save does.
import { hasTag } from "./placement-rules.ts";
import { asks } from "./scope-adding.ts";
import { STATES } from "./states.ts";
import type { SaveLooks, SavePart, Title, TitleReadOutput, TitleMetadata, TitleMoveOutput, TitleUpdateInput, TitleUpdateOutput, TitleSeason } from "./types.ts";
import { barredBy, CANNOT_SEARCH, countOf, dotJoined, isShow, LOCKED_WORDS, nameAndYear, NOT_SET, NOTHING_MORE_WANTED, NOTHING_WANTED, seasonLabel, soughtWords } from "./words.ts";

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

type Got = Pick<TitleReadOutput, "title" | "want" | "seasons" | "media_files" | "downloads" | "parts_available" | "parts_out_all">;

export const NO_TAGS: TagEdits = { added: [], removed: [] };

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
  const added = (next.tags?.added ?? []).filter((tag) => !hasTag(title.tags, tag));
  const removed = (next.tags?.removed ?? []).filter((tag) => hasTag(title.tags, tag));
  next.tags = added.length + removed.length > 0 ? { added, removed } : undefined;
  const seasons = Object.entries(next.seasons ?? {}).flatMap(([season, edit]): [string, SeasonEdit][] => {
    const group = seasonAt(got, Number(season));
    // Taking out a season wanted in part drops the episodes that are.
    const asSaved = edit.wanted === !!group?.wanted && !(group && partlyWanted(group));
    const wanted = asSaved ? undefined : edit.wanted;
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

export const tagAdded = (title: Pick<Title, "tags">, tags: TagEdits = NO_TAGS, tag: string): TagEdits => ({
  added: hasTag([...title.tags, ...tags.added], tag) ? tags.added : [...tags.added, tag],
  removed: tags.removed.filter((one) => !hasTag([tag], one)),
});

export const tagRemoved = (title: Pick<Title, "tags">, tags: TagEdits = NO_TAGS, tag: string): TagEdits => ({
  added: tags.added.filter((one) => !hasTag([tag], one)),
  removed: hasTag(title.tags, tag) && !hasTag(tags.removed, tag) ? [...tags.removed, tag] : tags.removed,
});

// ---- Seasons.

/** Not wanted whole, yet New episodes took in some of its episodes: "5 of 10 episodes wanted". */
export const partlyWanted = ({ wanted, parts_wanted, parts_total }: TitleSeason): string | undefined =>
  wanted || !parts_wanted ? undefined : `${parts_wanted} of ${countOf(parts_total, "episode")} wanted`;

export const seasonWanted = (got: Pick<Got, "seasons">, edits: TitleEdits, season: number): boolean => {
  const edit = edits.seasons?.[season];
  // A pick wants its season.
  return edit?.wanted ?? (!!edit?.release || !!seasonAt(got, season)?.wanted);
};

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

/** Its files deleted, which leaves none of it wanted. */
export const seasonDeleted = (got: Got, edits: TitleEdits, group: TitleSeason): TitleEdits =>
  group.season === null ? edits : seasonEdited(seasonSelected(got, edits, group, false), group.season, { delete: true });

/** A Release chosen for a season, which wants it: a drafted untick or deletion goes. */
export function seasonPicked(got: Got, edits: TitleEdits, season: number, release: Picked): TitleEdits {
  const group = seasonAt(got, season);
  const kept = group && edits.seasons?.[season]?.wanted === false ? seasonSelected(got, edits, group, true) : edits;
  return seasonEdited(kept, season, { release, delete: undefined });
}

/** A season as saved, and New episodes with it if its edit turned them off. */
export function seasonUndone(edits: TitleEdits, group: TitleSeason): TitleEdits {
  if (group.season === null) return edits;
  const { [group.season]: undone, ...seasons } = edits.seasons ?? {};
  return { ...edits, seasons, ...(group.airing && undone?.wanted === false && edits.newEpisodes === false && { newEpisodes: undefined }) };
}

/** Whether a Save leaves the Title wanted. */
export function wantedAfter(got: Pick<Got, "title" | "want" | "seasons">, edits: TitleEdits): boolean {
  if (!isShow(got.title.kind)) return edits.wanted ?? !asks(got.want);
  return newEpisodesOn(got, edits) || got.seasons.some(({ season, wanted }) => (season === null ? wanted : seasonWanted(got, edits, season)));
}

/** Whether an edit wants something while the Title has no Profile, which `title_update` refuses. */
export function needsProfile(title: Pick<Title, "profile_id">, edits: TitleEdits): boolean {
  if (edits.profile ?? title.profile_id) return false;
  return Boolean(edits.wanted || edits.newEpisodes || edits.release) || Object.values(edits.seasons ?? {}).some(({ wanted, release }) => wanted || release);
}

/**
 * What a season's edit does, under its name. `profiled`: the Title has a Profile, or the draft gives it one. `looks`: what
 * the save would look for, undefined until its plan answers. `locked`: as drafted.
 */
export function seasonNote(group: TitleSeason, edit: SeasonEdit, profiled = true, looks?: SaveLooks | null, locked = false): string | undefined {
  const have = group.parts_available;
  const missing = Math.max(0, group.parts_out_all - have);
  const its = have === 1 ? "Its file" : `Its ${have} files`;
  if (edit.delete) return `${its} ${have === 1 ? "is" : "are"} deleted`;
  if (!profiled && (edit.wanted || edit.release)) return "Needs a Profile";
  if (edit.release) return edit.release.name;
  if (edit.wanted === false) return have > 0 ? `${its} ${have === 1 ? "stays" : "stay"}` : "Not wanted";
  if (!edit.wanted) return undefined;
  const barred = barredBy(looks?.not_searched);
  if (missing > 0) return barred ? dotJoined([countOf(missing, "missing episode"), STATES[barred].word]) : `Searches ${countOf(missing, "missing episode")}`;
  if (have === 0) return "Wanted once it airs";
  if (locked) return LOCKED_WORDS;
  if (!looks) return undefined;
  if (!looks.better_seasons.includes(group.season ?? 0)) return NOTHING_MORE_WANTED;
  return barred ? STATES[barred].word : "Better files wanted";
}

// ---- Save.

/** `title_update`'s input: only what was edited. */
export function saveInput(title: Pick<Title, "id">, edits: TitleEdits): TitleUpdateInput {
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
    profile_id: edits.profile,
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

/** The edits that decide what is looked for, as `title_update` plans them; undefined when `edits` has none. */
export function looksInput(title: Pick<Title, "id">, edits: TitleEdits): TitleUpdateInput | undefined {
  const seasons = Object.entries(edits.seasons ?? {}).flatMap(([season, { wanted }]) => (wanted === undefined ? [] : [[season, { wanted }]]));
  const { profile, locked, wanted, newEpisodes } = edits;
  const deciding = defined({ profile, locked, wanted, newEpisodes, seasons: seasons.length > 0 ? Object.fromEntries(seasons) : undefined });
  return Object.keys(deciding).length > 0 ? { ...saveInput(title, deciding), plan: true } : undefined;
}

/**
 * The Download line under a draft that changes what is looked for, in words; undefined where it changes nothing. `looks`: what
 * the save would look for, by its plan, so nothing is promised over a season it leaves out.
 */
export function draftedWords(
  got: Pick<Got, "title" | "media_files" | "want" | "seasons">,
  edits: TitleEdits,
  looks: SaveLooks | null | undefined,
): string | undefined {
  const held = got.media_files.length > 0;
  if (edits.wanted === false && !held) return `${NOTHING_WANTED} once saved`;
  if (!edits.wanted && (!held || (edits.profile === undefined && edits.locked === undefined))) return undefined;
  if (!looks) return undefined;
  const barred = barredBy(looks.not_searched);
  // A film asked for before it is out misses nothing yet.
  const sought = soughtWords(isShow(got.title.kind), looks) ?? (edits.wanted ? "File wanted" : undefined);
  if (sought) return barred ? `${CANNOT_SEARCH} once saved: ${STATES[barred].word}` : `${sought} once saved`;
  if (edits.locked ?? got.title.locked) return edits.locked ? "Locked once saved: no better files" : undefined;
  if (edits.profile === undefined) return undefined;
  if (isShow(got.title.kind) && !wantedAfter(got, edits)) return `${NOTHING_WANTED} once saved`;
  return `${NOTHING_MORE_WANTED} once saved`;
}

const EDIT_NAMES: Record<Exclude<EditKey, `season.${number}`>, string> = {
  profile: "Profile",
  wanted: "Wanted",
  release: "Release",
  move: "Media path",
  tags: "Tags",
  newEpisodes: "New episodes",
  match: "Match",
  locked: "Locked",
};

/** An edit as its line names it: "Media path", "Delete season 12". */
export function editName(edits: TitleEdits, key: EditKey): string {
  if (!key.startsWith("season.")) return EDIT_NAMES[key as keyof typeof EDIT_NAMES];
  const season = Number(key.slice("season.".length));
  return edits.seasons?.[season]?.delete ? `Delete ${seasonLabel(season).toLowerCase()}` : seasonLabel(season);
}

// ---- Preview: only what Save will do, by `title_update`'s plan.

export type SettingChange = { name: string; now: string; after: string };

/** A film's one file whole, else the Title's folder; empty with no file. */
export const movedAs = (plan: Pick<TitleMoveOutput, "files" | "folder">, show: boolean): string => (!show && plan.files.length === 1 ? plan.files[0].path : (plan.folder ?? ""));

/** "season 12", "seasons 11 and 12", "7 seasons". */
function seasonsSaid(seasons: number[]): string {
  if (seasons.length > 2) return countOf(seasons.length, "season");
  const named = [...seasons].sort((a, b) => a - b);
  if (named.includes(0)) return named.map((season) => seasonLabel(season).toLowerCase()).reverse().join(" and ");
  return `season${named.length > 1 ? "s" : ""} ${named.join(" and ")}`;
}

/** "Will search for season 12": one line, no Tracker asked. */
export function searchLine({ search, title }: Pick<TitleUpdateOutput, "search"> & { title: Pick<Title, "name" | "year"> }): string | undefined {
  if (!search) return undefined;
  return `Will search for ${search.seasons.length > 0 ? seasonsSaid(search.seasons) : nameAndYear(title.name, title.year)}`;
}

const onOff = (on: boolean) => (on ? "On" : "Off");

const named = (word: string, tags: string[]) => tags.length > 0 && `${word} ${tags.join(", ")}`;

/** "Has crime" to "No crime, has dark-comedy": only the Tags that change. */
const tagsSaid = (has: string[], no: string[]) => {
  const said = [named("no", no), named("has", has)].filter(Boolean).join(", ");
  return said.charAt(0).toUpperCase() + said.slice(1);
};

/** What the season's own line promises beyond its After: a picked Release stands under Downloads, and Not wanted is the After. */
function seasonPromise(group: TitleSeason, edit: SeasonEdit, looks: SaveLooks | null, locked: boolean): string | undefined {
  return edit.release || (edit.wanted === false && !edit.delete && group.parts_available === 0) ? undefined : seasonNote(group, edit, true, looks, locked);
}

/** Each edited setting as it is and as Save leaves it, a season with what its line promises; the plan's Title may bring Tags of a new match, `aim` is the size a Profile aims for here. */
export function settingsOf(got: Got, edits: TitleEdits, { title: saved, looks }: { title: Pick<Title, "tags">; looks: SaveLooks | null }, aim: (profileId: string) => string | undefined = () => undefined): SettingChange[] {
  const { title } = got;
  const rows: SettingChange[] = [];
  const row = (name: string, now: string, after: string) => void rows.push({ name, now, after });
  const profileSaid = (id: string | null) => {
    const near = id && aim(id);
    return near ? `${id}, near ${near}` : id || NOT_SET;
  };
  if (edits.match) row("Match", nameAndYear(title.name, title.year), nameAndYear(edits.match.name, edits.match.year));
  if (edits.profile !== undefined) row("Profile", profileSaid(title.profile_id), profileSaid(edits.profile));
  if (edits.wanted !== undefined) row("Wanted", onOff(!edits.wanted), onOff(edits.wanted));
  const added = saved.tags.filter((tag) => !hasTag(title.tags, tag)).sort();
  const removed = title.tags.filter((tag) => !hasTag(saved.tags, tag)).sort();
  if (added.length + removed.length > 0) row("Tags", removed.length > 0 ? tagsSaid(removed, []) : tagsSaid([], added), tagsSaid(added, removed));
  if (edits.move) row("Media path", edits.move.from, edits.move.to);
  for (const group of [...got.seasons].sort((a, b) => (b.season ?? 0) - (a.season ?? 0))) {
    const edit = group.season === null ? undefined : edits.seasons?.[group.season];
    if (group.season === null || !edit) continue;
    const wanted = seasonWanted(got, edits, group.season);
    if (edit.wanted === undefined && !edit.delete && wanted === group.wanted) continue;
    const held = (have: number) => `${have} of ${group.parts_out_all || group.parts_total}`;
    const of = (wanted: boolean, have: number) => `${wanted ? "Wanted" : "Not wanted"}, ${held(have)}`;
    const partly = partlyWanted(group);
    row(seasonLabel(group.season), partly ? `${partly}, ${held(group.parts_available)}` : of(group.wanted, group.parts_available), dotJoined([of(wanted, edit.delete ? 0 : group.parts_available), seasonPromise(group, edit, looks, edits.locked ?? title.locked)]));
  }
  if (edits.newEpisodes !== undefined) row("New episodes", onOff(!edits.newEpisodes), onOff(edits.newEpisodes));
  if (edits.locked !== undefined) row("Locked", onOff(!edits.locked), onOff(edits.locked));
  return rows;
}
