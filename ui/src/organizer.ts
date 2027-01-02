// The Organizer's rules: marks, the plan Apply sends and the footer's sums. Marks live in the Library
// page until Apply, which hands the whole plan to `task_add`.
import { keepChange, sameAt } from "./file-keep.ts";
import type { FreeText } from "./free-text.ts";
import type { FileAt, Finding, ListedTitle, MediaFileId, MediaPathId, ProfileId, AddedChange, TaskAdded, TitleId } from "./types";
import { countOf } from "./words.ts";

/** What Library Doctor's expansion marks a held file for. */
export type FileMark = "replace" | "ignore" | "unignore";

/**
 * What a row is marked for; an empty mark is no mark. `locked` is the Locked the row is to have. `files`: by media file.
 * `keeps`: by a duplicate's media file, which of its files is kept.
 */
export type Mark = {
  profile?: ProfileId;
  mediaPath?: MediaPathId;
  locked?: boolean;
  remove?: true;
  files?: Record<MediaFileId, FileMark>;
  keeps?: Record<MediaFileId, FileAt>;
};
export type Marks = Record<TitleId, Mark>;

/** A click on a row: picks it, or unpicks it when it is picked. The other rows stay as they are. */
export function toggled(picked: ReadonlySet<TitleId>, id: TitleId): Set<TitleId> {
  const next = new Set(picked);
  if (!next.delete(id)) next.add(id);
  return next;
}

/** A drag over rows: the row it is on, and whether it picks. It unpicks when it started on a picked row. */
export type Drag = { at: TitleId; picks: boolean };

export const dragFrom = (picked: ReadonlySet<TitleId>, id: TitleId): Drag => ({ at: id, picks: !picked.has(id) });

/** The drag moved to row `id`: every row of `shown` from its last one to there takes what it does, those a fast pointer skipped too. */
export function draggedTo(picked: ReadonlySet<TitleId>, drag: Drag, shown: TitleId[], id: TitleId): Set<TitleId> {
  const next = new Set(picked);
  const [from, to] = [shown.indexOf(drag.at), shown.indexOf(id)];
  // The row it was on may leave the list meanwhile: then only the new one counts.
  const passed = from < 0 || to < 0 ? [id] : shown.slice(Math.min(from, to), Math.max(from, to) + 1);
  for (const one of passed) {
    if (drag.picks) next.add(one);
    else next.delete(one);
  }
  return next;
}

const noFiles = (mark: Mark) => !mark.files || Object.keys(mark.files).length === 0;
const noKeeps = (mark: Mark) => !mark.keeps || Object.keys(mark.keeps).length === 0;
const empty = (mark: Mark) => !mark.profile && !mark.mediaPath && mark.locked === undefined && !mark.remove && noFiles(mark) && noKeeps(mark);

/** A file's `duplicate` finding, with both files; none on a file that has no other. */
export const duplicateOf = (findings: Finding[]) => findings.find((finding) => finding.kind === "duplicate" && (finding.files?.length ?? 0) > 1);

/** A click on a duplicate's Keep this: marks `kept` as the file to keep, or clears the mark it already is. */
export function keepMarked(marks: Marks, row: ListedTitle, file: MediaFileId, kept: FileAt): Marks {
  const mark: Mark = { ...marks[row.title.id], keeps: { ...marks[row.title.id]?.keeps } };
  if (mark.keeps && sameAt(mark.keeps[file], kept)) delete mark.keeps[file];
  else if (mark.keeps) mark.keeps[file] = kept;
  if (noKeeps(mark)) delete mark.keeps;
  return put(marks, row.title.id, mark);
}

/** Each held file's findings, in the server's order, by media file. */
export function filesOf(row: ListedTitle): { id: MediaFileId; findings: Finding[] }[] {
  const files = new Map<MediaFileId, Finding[]>();
  for (const finding of row.findings) files.set(finding.media_file_id, [...(files.get(finding.media_file_id) ?? []), finding]);
  return [...files].map(([id, findings]) => ({ id, findings }));
}

