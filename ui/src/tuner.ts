// Settings > Tuner (#2658): what is tried, held in memory until Apply. The engine ranks; nothing here scores or orders.
import { same } from "./draft.ts";
import { at } from "./tree.ts";
import { A_NUMBER, percentValue, rateBytes, REQUIRED } from "./words.ts";
import type { Change, Item, ItemOrigin, Level, Profile, ProfileListOutput, RankedRelease, ReleaseRankInput, SaveFieldError, TrackerPoints } from "./types";

export const TUNER_PATH = "/settings/tuner";

/** The Settings sections the page edits, by key. */
export type Engine = { languages: unknown; upgrade_language_when_done: unknown };
export type Scoring = Record<string, number>;
/** The `scoring` section as saved: its points, and how long a Feed's Release waits. */
export type SavedScoring = { wait_for_better?: unknown };

/** Everything the page edits. A Profile set to null is removed on Apply. */
export type Draft = {
  engine: Engine;
  scoring: Scoring;
  /** `scoring.wait_for_better`, which adds no points. */
  wait: unknown;
  trackers: Record<string, Required<TrackerPoints>>;
  profiles: Record<string, Profile | null>;
  /** The Profile a new Want starts with. */
  default: string;
};

/** What is saved, as a Draft. Apply sends a Tracker's item back whole. */
export type Saved = { draft: Draft; trackerItems: Record<string, unknown>; origins: Record<string, ItemOrigin>; library: Item | undefined };

/** The Library's one key that names a Profile. */
type NamesAProfile = { profile_for_files_found_on_disk?: string };

type Points = { film_points?: number; show_points?: number };

export function savedOf(engine: Engine, { wait_for_better: wait, ...scoring }: SavedScoring, trackers: Item[], profiles: ProfileListOutput, library: Item | undefined): Saved {
  const draft: Draft = {
    engine,
    scoring: scoring as Scoring,
    wait,
    trackers: Object.fromEntries(
      trackers.map(({ id, item }) => {
        const points = item as Points | undefined;
        return [id, { film_points: points?.film_points ?? 0, show_points: points?.show_points ?? 0 }];
      }),
    ),
    profiles: Object.fromEntries(profiles.profiles.map((profile) => [profile.id, profile.item])),
    default: profiles.new_want_profile_id,
  };
  return {
    draft,
    trackerItems: Object.fromEntries(trackers.map(({ id, item }) => [id, item])),
    origins: Object.fromEntries(profiles.profiles.map((profile) => [profile.id, profile.origin])),
    library,
  };
}

/** The save that renames a Profile, as it is saved: its unsaved edits stay on the page. The Library names a Profile too. */
export function renameChanges(from: string, to: string, saved: Saved): Change[] {
  const changes: Change[] = [{ kind: "profile", id: to, item: saved.draft.profiles[from], renamed_from: from }];
  const library = saved.library?.item as NamesAProfile | undefined;
  if (saved.library && library?.profile_for_files_found_on_disk === from) {
    changes.push({ kind: "library", id: saved.library.id, item: { ...library, profile_for_files_found_on_disk: to }, was: library });
  }
  return changes;
}

/** The draft with its unsaved edits of `from` under `to`. */
export function renamed(draft: Draft, from: string, to: string): Draft {
  const { [from]: profile, ...rest } = draft.profiles;
  return { ...draft, profiles: { ...rest, [to]: profile }, default: draft.default === from ? to : draft.default };
}

