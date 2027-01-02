// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  asPlanned,
  changesOf,
  dragFrom,
  draggedTo,
  fileMarked,
  footerOf,
  keepMarked,
  lockMarked,
  marked,
  rowsWithin,
  planOf,
  queued,
  removeMarked,
  targetSide,
  tidied,
  titlesOf,
  toggled,
  type Marks,
} from "../src/organizer.ts";
import type { FileCopy, Finding, ListedTitle } from "../src/types.ts";

type Facts = { profile?: string; path?: string; locked?: boolean; bytes?: number; findings?: Finding[] };
const row = (id: string, { profile = "hd", path = "films", locked = false, bytes = 10, findings = [] }: Facts = {}) =>
  ({ title: { id, profile_id: profile, locked }, media_path_id: path, bytes, findings }) as unknown as ListedTitle;
const finding = (file: string, more: Partial<Finding> = {}) => ({ media_file_id: file, kind: "short", ignored: false, ...more }) as Finding;
const listed = (...rows: ListedTitle[]) => new Map(rows.map((row) => [row.title.id, row]));

const [mine, other] = ["films", "archive"].map((media_path_id) => ({ media_path_id, path: `${media_path_id}/Dune.mkv` }) as FileCopy);
const duplicate = finding("copy", { kind: "duplicate", files: [mine, other] });

test("a click picks one row more, and unpicks a picked one alone", () => {
  let picked = new Set<string>();
  for (const [click, left] of [["a", "a"], ["c", "ac"], ["b", "acb"], ["c", "ab"], ["a", "b"], ["b", ""]] as const) {
    picked = toggled(picked, click);
    assert.equal([...picked].join(""), left, `after ${click}`);
  }
});

test("a drag picks each row it passes from an unpicked one, and unpicks each from a picked one", () => {
  const rows = ["a", "b", "c", "d", "e", "f"];
  const cases: [string, string, string[], string][] = [
    ["down, over a picked row", "c", ["b", "c", "d"], "bcd"],
    ["up", "", ["d", "c", "b"], "bcd"],
    ["fast, past rows with no event of their own", "", ["b", "e"], "bcde"],
    ["back again: what it passed stays picked", "", ["b", "d", "c"], "bcd"],
    ["back past where it started", "", ["c", "d", "a"], "abcd"],
    ["from a picked row, over an unpicked one", "abde", ["b", "c", "d"], "ae"],
    ["its last row left the list", "", ["a", "b", "gone", "c"], "abc"],
  ];
  for (const [name, before, [start, ...path], after] of cases) {
    let picked = new Set(before);
    let drag = dragFrom(picked, start);
    for (const id of path) {
      picked = draggedTo(picked, drag, rows, id);
      drag = { ...drag, at: id };
      picked.delete("gone");
    }
    assert.equal([...picked].sort().join(""), after, name);
  }
});

test("a second click clears the mark, and so does a click on what the row already has", () => {
  const dune = row("dune", { findings: [finding("file"), duplicate] });
  const clicks: ((marks: Marks) => Marks)[] = [
    (marks) => marked(marks, [dune], "profile", "uhd"),
    (marks) => marked(marks, [dune], "mediaPath", "archive"),
    (marks) => removeMarked(marks, [dune]),
    (marks) => lockMarked(marks, [dune], dune),
    (marks) => fileMarked(marks, dune, "file", "replace"),
    (marks) => keepMarked(marks, dune, "copy", other),
  ];
  // Each mark is set and cleared beside all those before it.
  let marks: Marks = {};
  for (const click of clicks) {
    const on = click(marks);
    assert.notDeepEqual(on, marks);
    assert.deepEqual(click(on), marks);
    marks = on;
  }
  assert.deepEqual(marked(marked({}, [dune], "profile", "uhd"), [dune], "profile", "hd"), {}, "its own profile");
  assert.deepEqual(marked(marks, [dune], "profile", "sd").dune?.profile, "sd", "another profile takes the mark over");
  assert.deepEqual(fileMarked(marks, dune, "file", "ignore").dune?.files, { file: "ignore" });
  assert.deepEqual(keepMarked(marks, dune, "copy", mine).dune?.keeps, { copy: mine });
});