/** A click on a file's Replace, Ignore or Unignore: marks it, or clears the mark it already has. */
export function fileMarked(marks: Marks, row: ListedTitle, file: MediaFileId, to: FileMark): Marks {
  const mark: Mark = { ...marks[row.title.id], files: { ...marks[row.title.id]?.files } };
  if (mark.files?.[file] === to) delete mark.files[file];
  else if (mark.files) mark.files[file] = to;
  if (noFiles(mark)) delete mark.files;
  return put(marks, row.title.id, mark);
}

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
    const files = row && mark.files ? doneFilesDropped(row, mark.files) : undefined;
    if (files) kept.files = files;
    else delete kept.files;
    const keeps = row && mark.keeps ? goneKeepsDropped(row, mark.keeps) : undefined;
    if (keeps) kept.keeps = keeps;
    else delete kept.keeps;
    const filesChanged =
      JSON.stringify(kept.files ?? {}) !== JSON.stringify(mark.files ?? {}) || JSON.stringify(kept.keeps ?? {}) !== JSON.stringify(mark.keeps ?? {});
    if (!row || filesChanged || kept.profile !== mark.profile || kept.mediaPath !== mark.mediaPath || kept.locked !== mark.locked) next = put(next, id, kept);
  }
  return next;
}

/** A file mark the re-read row already shows: Ignore on an ignored file, Unignore on one not, any mark on a file gone. */
function doneFilesDropped(row: ListedTitle, files: Record<MediaFileId, FileMark>): Record<MediaFileId, FileMark> | undefined {
  const kept: Record<MediaFileId, FileMark> = {};
  for (const [id, to] of Object.entries(files)) {
    const findings = row.findings.filter((finding) => finding.media_file_id === id);
    const ignored = findings.some((finding) => finding.ignored);
    if (findings.length === 0 || (to === "ignore" && ignored) || (to === "unignore" && !ignored)) continue;
    kept[id] = to;
  }
  return Object.keys(kept).length > 0 ? kept : undefined;
}

/** A Keep this mark whose duplicate the re-read row no longer lists: one of the files went. */
function goneKeepsDropped(row: ListedTitle, keeps: Record<MediaFileId, FileAt>): Record<MediaFileId, FileAt> | undefined {
  const kept: Record<MediaFileId, FileAt> = {};
  for (const [id, at] of Object.entries(keeps)) {
    const duplicate = duplicateOf(row.findings.filter((finding) => finding.media_file_id === id));
    if (duplicate?.files?.some((file) => sameAt(at, file))) kept[id] = at;
  }
  return Object.keys(kept).length > 0 ? kept : undefined;
}

/** The marks left once `task_add` answered `items` for `changes`, each change's Title in `titles`: only the refused ones stay. */
export function queued(marks: Marks, changes: AddedChange[], titles: TitleId[], items: { refused: FreeText | null }[]): Marks {
  let next = marks;
  changes.forEach((change, i) => {
    const id = titles[i];
    if (items[i]?.refused != null || id === undefined) return;
    const mark: Mark = { ...next[id], files: { ...next[id]?.files } };
    if (change.kind === "title.set_profile") delete mark.profile;
    else if (change.kind === "title.set_locked") delete mark.locked;
    else if (change.kind === "file.move") delete mark.mediaPath;
    else if (change.kind === "file.replace" || change.kind === "file.ignore") delete mark.files?.[change.media_file_id];
    else if (change.kind === "file.keep") mark.keeps = keepsWithout(mark.keeps, change.keep);
    else delete mark.remove;
    if (noFiles(mark)) delete mark.files;
    if (noKeeps(mark)) delete mark.keeps;
    next = put(next, id, change.kind === "title.remove" ? {} : mark);
  });
  return next;
}

const keepsWithout = (keeps: Record<MediaFileId, FileAt> | undefined, at: FileAt) =>
  Object.fromEntries(Object.entries(keeps ?? {}).filter(([, kept]) => !sameAt(kept, at)));

/** What Apply would do, each group in the order of `changesOf`. A removal makes the row's other marks moot. */
export type Plan = {
  profiles: { row: ListedTitle; to: ProfileId }[];
  locks: { row: ListedTitle; to: boolean }[];
  moves: { row: ListedTitle; to: MediaPathId }[];
  removals: ListedTitle[];
  /** Library Doctor's file marks: Replace, and Ignore or Unignore. */
  replaces: { row: ListedTitle; file: Finding }[];
  ignores: { row: ListedTitle; file: Finding; ignored: boolean }[];
  /** Keep this on a duplicate: the finding with both files, and the one kept. */
  keeps: { row: ListedTitle; file: Finding; keep: FileAt }[];
};

export function planOf(marks: Marks, rows: ListedTitle[]): Plan {
  const plan: Plan = { profiles: [], locks: [], moves: [], removals: [], replaces: [], ignores: [], keeps: [] };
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
    for (const { id, findings } of filesOf(row)) {
      const to = mark.files?.[id];
      if (to === "replace") plan.replaces.push({ row, file: findings[0] });
      else if (to) plan.ignores.push({ row, file: findings[0], ignored: to === "ignore" });
      const keep = mark.keeps?.[id];
      const duplicate = duplicateOf(findings);
      if (keep && duplicate) plan.keeps.push({ row, file: duplicate, keep });
    }
  }
  return plan;
}