export function changesOf(draft: Draft, saved: Saved) {
  const edited = (section: "engine" | "scoring") => {
    const [now, was] = [draft[section] as Record<string, unknown>, saved.draft[section] as Record<string, unknown>];
    return Object.keys(now)
      .filter((key) => !same(now[key], was[key]))
      .map((key) => [`${section}.${key}`, now[key]]);
  };
  const values = Object.fromEntries([...edited("engine"), ...edited("scoring")]);
  if (!same(draft.wait, saved.draft.wait)) values["scoring.wait_for_better"] = draft.wait;
  const config: Change[] = [];
  for (const [id, numbers] of Object.entries(draft.trackers)) {
    if (same(numbers, saved.draft.trackers[id])) continue;
    const item = structuredClone(saved.trackerItems[id] ?? {}) as Record<string, unknown>;
    for (const key of ["film_points", "show_points"] as const) {
      if (numbers[key] === 0) delete item[key];
      else item[key] = numbers[key];
    }
    config.push({ kind: "tracker", id, item });
  }
  for (const [id, profile] of Object.entries(draft.profiles)) {
    const was = saved.draft.profiles[id];
    if (same(profile, was ?? null)) continue;
    config.push({ kind: "profile", id, item: profile && withoutBuiltinWords(profile, was, saved.origins[id] === "builtin") });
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
  return Object.keys(values).length + config.length + (draft.default === saved.draft.default ? 0 : 1);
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
  return { title_id: titleId, engine: draft.engine, scoring: draft.scoring, trackers: draft.trackers, profiles };
}

/** How many Releases an open Title lists. */
export const TOP = 10;

/** The best-scored Releases, highest first, by the engine's scores. The held and the recommended ones always have a row. */
export function topReleases(releases: RankedRelease[]): RankedRelease[] {
  const marked = (one: RankedRelease) => one.held || one.best;
  let room = TOP - releases.filter(marked).length;
  // Stable: a tie keeps the engine's order.
  return [...releases].sort((a, b) => b.score.total - a.score.total).filter((one) => marked(one) || room-- > 0);
}

/** Where a save's refusal shows: a setting's key as is, a Config item's field under its kind and id. */
export const refusalKey = (error: SaveFieldError) => (error.kind ? `${error.kind}/${error.id}/${error.field}` : error.field);

/** A refusal no field shows, led by what it is about: `tracker.one.url: required`. */
export const refusalLine = (error: SaveFieldError) => `\`${[error.kind, error.id, error.field].filter(Boolean).join(".")}\` ${error.message}`;

/** The draft's Profiles with no Level, and sizes that are no number or out of order, by refusal key: `Profile::validate`'s rules and words, before the server is asked. */
export function levelRefusals(draft: Draft): Record<string, string> {
  const over = (low: string | null | undefined, high: string | null | undefined) => {
    const [least, most] = [low, high].map((rate) => (rate == null ? null : rateBytes(rate)));
    return least !== null && most !== null && least > most;
  };
  const refused: Record<string, string> = {};
  for (const [id, profile] of Object.entries(draft.profiles)) {
    if (profile?.tolerance != null && percentValue(profile.tolerance) === null) refused[`profile/${id}/tolerance`] = A_NUMBER;
    if (profile?.levels.length === 0) refused[`profile/${id}/levels`] = "at least one Level";
    profile?.levels.forEach(({ min, target, max }, index) => {
      const at = `profile/${id}/levels.${index}`;
      for (const [end, rate] of Object.entries({ min, target, max })) if (rate != null && rateBytes(rate) === null) refused[`${at}.${end}`] = A_NUMBER;
      if (over(min, max)) refused[`${at}.min`] = "over the largest";
      else if (over(min, target)) refused[`${at}.target`] = "under the smallest";
      else if (over(target, max)) refused[`${at}.target`] = "over the largest";
    });
  }
  return refused;
}

/** What the draft holds where a refusal points; the same for one no field here shows. */
export function refusedValue(draft: Draft, { kind, id, field }: SaveFieldError): unknown {
  if (kind === "tracker") return at(draft.trackers[id ?? ""], field);
  if (kind === "profile") return at(draft.profiles[id ?? ""], field);
  if (field === "scoring.wait_for_better") return draft.wait;
  return kind == null ? at({ scoring: draft.scoring, engine: draft.engine }, field) : undefined;
}

/** What a Profile's head offers: a built-in has nothing to remove, a saved one over it is reset, and one in use says why it stays. */
export function removalOf(id: string, draft: Draft, saved: Saved, refused: string[]): "nothing" | "reset" | "remove" | { why: string[] } {
  const origin = saved.origins[id];
  if (draft.profiles[id] === null || origin === "builtin") return "nothing";
  if (origin === "replaces_builtin") return "reset";
  const isDefault = draft.default === id || saved.draft.default === id;
  const why = [...(isDefault ? ["the default Profile"] : []), ...refused];
  return why.length > 0 ? { why } : "remove";
}

/** A name, made a valid one as it is typed (`typedName`), is refused when empty or a Profile's already here. */
export function nameRefusal(name: string, draft: Draft): string | undefined {
  if (name === "") return REQUIRED;
  return name in draft.profiles ? "Taken" : undefined;
}

/** A signed number as the page writes it: +200, -1000, 0. */
export const signed = (n: number) => (n > 0 ? `+${n}` : `${n}`);
