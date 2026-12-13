// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { rootPick } from "../src/root-pick.ts";
import type { RootChoice, RootListOutput, RootStatus } from "../src/types.ts";

const root = (holds: string | null, readOnly: boolean) =>
  ({ path: "/x", holds, effective_methods: readOnly ? [] : ["copy"] }) as unknown as RootStatus;

const listed = (movies: boolean, others: boolean): RootListOutput =>
  ({
    roots: {
      archive: root(null, !others),
      extra: root(null, !others),
      movies: root("film", !movies),
      series: root("show", false),
    },
    default_root: "extra",
  }) as unknown as RootListOutput;

const film: RootChoice = { root_id: "movies", path: "/movies", reason: "holds", holders: ["movies"] };

test("a writable choice is preselected; a show's Root is not offered for a film", () => {
  assert.deepEqual(rootPick(film, listed(true, true), false), {
    options: [
      { id: "movies", readOnly: false },
      { id: "extra", readOnly: false },
      { id: "archive", readOnly: false },
    ],
    preselected: "movies",
    fixed: false,
  });
});

test("a read-only choice stays listed; the default Root, when writable, is preselected", () => {
  const pick = rootPick(film, listed(false, true), false);
  assert.deepEqual(pick.options[0], { id: "movies", readOnly: true });
  assert.equal(pick.preselected, "extra");
});

test("with nothing writable nothing is preselected", () => {
  const pick = rootPick(film, listed(false, false), false);
  assert.equal(pick.options.length, 3);
  assert.equal(pick.preselected, undefined);
});

test("files already in a read-only Root leave no choice", () => {
  const there: RootChoice = { ...film, reason: "already_there" };
  assert.deepEqual(rootPick(there, listed(false, true), false), {
    options: [{ id: "movies", readOnly: true }],
    preselected: undefined,
    fixed: true,
  });
});
