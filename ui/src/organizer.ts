// The Organizer's rules (#2660): marks, the plan Apply sends, filters, sorts and the footer's sums. Marks live in the
// browser until Apply, which hands the whole plan to `task_add`.
import type { ListedTitle, MediaPathId, MediaPathStatus, ProfileId, Resolution, TaskChange, TitleId } from "./types";
import { countOf, sizeBytes, sizeLabel } from "./words";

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

export type Filter = {
  name: string;
  kind: string;
  profile: string;
  mediaPath: string;
  genre: string;
  year: string;
  rating: string;
  size: string;
  resolution: string;
  hdr: string;
  target: string;
  added: string;
  state: string;
};

export const NO_FILTER: Filter = {
  name: "",
  kind: "",
  profile: "",
  mediaPath: "",
  genre: "",
  year: "",
  rating: "",
  size: "",
  resolution: "",
  hdr: "",
  target: "",
  added: "",
  state: "",
};

const GB = 1e9;
const DAY = 86_400_000;

/** Each select's choices after its All: value and label. */
export const CHOICES = {
  kind: [["film", "Films"], ["show", "Shows"]],
  year: [["2020s", "2020s"], ["2010s", "2010s"], ["2000s", "2000s"], ["1990s", "1990s"], ["older", "Older"], ["none", "No year"]],
  rating: [["8", "8+"], ["7", "7–8"], ["6", "6–7"], ["0", "Under 6"], ["none", "No rating"]],
  size: [["1", "Under 5GB"], ["2", "5–20GB"], ["3", "20–60GB"], ["4", "Over 60GB"]],
  resolution: [["2160p", "2160p"], ["1080p", "1080p"], ["720p", "720p"], ["sd", "576p and lower"], ["unknown", "Unknown"]],
  hdr: [["hdr", "HDR"], ["sdr", "SDR"], ["unread", "Unread"]],
  target: [["over", "Over target"], ["under", "Under target"], ["on", "On target"]],
  added: [["7", "7 days"], ["30", "30 days"], ["365", "A year"], ["older", "Over a year"]],
  state: [["marked", "Marked"], ["unmarked", "Unmarked"]],
} as const satisfies Record<string, readonly (readonly [string, string])[]>;

const SIZES: [number, number][] = [
  [0, 0],
  [1, 5 * GB],
  [5 * GB, 20 * GB],
  [20 * GB, 60 * GB],
  [60 * GB, Infinity],
];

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

const SD: (Resolution | null)[] = ["576p", "480p"];

export function passes(row: ListedTitle, filter: Filter, marks: Marks, tolerance: (profile: ProfileId | null) => number, now: number): boolean {
  const { title } = row;
  const f = filter;
  if (f.name && !title.name.toLowerCase().includes(f.name.trim().toLowerCase())) return false;
  if (f.kind && title.kind !== f.kind) return false;
  if (f.profile && (title.profile_id ?? "") !== f.profile) return false;
  if (f.mediaPath && row.media_path_id !== f.mediaPath) return false;
  if (f.genre && title.genre !== f.genre) return false;
  if (f.year) {
    const year = title.year;
    if (f.year === "none" ? year != null : year == null || (f.year === "older" ? year >= 1990 : `${Math.floor(year / 10) * 10}s` !== f.year)) return false;
  }
  if (f.rating) {
    const rating = title.rating;
    if (f.rating === "none" ? rating != null : rating == null || (f.rating === "8" ? rating < 8 : f.rating === "0" ? rating >= 6 : rating < +f.rating || rating >= +f.rating + 1))
      return false;
  }
  if (f.size) {
    const [low, high] = SIZES[+f.size] ?? [0, Infinity];
    if (row.bytes < low || row.bytes >= high) return false;
  }
  if (f.resolution) {
    const r = row.resolution;
    if (f.resolution === "unknown" ? r !== null : f.resolution === "sd" ? !SD.includes(r) : r !== f.resolution) return false;
  }
  if (f.hdr) {
    const hdr = row.hdr;
    if (f.hdr === "hdr" ? hdr == null || hdr === "sdr" || hdr === "unread" : hdr !== f.hdr) return false;
  }
  if (f.target && targetSide(row, tolerance(title.profile_id)) !== f.target) return false;
  if (f.added) {
    const at = row.added_at ? Date.parse(row.added_at) : NaN;
    if (Number.isNaN(at)) return false;
    const days = (now - at) / DAY;
    if (f.added === "older" ? days <= 365 : days > +f.added) return false;
  }
  if (f.state === "marked" && !marks[title.id]) return false;
  if (f.state === "unmarked" && marks[title.id]) return false;
  return true;
}

