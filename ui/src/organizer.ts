// The Organizer's rules (#2660, #2758): marks, the plan Apply sends and the footer's sums. Marks live in the Library
// page until Apply, which hands the whole plan to `task_add`.
import type { ListedTitle, MediaPathId, ProfileId, AddedChange, TitleId } from "./types";
import { countOf } from "./words";

/** What a row is marked for; an empty mark is no mark. `locked` is the Locked the row is to have. */
export type Mark = { profile?: ProfileId; mediaPath?: MediaPathId; locked?: boolean; remove?: true };
export type Marks = Record<TitleId, Mark>;

const empty = (mark: Mark) => !mark.profile && !mark.mediaPath && mark.locked === undefined && !mark.remove;

function put(marks: Marks, id: TitleId, mark: Mark): Marks {
  const next = { ...marks };
  if (empty(mark)) delete next[id];
  else next[id] = mark;
  return next;
}

/**
 * A click on a Profile or Media path column for `rows`: marks each for `value`, or clears it where it is already
 * marked so on every row, or where it is the row's own.
 */
export function marked(marks: Marks, rows: ListedTitle[], field: "profile" | "mediaPath", value: string): Marks {
  const all = rows.every((row) => marks[row.title.id]?.[field] === value);
  let next = marks;
  for (const row of rows) {
    const mark = { ...marks[row.title.id] };
    if (all || value === current(row, field)) delete mark[field];
    else mark[field] = value;
    next = put(next, row.title.id, mark);
  }
  return next;
}

/** Remove for `rows`: marks them all unless every one already is, which clears it. */
export function removeMarked(marks: Marks, rows: ListedTitle[]): Marks {
  const on = rows.some((row) => !marks[row.title.id]?.remove);
  let next = marks;
  for (const row of rows) {
    const mark: Mark = { ...marks[row.title.id] };
    if (on) mark.remove = true;
    else delete mark.remove;
    next = put(next, row.title.id, mark);
  }
  return next;
}

/** Whether the row is Locked after Apply. */
export const lockedAfter = (row: ListedTitle, marks: Marks) => marks[row.title.id]?.locked ?? row.title.locked;

/** A click on the Locked circle of `clicked` for `rows`: each is to be the opposite of what `clicked` shows. */
export function lockMarked(marks: Marks, rows: ListedTitle[], clicked: ListedTitle): Marks {
  const to = !lockedAfter(clicked, marks);
  let next = marks;
  for (const row of rows) {
    const mark: Mark = { ...marks[row.title.id] };
    if (to === row.title.locked) delete mark.locked;
    else mark.locked = to;
    next = put(next, row.title.id, mark);
  }
  return next;
}

const current = (row: ListedTitle, field: "profile" | "mediaPath") => (field === "profile" ? row.title.profile_id : row.media_path_id);

/** Drops the marks of Titles no longer listed, and each part a Title already has. */
export function tidied(marks: Marks, byId: Map<TitleId, ListedTitle>): Marks {
  let next = marks;
  for (const [id, mark] of Object.entries(marks)) {
    const row = byId.get(id);
    const kept: Mark = row ? { ...mark } : {};
    if (row && kept.profile === row.title.profile_id) delete kept.profile;
    if (row && kept.mediaPath === row.media_path_id) delete kept.mediaPath;
    if (row && kept.locked === row.title.locked) delete kept.locked;
    if (!row || kept.profile !== mark.profile || kept.mediaPath !== mark.mediaPath || kept.locked !== mark.locked) next = put(next, id, kept);
  }
  return next;
}

/** The marks left once `task_add` answered `items` for `changes`: only the refused ones stay. */
export function queued(marks: Marks, changes: AddedChange[], items: { refused: string | null }[]): Marks {
  let next = marks;
  changes.forEach((change, i) => {
    if (items[i]?.refused != null) return;
    const mark: Mark = { ...next[change.title_id] };
    if (change.kind === "title.set_profile") delete mark.profile;
    else if (change.kind === "title.set_locked") delete mark.locked;
    else if (change.kind === "file.move") delete mark.mediaPath;
    else delete mark.remove;
    next = put(next, change.title_id, change.kind === "title.remove" ? {} : mark);
  });
  return next;
}

/** What Apply would do, each group in the list's order. A removal makes the row's other marks moot. */
export type Plan = {
  profiles: { row: ListedTitle; to: ProfileId }[];
  locks: { row: ListedTitle; to: boolean }[];
  moves: { row: ListedTitle; to: MediaPathId }[];
  removals: ListedTitle[];
};

