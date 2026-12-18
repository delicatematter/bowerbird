// The Organizer's rules (#2660): marks, the plan Apply sends, filters, sorts and the footer's sums. Marks live in the
// browser until Apply, which hands the whole plan to `task_add`.
import type { ListedTitle, MediaPathId, ProfileId, Resolution, TaskChange, TitleId } from "./types";
import { countOf, sizeLabel } from "./words";

/** What a row is marked for; an empty mark is no mark. */
export type Mark = { profile?: ProfileId; mediaPath?: MediaPathId; remove?: true };
export type Marks = Record<TitleId, Mark>;

export const MARKS_KEY = "bowerbird.organizer";

/** The marks kept in this browser; a broken copy reads as none. */
export function keptMarks(): Marks {
  try {
    const kept = JSON.parse(localStorage.getItem(MARKS_KEY) ?? "{}") as unknown;
    return kept && typeof kept === "object" && !Array.isArray(kept) ? (kept as Marks) : {};
  } catch {
    return {};
  }
}

export function keepMarks(marks: Marks) {
  if (Object.keys(marks).length === 0) localStorage.removeItem(MARKS_KEY);
  else localStorage.setItem(MARKS_KEY, JSON.stringify(marks));
}

const empty = (mark: Mark) => !mark.profile && !mark.mediaPath && !mark.remove;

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

export function unmarked(marks: Marks, ids: Iterable<TitleId>): Marks {
  const next = { ...marks };
  for (const id of ids) delete next[id];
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
    if (!row || kept.profile !== mark.profile || kept.mediaPath !== mark.mediaPath) next = put(next, id, kept);
  }
  return next;
}

/** The marks left once `task_add` answered `items` for `changes`: only the refused ones stay. */
export function queued(marks: Marks, changes: TaskChange[], items: { refused: string | null }[]): Marks {
  let next = marks;
  changes.forEach((change, i) => {
    if (items[i]?.refused != null) return;
    const mark: Mark = { ...next[change.title_id] };
    if (change.kind === "profile") delete mark.profile;
    else if (change.kind === "move") delete mark.mediaPath;
    else delete mark.remove;
    next = put(next, change.title_id, change.kind === "remove" ? {} : mark);
  });
  return next;
}

/** What Apply would do, each group in the list's order. A removal makes the row's other marks moot. */
export type Plan = {
  profiles: { row: ListedTitle; to: ProfileId }[];
  moves: { row: ListedTitle; to: MediaPathId }[];
  removals: ListedTitle[];
};

export function planOf(marks: Marks, rows: ListedTitle[]): Plan {
  const plan: Plan = { profiles: [], moves: [], removals: [] };
  for (const row of rows) {
    const mark = marks[row.title.id];
    if (!mark) continue;
    if (mark.remove) {
      plan.removals.push(row);
      continue;
    }
    if (mark.profile && mark.profile !== row.title.profile_id) plan.profiles.push({ row, to: mark.profile });
    if (mark.mediaPath && mark.mediaPath !== row.media_path_id) plan.moves.push({ row, to: mark.mediaPath });
  }
  return plan;
}

/** The plan as one `task_add` list: Profiles, then moves, then removals. */
export function changesOf(plan: Plan): TaskChange[] {
  return [
    ...plan.profiles.map(({ row, to }): TaskChange => ({ kind: "profile", title_id: row.title.id, profile_id: to })),
    ...plan.moves.map(({ row, to }): TaskChange => ({ kind: "move", title_id: row.title.id, media_path_id: to })),
    ...plan.removals.map((row): TaskChange => ({ kind: "remove", title_id: row.title.id })),
  ];
}

const bytesOf = (rows: ListedTitle[]) => rows.reduce((sum, row) => sum + row.bytes, 0);