export const SORTS = [
  ["name", "Name"],
  ["year", "Year"],
  ["rating", "Rating"],
  ["size", "Size"],
  ["added", "Added"],
  ["resolution", "Resolution"],
  ["target", "Target"],
] as const;
export type Sort = (typeof SORTS)[number][0];

const RESOLUTION_ORDER: Resolution[] = ["480p", "576p", "720p", "1080p", "2160p"];
const NAMES = new Intl.Collator(undefined, { sensitivity: "base", numeric: true });

const sortKey: Record<Exclude<Sort, "name">, (row: ListedTitle) => number> = {
  year: (row) => row.title.year ?? -Infinity,
  rating: (row) => row.title.rating ?? -Infinity,
  size: (row) => row.bytes,
  added: (row) => (row.added_at ? Date.parse(row.added_at) : -Infinity),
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

export type Footer = {
  profiles: { id: ProfileId; titles: Pair; bytes: Pair }[];
  mediaPaths: { id: MediaPathId; bytes: Pair }[];
  /** One per disk, its Media paths together. */
  disks: { ids: MediaPathId[]; free: Pair }[];
};

/**
 * Sums over every listed Title. A removal frees its bytes only when `deletes`, as `engine.delete_removed_files`
 * says; a move frees its bytes on the disk it leaves and takes them on the one it goes to.
 */
export function footerOf(rows: ListedTitle[], marks: Marks, profiles: ProfileId[], mediaPaths: MediaPathStatus[], deletes: boolean): Footer {
  const pair = (): Pair => ({ now: 0, after: 0 });
  const byProfile = new Map(profiles.map((id) => [id, { titles: pair(), bytes: pair() }]));
  const byPath = new Map(mediaPaths.map((path) => [path.media_path_id, pair()]));
  const disks = disksOf(mediaPaths);
  const diskOf = new Map(disks.flatMap((disk, at) => disk.ids.map((id) => [id, at])));
  const freed = disks.map(() => 0);
  const shift = (from: MediaPathId | null, to: MediaPathId | null, bytes: number) => {
    const a = from == null ? undefined : diskOf.get(from);
    const b = to == null ? undefined : diskOf.get(to);
    if (a === b) return;
    if (a !== undefined) freed[a] += bytes;
    if (b !== undefined) freed[b] -= bytes;
  };
  for (const row of rows) {
    const mark = marks[row.title.id] ?? {};
    const was = row.title.profile_id;
    const wasPath = row.media_path_id ?? null;
    const now = was == null ? undefined : byProfile.get(was);
    if (now) {
      now.titles.now += 1;
      now.bytes.now += row.bytes;
    }
    const pathNow = wasPath == null ? undefined : byPath.get(wasPath);
    if (pathNow) pathNow.now += row.bytes;
    if (mark.remove) {
      if (deletes) shift(wasPath, null, row.bytes);
      continue;
    }
    const after = byProfile.get(mark.profile ?? was ?? "");
    if (after) {
      after.titles.after += 1;
      after.bytes.after += row.bytes;
    }
    const goes = mark.mediaPath ?? wasPath;
    const pathAfter = goes == null ? undefined : byPath.get(goes);
    if (pathAfter) pathAfter.after += row.bytes;
    if (mark.mediaPath) shift(wasPath, mark.mediaPath, row.bytes);
  }
  return {
    profiles: profiles.map((id) => ({ id, ...(byProfile.get(id) ?? { titles: pair(), bytes: pair() }) })),
    mediaPaths: mediaPaths.map((path) => ({ id: path.media_path_id, bytes: byPath.get(path.media_path_id) ?? pair() })),
    disks: disks.map((disk, at) => ({ ids: disk.ids, free: { now: disk.free, after: disk.free + freed[at] } })),
  };
}

/**
 * Media paths on one disk, read as those whose free bytes are the same: datasets of one ZFS pool share their free
 * space but not their filesystem id. One whose free space is not read sits on no disk.
 */
export function disksOf(mediaPaths: MediaPathStatus[]): { ids: MediaPathId[]; free: number }[] {
  const disks = new Map<number, MediaPathId[]>();
  for (const path of mediaPaths) {
    const free = path.free == null ? null : sizeBytes(path.free);
    if (free === null) continue;
    disks.set(free, [...(disks.get(free) ?? []), path.media_path_id]);
  }
  return [...disks].map(([free, ids]) => ({ ids, free }));
}