export function planOf(marks: Marks, rows: ListedTitle[]): Plan {
  const plan: Plan = { profiles: [], locks: [], moves: [], removals: [] };
  for (const row of rows) {
    const mark = marks[row.title.id];
    if (!mark) continue;
    if (mark.remove) {
      plan.removals.push(row);
      continue;
    }
    if (mark.profile && mark.profile !== row.title.profile_id) plan.profiles.push({ row, to: mark.profile });
    if (mark.locked !== undefined && mark.locked !== row.title.locked) plan.locks.push({ row, to: mark.locked });
    if (mark.mediaPath && mark.mediaPath !== row.media_path_id) plan.moves.push({ row, to: mark.mediaPath });
  }
  return plan;
}

/** The plan as one `task_add` list: Profiles, Locked, moves, then removals. */
export function changesOf(plan: Plan): AddedChange[] {
  return [
    ...plan.profiles.map(({ row, to }): AddedChange => ({ kind: "title.set_profile", title_id: row.title.id, profile_id: to })),
    ...plan.locks.map(({ row, to }): AddedChange => ({ kind: "title.set_locked", title_id: row.title.id, locked: to })),
    ...plan.moves.map(({ row, to }): AddedChange => ({ kind: "file.move", title_id: row.title.id, media_path_id: to })),
    ...plan.removals.map((row): AddedChange => ({ kind: "title.remove", title_id: row.title.id })),
  ];
}

/** Apply's words: `3 Profiles · 1 lock · 2 moves · 1 removal`, counts only so the toolbar line never cuts; empty with nothing marked. */
export function applyWords(plan: Plan): string {
  const locks = plan.locks.filter(({ to }) => to).length;
  const unlocks = plan.locks.length - locks;
  return [
    plan.profiles.length > 0 && countOf(plan.profiles.length, "Profile"),
    locks > 0 && countOf(locks, "lock"),
    unlocks > 0 && countOf(unlocks, "unlock"),
    plan.moves.length > 0 && countOf(plan.moves.length, "move"),
    plan.removals.length > 0 && countOf(plan.removals.length, "removal"),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** How far its size per hour is from its Level's target, in percent; undefined without both. */
export function offTarget(row: ListedTitle): number | undefined {
  if (row.per_hour == null || !row.target) return undefined;
  return Math.round(((row.per_hour - row.target) / row.target) * 100);
}

/** Over, under or on its target, `tolerance` percent either way counting as on. */
export function targetSide(row: ListedTitle, tolerance: number): "over" | "under" | "on" | undefined {
  const off = offTarget(row);
  if (off === undefined) return undefined;
  return off > tolerance ? "over" : off < -tolerance ? "under" : "on";
}

// ---- The footer

/** A figure now and after Apply. */
export type Pair = { now: number; after: number };

/**
 * What the marks change: per Profile whose count of Titles changes, the count now and after; per Media path whose
 * bytes change, the bytes now and after. A removal frees its bytes only while `deleting`; otherwise its files stay.
 */
export type Footer = { profiles: { id: ProfileId; titles: Pair }[]; used: { id: MediaPathId; bytes: Pair }[] };

export function footerOf(rows: ListedTitle[], marks: Marks, profiles: ProfileId[], mediaPaths: MediaPathId[], deleting: boolean): Footer {
  const pair = (): Pair => ({ now: 0, after: 0 });
  const titles = new Map(profiles.map((id) => [id, pair()]));
  const bytes = new Map(mediaPaths.map((id) => [id, pair()]));
  for (const row of rows) {
    const mark = marks[row.title.id] ?? {};
    const was = row.title.profile_id;
    const held = bytes.get(row.media_path_id ?? "");
    if (held) held.now += row.bytes;
    const count = titles.get(was ?? "");
    if (count) count.now += 1;
    if (mark.remove) {
      if (!deleting && held) held.after += row.bytes;
      continue;
    }
    const after = titles.get(mark.profile ?? was ?? "");
    if (after) after.after += 1;
    const moved = bytes.get(mark.mediaPath ?? row.media_path_id ?? "");
    if (moved) moved.after += row.bytes;
  }
  const changed = <T extends { now: number; after: number }>(sums: Map<string, T>) => [...sums].filter(([, sum]) => sum.now !== sum.after);
  return {
    profiles: changed(titles).map(([id, pair]) => ({ id, titles: pair })),
    used: changed(bytes).map(([id, pair]) => ({ id, bytes: pair })),
  };
}
