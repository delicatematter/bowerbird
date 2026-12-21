// Settings > Tuner (#2658): what is tried, held in memory until Apply. The engine ranks; nothing here scores or orders.
import { same } from "./draft.ts";
import { POINT_WORDS, REQUIRED } from "./words.ts";
import type { Change, Item, ItemOrigin, Level, Point, Profile, ProfileListOutput, ReleaseRankInput, SaveFieldError, TrackerPoints } from "./types";

export const TUNER_PATH = "/settings/tuner";

type Numbered = Exclude<Point, "tracker">;

/** The rows of `engine.points`, in the page's order. */
const POINT_ROWS: Numbered[] = ["full_season", "upscaled", "less_preferred_language", "multilanguage", "recorded_from_tv", "hdr", "dolby_vision", "hdr10_plus", "dolby_vision_alone", "on_target"];
export const POINTS: [Numbered, string][] = POINT_ROWS.map((point) => [point, POINT_WORDS[point]]);

export type Engine = { points: Record<string, number>; min_increase: Record<string, number>; choose_after: unknown; languages: unknown; upgrade_language_when_done: unknown };

/** A Kind as a column head: `film` reads Films. */
export const kindsWord = (kind: string) => `${kind.charAt(0).toUpperCase()}${kind.slice(1)}s`;

/** Everything the page edits. A Profile set to null is removed on Apply; each keeps its saved id as its key while its name is edited. */
export type Draft = {
  engine: Engine;
  trackers: Record<string, Required<TrackerPoints>>;
  profiles: Record<string, Profile | null>;
  /** The edited names, by Profile. */
  names: Record<string, string>;
  /** The Profile a new Want starts with. */
  default: string;
};

/** What is saved, as a Draft. Apply sends a Tracker's item back whole. */
export type Saved = { draft: Draft; trackerItems: Record<string, unknown>; origins: Record<string, ItemOrigin>; library: Item | undefined };

/** The Library's one key that names a Profile. */
type NamesAProfile = { profile_for_files_found_on_disk?: string };

type Searching = { searching?: { film_points?: number; show_points?: number } };

export function savedOf(engine: Engine, trackers: Item[], profiles: ProfileListOutput, library: Item | undefined): Saved {
  const draft: Draft = {
    engine,
    trackers: Object.fromEntries(
      trackers.map(({ id, item }) => {
        const searching = (item as Searching | undefined)?.searching;
        return [id, { film_points: searching?.film_points ?? 0, show_points: searching?.show_points ?? 0 }];
      }),
    ),
    profiles: Object.fromEntries(profiles.profiles.map((profile) => [profile.id, profile.item])),
    names: {},
    default: profiles.new_want_profile_id,
  };
  return {
    draft,
    trackerItems: Object.fromEntries(trackers.map(({ id, item }) => [id, item])),
    origins: Object.fromEntries(profiles.profiles.map((profile) => [profile.id, profile.origin])),
    library,
  };
}

/** A Profile's name as the page shows it. */
export const nameOf = (id: string, draft: Draft) => draft.names[id] ?? id;

export function changesOf(draft: Draft, saved: Saved) {
  const values = Object.fromEntries(
    (Object.keys(draft.engine) as (keyof Engine)[])
      .filter((key) => !same(draft.engine[key], saved.draft.engine[key]))
      .map((key) => [`engine.${key}`, draft.engine[key]]),
  );
  const config: Change[] = [];
  for (const [id, numbers] of Object.entries(draft.trackers)) {
    if (same(numbers, saved.draft.trackers[id])) continue;
    const item = structuredClone(saved.trackerItems[id] ?? {}) as Searching & Record<string, unknown>;
    const searching: Record<string, unknown> = { ...item.searching };
    for (const key of ["film_points", "show_points"] as const) {
      if (numbers[key] === 0) delete searching[key];
      else searching[key] = numbers[key];
    }
    config.push({ kind: "tracker", id, item: { ...item, searching } });
  }
  for (const [id, profile] of Object.entries(draft.profiles)) {
    const was = saved.draft.profiles[id];
    const name = nameOf(id, draft);
    const renamed = profile && was && name !== id;
    if (!renamed && same(profile, was ?? null)) continue;
    const item = profile && withoutBuiltinWords(profile, was, saved.origins[id] === "builtin");
    config.push({ kind: "profile", id: profile ? name : id, item, ...(renamed && { renamed_from: id }) });
    const library = saved.library?.item as NamesAProfile | undefined;
    if (renamed && saved.library && library?.profile_for_files_found_on_disk === id) {
      config.push({ kind: "library", id: saved.library.id, item: { ...library, profile_for_files_found_on_disk: name } });
    }
  }
  return { values, config };
}

/** A built-in's description tells of its own Levels, so a save over it starts without one unless it was edited (rules.md). */
function withoutBuiltinWords(profile: Profile, was: Profile | null | undefined, builtin: boolean): Profile {
  if (!builtin || profile.description !== was?.description) return profile;
  const { description: _, ...rest } = profile;
  return rest;
}

export const changeCount = (draft: Draft, saved: Saved) => {
  const { values, config } = changesOf(draft, saved);
  // The Library's item follows a rename; nobody edited it here.
  return Object.keys(values).length + config.filter((change) => change.kind !== "library").length + (draft.default === saved.draft.default ? 0 : 1);
};

/** The Level at `index` one place up (-1) or down (1): the first one a Release fits is the one it counts as. */
export function moveLevel(levels: Level[], index: number, by: -1 | 1): Level[] {
  const next = [...levels];
  const [level] = next.splice(index, 1);
  next.splice(index + by, 0, level);
  return next;
}

/** What `release_rank` tries: the draft's numbers, and each Profile it changed. */
export function rankInput(titleId: string, draft: Draft, saved: Saved): ReleaseRankInput {
  const profiles = Object.fromEntries(
    Object.entries(draft.profiles).filter(([id, profile]) => profile && !same(profile, saved.draft.profiles[id])),
  );
  return { title_id: titleId, engine: draft.engine, trackers: draft.trackers, profiles };
}

/** Where a save's refusal shows: an `engine` key as is, a Config item's field under its kind and id. */
export const refusalKey = (error: SaveFieldError) => (error.kind ? `${error.kind}/${error.id}/${error.field}` : error.field);

/** A name, made a valid one as it is typed (`typedName`), is refused when empty or another Profile's, `id` being its own. */
export function nameRefusal(name: string, draft: Draft, id?: string): string | undefined {
  if (name === "") return REQUIRED;
  return Object.keys(draft.profiles).some((other) => other !== id && (other === name || nameOf(other, draft) === name)) ? "Taken" : undefined;
}

/** A signed number as the page writes it: +200, -1000, 0. */
export const signed = (n: number) => (n > 0 ? `+${n}` : `${n}`);