test("a click for many rows marks them all until every one is marked, and none for what it has", () => {
  const rows = [row("a"), row("b"), row("c", { profile: "uhd" })];
  const [a] = rows;
  assert.deepEqual(marked(marked({}, [a], "profile", "uhd"), rows, "profile", "uhd"), { a: { profile: "uhd" }, b: { profile: "uhd" } });
  const sd = marked({}, rows, "profile", "sd");
  assert.deepEqual(Object.keys(sd), ["a", "b", "c"]);
  assert.deepEqual(marked(sd, rows, "profile", "sd"), {});

  const removed = removeMarked(removeMarked({}, [a]), rows);
  assert.deepEqual(removed, { a: { remove: true }, b: { remove: true }, c: { remove: true } });
  assert.deepEqual(removeMarked(removed, rows), {});
});

test("a click on locked makes every row the opposite of what the clicked row shows", () => {
  const [open, locked] = [row("open"), row("locked", { locked: true })];
  const all = [open, locked];
  assert.deepEqual(lockMarked({}, all, open), { open: { locked: true } }, "the other is already locked");
  assert.deepEqual(lockMarked({}, all, locked), { locked: { locked: false } });
  // The clicked row shows its mark, not what it is now.
  assert.deepEqual(lockMarked({ open: { locked: true } }, all, open), { locked: { locked: false } });
});

test("a removal is the only change its row makes, and every other mark is one change", () => {
  const rows = [
    row("a", { findings: [finding("short"), finding("short", { kind: "no_audio" }), finding("ignored", { ignored: true }), duplicate] }),
    row("gone", { findings: [finding("file")] }),
    row("same"),
    row("unmarked"),
  ];
  const everything = { profile: "uhd", mediaPath: "archive", locked: true };
  const marks: Marks = {
    a: { ...everything, files: { short: "replace", ignored: "unignore" }, keeps: { copy: other } },
    gone: { ...everything, remove: true, files: { file: "ignore" } },
    same: { profile: "hd", mediaPath: "films", locked: false },
    // Of a row the list no longer has.
    unlisted: everything,
  };
  const plan = planOf(marks, rows);
  assert.deepEqual(changesOf(plan), [
    { kind: "title.set_profile", title_id: "a", profile_id: "uhd" },
    { kind: "title.set_locked", title_id: "a", locked: true },
    { kind: "file.move", title_id: "a", media_path_id: "archive" },
    { kind: "title.remove", title_id: "gone" },
    { kind: "file.replace", media_file_id: "short" },
    { kind: "file.ignore", media_file_id: "ignored", ignored: false },
    { kind: "file.keep", keep: other, drop: [mine] },
  ]);
  assert.deepEqual(titlesOf(plan), ["a", "a", "a", "gone", "a", "a", "a"], "each change's title");
});

test("a removal and a keep send back what their plan said of the files, and nothing else does", () => {
  const rows = [row("a", { findings: [duplicate] }), row("gone"), row("refused")];
  const changes = changesOf(planOf({ a: { locked: true, keeps: { copy: other } }, gone: { remove: true }, refused: { remove: true } }, rows));
  const said = [null, true, null, false].map((deletes_files) => ({ deletes_files }));
  assert.deepEqual(asPlanned(changes, said), [
    { kind: "title.set_locked", title_id: "a", locked: true },
    { kind: "title.remove", title_id: "gone", deletes_files: true },
    { kind: "title.remove", title_id: "refused", deletes_files: null },
    { kind: "file.keep", keep: other, drop: [mine], deletes_files: false },
  ]);
});

