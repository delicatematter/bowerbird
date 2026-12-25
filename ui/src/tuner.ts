// Settings > Tuner: what is tried, held in memory until Apply. The engine ranks; nothing here scores or orders.
import { same } from "./draft.ts";
import { at } from "./tree.ts";
import { A_NUMBER, percentValue, rateBytes, REQUIRED } from "./words.ts";
import type { Change, Item, Level, Profile, ProfileListOutput, ReleaseRankInput, SaveFieldError, TrackerPoints } from "./types";

export const TUNER_PATH = "/settings/tuner";

/** The Settings sections the page edits, by key. */
export type Engine = { languages: unknown };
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
  /** Each Profile's new name, by the one it is saved or was added under. */
  names: Record<string, string>;
  /** The Profile a new Want starts with. */
  default: string;
};

/** What is saved, as a Draft, and each Tracker and Profile as its file holds it: an edit is sent with the item it was made on (`was`). */
export type Saved = { draft: Draft; trackerItems: Record<string, unknown>; profileItems: Record<string, unknown> };

type Points = { film_points?: number; show_points?: number };

export function savedOf(engine: Engine, { wait_for_better: wait, ...scoring }: SavedScoring, trackers: Item[], profiles: ProfileListOutput, profileItems: Item[]): Saved {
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
    names: {},
    default: profiles.new_want_profile_id,
  };
  return {
    draft,
    trackerItems: Object.fromEntries(trackers.map(({ id, item }) => [id, item])),
    profileItems: Object.fromEntries(profileItems.map(({ id, item }) => [id, item])),
  };
}

/** A Profile's name as the page has it. */
export const nameOf = (id: string, draft: Draft) => draft.names[id] ?? id;

/** Names a Profile in the draft; its saved name typed back is no edit. */
export function rename(draft: Draft, id: string, name: string) {
  if (name === id) delete draft.names[id];
  else draft.names[id] = name;
}

/** Edits made while a save of `names` ran, under the names it gave. */
export function namesSaved(edited: { draft: Draft; saved: Saved }, names: Draft["names"]) {
  const idOf = (id: string) => names[id] ?? id;
  const move = <T,>(items: Record<string, T>) => Object.fromEntries(Object.entries(items).map(([id, item]) => [idOf(id), item]));
  const moved = (draft: Draft): Draft => ({
    ...draft,
    profiles: move(draft.profiles),
    names: move(Object.fromEntries(Object.entries(draft.names).filter(([id, name]) => name !== names[id]))),
    default: idOf(draft.default),
  });
  return { draft: moved(edited.draft), saved: { ...edited.saved, draft: moved(edited.saved.draft), profileItems: move(edited.saved.profileItems) } };
}

/** A save's refusal under the id the draft has its Profile by. */
export function drafted(error: SaveFieldError, draft: Draft): SaveFieldError {
  const id = error.kind === "profile" && Object.keys(draft.names).find((one) => draft.names[one] === error.id);
  return id ? { ...error, id } : error;
}

/** `profile`'s edits on the item as its file holds it: `profile_list` fills in the defaults, which the file leaves out. */
function profileOnto(stored: unknown, profile: Profile, was: Profile | null | undefined): Record<string, unknown> {
  const item = { ...(stored as Record<string, unknown>) };
  for (const key of new Set([...Object.keys(profile), ...Object.keys(was ?? {})])) {
    const value = at(profile, key);
    if (same(value, at(was, key))) continue;
    if (value === undefined) delete item[key];
    else item[key] = value;
  }
  return item;
}

/** `saved` is what the edits began on, not what is saved now: another tab's change is no edit of this one. */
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
    const was = saved.trackerItems[id];
    const item = structuredClone(was ?? {}) as Record<string, unknown>;
    for (const key of ["film_points", "show_points"] as const) {
      if (numbers[key] === 0) delete item[key];
      else item[key] = numbers[key];
    }
    config.push({ kind: "tracker", id, item, was });
  }
  for (const [id, profile] of Object.entries(draft.profiles)) {
    const was = saved.draft.profiles[id];
    // One whose file does not load is in the draft only once it is removed.
    const name = profile ? nameOf(id, draft) : id;
    if (was !== undefined && same(profile, was) && name === id) continue;
    const stored = saved.profileItems[id];
    config.push({ kind: "profile", id: name, item: profile && profileOnto(stored, profile, was), was: stored, ...(was && name !== id && { renamed_from: id }) });
  }
  return { values, config };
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

/** Where a save's refusal shows: a setting's key as is, a Config item's field under its kind and id. */
export const refusalKey = (error: SaveFieldError) => (error.kind ? `${error.kind}/${error.id}/${error.field}` : error.field);

/** A refusal no field shows, led by what it is about: `tracker.alpha.url: required`. */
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
  if (kind === "profile") return field === "" ? [draft.profiles[id ?? ""], draft.names[id ?? ""]] : at(draft.profiles[id ?? ""], field);
  if (field === "scoring.wait_for_better") return draft.wait;
  return kind == null ? at({ scoring: draft.scoring, engine: draft.engine }, field) : undefined;
}

/** What a Profile's head offers: one in use says why it stays. */
export function removalOf(id: string, draft: Draft, saved: Saved, refused: string[]): "nothing" | "remove" | { why: string[] } {
  if (draft.profiles[id] === null) return "nothing";
  const isDefault = draft.default === id || saved.draft.default === id;
  const why = [...(isDefault ? ["the default Profile"] : []), ...refused];
  return why.length > 0 ? { why } : "remove";
}

/** A name, made a valid one as it is typed (`typedName`), is refused when empty or another Profile's, saved or typed, one whose file does not load too. `own` is the Profile it is for; a new one has none. */
export function nameRefusal(name: string, draft: Draft, saved: Saved, own?: string): string | undefined {
  if (name === "") return REQUIRED;
  if (name === own) return undefined;
  const typed = Object.keys(draft.names).some((id) => id !== own && draft.profiles[id] && draft.names[id] === name);
  return typed || name in draft.profiles || name in saved.profileItems ? "Taken" : undefined;
}

/** A signed number as the page writes it: +200, -1000, 0. */
export const signed = (n: number) => (n > 0 ? `+${n}` : `${n}`);