/** Apply's words: `3 Profiles · 2 moves 14.2GB · 1 removal 8.1GB`; empty with nothing marked. */
export function applyWords(plan: Plan): string {
  const moved = plan.moves.map(({ row }) => row);
  return [
    plan.profiles.length > 0 && countOf(plan.profiles.length, "Profile"),
    plan.moves.length > 0 && `${countOf(plan.moves.length, "move")} ${sizeLabel(bytesOf(moved))}`,
    plan.removals.length > 0 && `${countOf(plan.removals.length, "removal")} ${sizeLabel(bytesOf(plan.removals))}`,
  ]
    .filter(Boolean)
    .join(" · ");
}

// ---- Filters and sorts

export type Filter = { name: string; kind: string; profile: string; mediaPath: string; target: string; state: string };

export const NO_FILTER: Filter = { name: "", kind: "", profile: "", mediaPath: "", target: "", state: "" };

/** Each select's choices after its All: value and label. */
export const CHOICES = {
  kind: [["film", "Films"], ["show", "Shows"]],
  target: [["over", "Over target"], ["under", "Under target"], ["on", "On target"]],
  state: [["marked", "Marked"], ["unmarked", "Unmarked"]],
} as const satisfies Record<string, readonly (readonly [string, string])[]>;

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

export function passes(row: ListedTitle, filter: Filter, marks: Marks, tolerance: (profile: ProfileId | null) => number): boolean {
  const { title } = row;
  const f = filter;
  if (f.name && !title.name.toLowerCase().includes(f.name.trim().toLowerCase())) return false;
  if (f.kind && title.kind !== f.kind) return false;
  if (f.profile && (title.profile_id ?? "") !== f.profile) return false;
  if (f.mediaPath && row.media_path_id !== f.mediaPath) return false;
  if (f.target && targetSide(row, tolerance(title.profile_id)) !== f.target) return false;
  if (f.state === "marked" && !marks[title.id]) return false;
  if (f.state === "unmarked" && marks[title.id]) return false;
  return true;
}

/** The column heads that sort. */
export type Sort = "name" | "resolution" | "size" | "target";

const RESOLUTION_ORDER: Resolution[] = ["480p", "576p", "720p", "1080p", "2160p"];
const NAMES = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

const sortKey: Record<Exclude<Sort, "name">, (row: ListedTitle) => number> = {
  size: (row) => row.bytes,
  resolution: (row) => (row.held ? RESOLUTION_ORDER.indexOf(row.resolution ?? "480p") + (row.resolution ? 1 : 0) : -2),
  target: (row) => offTarget(row) ?? -Infinity,
};

/** `rows` in order, ties by name; `up` is ascending. */
export function sorted(rows: ListedTitle[], sort: Sort, up: boolean): ListedTitle[] {
  const way = up ? 1 : -1;
  const byName = (a: ListedTitle, b: ListedTitle) => NAMES.compare(a.title.name, b.title.name);
  if (sort === "name") return [...rows].sort((a, b) => byName(a, b) * way);
  const key = sortKey[sort];
  return [...rows].sort((a, b) => (key(a) - key(b)) * way || byName(a, b));
}

// ---- The footer

/** A figure now and after Apply. */
export type Pair = { now: number; after: number };

/** Per Profile, the Titles and bytes held, now and after the marks. */
export type Footer = { id: ProfileId; titles: Pair; bytes: Pair }[];

export function footerOf(rows: ListedTitle[], marks: Marks, profiles: ProfileId[]): Footer {
  const pair = (): Pair => ({ now: 0, after: 0 });
  const byProfile = new Map(profiles.map((id) => [id, { titles: pair(), bytes: pair() }]));
  for (const row of rows) {
    const mark = marks[row.title.id] ?? {};
    const was = row.title.profile_id;
    const now = was == null ? undefined : byProfile.get(was);
    if (now) {
      now.titles.now += 1;
      now.bytes.now += row.bytes;
    }
    if (mark.remove) continue;
    const after = byProfile.get(mark.profile ?? was ?? "");
    if (after) {
      after.titles.after += 1;
      after.bytes.after += row.bytes;
    }
  }
  return profiles.map((id) => ({ id, ...(byProfile.get(id) ?? { titles: pair(), bytes: pair() }) }));
}