test("a refused change keeps its mark and a queued one loses it", () => {
  const rows = [row("a", { findings: [finding("one"), finding("two"), duplicate] }), row("b"), row("c")];
  const marks: Marks = {
    a: { profile: "uhd", mediaPath: "archive", locked: true, files: { one: "replace", two: "ignore" }, keeps: { copy: other } },
    b: { remove: true, profile: "uhd" },
    c: { remove: true },
  };
  const plan = planOf(marks, rows);
  const changes = changesOf(plan);
  const answered = (refused: (change: (typeof changes)[number], title: string) => boolean) =>
    queued(marks, changes, titlesOf(plan), changes.map((change, i) => ({ refused: refused(change, titlesOf(plan)[i]) ? "no" : null })));

  assert.deepEqual(answered(() => false), {});
  assert.deepEqual(answered(() => true), marks);
  for (const [kind, left] of [
    ["title.set_profile", { a: { profile: "uhd" } }],
    ["title.set_locked", { a: { locked: true } }],
    ["file.move", { a: { mediaPath: "archive" } }],
    ["file.replace", { a: { files: { one: "replace" } } }],
    ["file.ignore", { a: { files: { two: "ignore" } } }],
    ["file.keep", { a: { keeps: { copy: other } } }],
  ] as const) {
    assert.deepEqual(answered((change) => change.kind === kind), left, kind);
  }
  assert.deepEqual(answered((_, title) => title === "c"), { c: { remove: true } }, "one of two removals");
});

test("a mark goes once the row shows it done, and with a title or a file no longer listed", () => {
  const marks: Marks = {
    a: { profile: "uhd", mediaPath: "archive", locked: true, files: { one: "ignore", two: "unignore", gone: "replace", bad: "replace" }, keeps: { copy: other } },
    gone: { remove: true },
  };
  const before = row("a", { findings: [finding("one"), finding("two", { ignored: true }), finding("gone"), finding("bad"), duplicate] });
  assert.equal(tidied(marks, listed(before, row("gone"))), marks, "nothing done yet: the same marks, so no redraw");
  const after = row("a", { profile: "uhd", path: "archive", locked: true, findings: [finding("one", { ignored: true }), finding("two"), finding("bad")] });
  assert.deepEqual(tidied(marks, listed(after)), { a: { files: { bad: "replace" } } });
});

test("the footer counts what changes, and a removal's bytes only while it deletes files", () => {
  const rows = [row("a", { bytes: 1 }), row("b", { bytes: 2 }), row("c", { bytes: 4, profile: "uhd", path: "archive" }), row("d", { bytes: 8, profile: "sd" })];
  const marks: Marks = { a: { profile: "uhd", mediaPath: "archive" }, b: { remove: true, profile: "uhd" } };
  const footer = (deleting: boolean) => footerOf(rows, marks, ["hd", "uhd", "sd"], ["films", "archive"], deleting);
  const profiles = [
    { id: "hd", titles: { now: 2, after: 0 } },
    { id: "uhd", titles: { now: 1, after: 2 } },
  ];
  const archive = { id: "archive", bytes: { now: 4, after: 5 } };
  assert.deepEqual(footer(true), { profiles, used: [{ id: "films", bytes: { now: 11, after: 8 } }, archive], files: { replace: 0, ignore: 0, unignore: 0, keep: 0 } });
  assert.deepEqual(footer(false).used, [{ id: "films", bytes: { now: 11, after: 10 } }, archive]);
  const files: Marks = { a: { files: { one: "replace", two: "ignore" }, keeps: { copy: other } }, c: { files: { three: "ignore", four: "unignore" } } };
  assert.deepEqual(footerOf(rows, files, [], [], false).files, { replace: 1, ignore: 2, unignore: 1, keep: 1 });
});

test("a size within the tolerance of its target is on it", () => {
  const at = (per_hour: number | null, target: number | null = 100) => targetSide({ per_hour, target } as ListedTitle, 20);
  assert.deepEqual([79, 80, 100, 120, 121].map((size) => at(size)), ["under", "on", "on", "on", "over"]);
  assert.deepEqual([at(null), at(100, null)], [undefined, undefined]);
});

test("the rows in view are found where rows differ in height", () => {
  // Rows of 40, 64, 40 and 40.
  const tops = [0, 40, 104, 144, 184];
  assert.deepEqual(rowsWithin(tops, 0, 40, 0), [0, 1]);
  assert.deepEqual(rowsWithin(tops, 100, 110, 0), [1, 3]);
  assert.deepEqual(rowsWithin(tops, 104, 500, 0), [2, 4]);
  assert.deepEqual(rowsWithin(tops, 104, 144, 1), [1, 4]);
  assert.deepEqual(rowsWithin(tops, 900, 1000, 0), [4, 4]);
  assert.deepEqual(rowsWithin([0], 0, 900, 12), [0, 0]);
});
