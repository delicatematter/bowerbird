// Settings > Tuner (#2658): what is tried, held in memory until Apply. The engine ranks; nothing here scores or orders.
import type { Change, Item, Point, Profile, ProfileListOutput, ReleaseRankInput, SaveFieldError, TrackerPoints } from "./types";

export const TUNER_PATH = "/settings/tuner";

type Numbered = Exclude<Point, "tracker">;

/** The rows of `engine.points`, in the page's order. */
export const POINTS: [Numbered, string][] = [
  ["full_season", "Full season"],
  ["upscaled", "Upscaled"],
  ["multilanguage", "Multilanguage"],
  ["recorded_from_tv", "Recorded from TV"],
  ["hdr", "HDR"],
  ["dolby_vision", "Dolby Vision"],
  ["hdr10_plus", "HDR10+"],
  ["dolby_vision_alone", "Dolby Vision, no HDR10 base"],
  ["on_target", "On target"],
];

export type Engine = { points: Record<string, number>; min_increase: Record<string, number>; languages: unknown; upgrade_language_when_done: unknown };

/** A Kind as a column head: `film` reads Films. */
export const kindsWord = (kind: string) => `${kind.charAt(0).toUpperCase()}${kind.slice(1)}s`;

/** Everything the page edits. A Profile set to null is removed on Apply. */
export type Draft = {
  engine: Engine;
  trackers: Record<string, Required<TrackerPoints>>;
  profiles: Record<string, Profile | null>;
  default: string;
};

/** What is saved, as a Draft. Apply sends a Tracker's item back whole; `builtins` are Profiles with no Config item. */
export type Saved = { draft: Draft; trackerItems: Record<string, unknown>; builtins: Set<string> };

type Searching = { searching?: { film_points?: number; show_points?: number } };

export function savedOf(engine: Engine, trackers: Item[], profiles: ProfileListOutput): Saved {
  const draft: Draft = {
    engine,
    trackers: Object.fromEntries(
      trackers.map(({ id, item }) => {
        const searching = (item as Searching | undefined)?.searching;
        return [id, { film_points: searching?.film_points ?? 0, show_points: searching?.show_points ?? 0 }];
      }),
    ),
    profiles: Object.fromEntries(profiles.profiles.map((profile) => [profile.id, profile.item])),
    default: profiles.new_want_profile_id,
  };
  const builtins = new Set(profiles.profiles.filter((profile) => profile.origin === "builtin").map((profile) => profile.id));
  return { draft, trackerItems: Object.fromEntries(trackers.map(({ id, item }) => [id, item])), builtins };
}

export const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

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
    if (same(profile, saved.draft.profiles[id] ?? null)) continue;
    config.push({ kind: "profile", id, item: profile && withoutBuiltinWords(profile, saved.draft.profiles[id], saved.builtins.has(id)) });
  }
  const defaultTo = draft.default === saved.draft.default ? undefined : draft.default;
  return { values, config, defaultTo };
}

/** A built-in's description tells of its own Levels, so a save over it starts without one unless it was edited (rules.md). */
function withoutBuiltinWords(profile: Profile, was: Profile | null | undefined, builtin: boolean): Profile {
  if (!builtin || profile.description !== was?.description) return profile;
  const { description: _, ...rest } = profile;
  return rest;
}

export const changeCount = (draft: Draft, saved: Saved) => {
  const { values, config, defaultTo } = changesOf(draft, saved);
  return Object.keys(values).length + config.length + (defaultTo ? 1 : 0);
};

/** What `release_rank` tries: the draft's numbers, and each Profile it changed. */
export function rankInput(titleId: string, draft: Draft, saved: Saved): ReleaseRankInput {
  const profiles = Object.fromEntries(
    Object.entries(draft.profiles).filter(([id, profile]) => profile && !same(profile, saved.draft.profiles[id])),
  );
  return { title_id: titleId, engine: draft.engine, trackers: draft.trackers, profiles };
}

/** Where a save's refusal shows: an `engine` key as is, a Config item's field under its kind and id. */
export const refusalKey = (error: SaveFieldError) => (error.kind ? `${error.kind}/${error.id}/${error.field}` : error.field);

/** A new Profile's id, made a valid one as it is typed (`typedName`), is refused only for one already here. */
export const idRefusal = (id: string, draft: Draft) => (draft.profiles[id] ? "Taken" : undefined);

/** A signed number as the page writes it: +200, -1000, 0. */
export const signed = (n: number) => (n > 0 ? `+${n}` : `${n}`);