/** The plan as one `task_add` list: Profiles, Locked, moves, removals, then Replace and Ignore, one change per mark. */
export function changesOf(plan: Plan): AddedChange[] {
  return [
    ...plan.profiles.map(({ row, to }): AddedChange => ({ kind: "title.set_profile", title_id: row.title.id, profile_id: to })),
    ...plan.locks.map(({ row, to }): AddedChange => ({ kind: "title.set_locked", title_id: row.title.id, locked: to })),
    ...plan.moves.map(({ row, to }): AddedChange => ({ kind: "file.move", title_id: row.title.id, media_path_id: to })),
    ...plan.removals.map((row): AddedChange => ({ kind: "title.remove", title_id: row.title.id })),
    ...plan.replaces.map(({ file }): AddedChange => ({ kind: "file.replace", media_file_id: file.media_file_id })),
    ...plan.ignores.map(({ file, ignored }): AddedChange => ({ kind: "file.ignore", media_file_id: file.media_file_id, ignored })),
    ...plan.keeps.map(({ file, keep }): AddedChange => keepChange(file.files ?? [], keep)),
  ];
}

/** `changes` as they are queued: each removal and keep sends back what its plan said of the files. `items` is the plan's answer, in the same order. */
export function asPlanned(changes: AddedChange[], items: Pick<TaskAdded, "deletes_files">[]): AddedChange[] {
  return changes.map((change, i) => (change.kind === "title.remove" || change.kind === "file.keep" ? { ...change, deletes_files: items[i]?.deletes_files } : change));
}

/** Each change's Title, in `changesOf`'s order: a file change names only its file. */
export function titlesOf(plan: Plan): TitleId[] {
  return [
    ...plan.profiles.map(({ row }) => row.title.id),
    ...plan.locks.map(({ row }) => row.title.id),
    ...plan.moves.map(({ row }) => row.title.id),
    ...plan.removals.map((row) => row.title.id),
    ...plan.replaces.map(({ row }) => row.title.id),
    ...plan.ignores.map(({ row }) => row.title.id),
    ...plan.keeps.map(({ row }) => row.title.id),
  ];
}

/** Apply's words: `3 Profiles · 1 lock · 2 moves · 1 removal · 1 replace`, counts only so the toolbar line never cuts; empty with nothing marked. */
export function applyWords(plan: Plan): string {
  const locks = plan.locks.filter(({ to }) => to).length;
  const unlocks = plan.locks.length - locks;
  const ignores = plan.ignores.filter(({ ignored }) => ignored).length;
  const unignores = plan.ignores.length - ignores;
  return [
    plan.profiles.length > 0 && countOf(plan.profiles.length, "profile"),
    locks > 0 && countOf(locks, "lock"),
    unlocks > 0 && countOf(unlocks, "unlock"),
    plan.moves.length > 0 && countOf(plan.moves.length, "move"),
    plan.removals.length > 0 && countOf(plan.removals.length, "removal"),
    plan.replaces.length > 0 && countOf(plan.replaces.length, "replace"),
    ignores > 0 && countOf(ignores, "ignore"),
    unignores > 0 && countOf(unignores, "unignore"),
    plan.keeps.length > 0 && countOf(plan.keeps.length, "keep"),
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
export type Footer = {
  profiles: { id: ProfileId; titles: Pair }[];
  used: { id: MediaPathId; bytes: Pair }[];
  /** Library Doctor's file marks by what they ask. */
  files: { replace: number; ignore: number; unignore: number; keep: number };
};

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
  const files = { replace: 0, ignore: 0, unignore: 0, keep: 0 };
  for (const mark of Object.values(marks)) {
    for (const to of Object.values(mark.files ?? {})) files[to] += 1;
    files.keep += Object.keys(mark.keeps ?? {}).length;
  }
  return {
    profiles: changed(titles).map(([id, pair]) => ({ id, titles: pair })),
    used: changed(bytes).map(([id, pair]) => ({ id, bytes: pair })),
    files,
  };
}

/** The first row and the end of those between `from` and `to`, `spare` more on each side. `tops`: where each row starts, then where the last ends. */
export function rowsWithin(tops: number[], from: number, to: number, spare: number): [number, number] {
  const count = tops.length - 1;
  const first = tops.findIndex((_, index) => index === count || tops[index + 1] > from);
  const end = tops.findIndex((top) => top >= to);
  return [Math.max(0, first - spare), Math.min(count, (end < 0 ? count : end) + spare)];
}
