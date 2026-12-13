// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { mediaPathPick } from "../src/media-path-pick.ts";
import type { MediaPathChoice, MediaPathListOutput, MediaPathStatus } from "../src/types.ts";

const media_path = (holds: string | null, readOnly: boolean) =>
  ({ path: "/x", holds, effective_methods: readOnly ? [] : ["copy"] }) as unknown as MediaPathStatus;

const listed = (movies: boolean, others: boolean): MediaPathListOutput =>
  ({
    media_paths: {
      archive: media_path(null, !others),
      extra: media_path(null, !others),
      movies: media_path("film", !movies),
      series: media_path("show", false),
    },
    default_media_path: "extra",
  }) as unknown as MediaPathListOutput;

const film: MediaPathChoice = { media_path_id: "movies", path: "/movies", reason: "holds", holders: ["movies"] };

test("a writable choice is preselected; a show's Media path is not offered for a film", () => {
  assert.deepEqual(mediaPathPick(film, listed(true, true), false), {
    options: [
      { id: "movies", readOnly: false },
      { id: "extra", readOnly: false },
      { id: "archive", readOnly: false },
    ],
    preselected: "movies",
    fixed: false,
  });
});

test("a read-only choice stays listed; the default Media path, when writable, is preselected", () => {
  const pick = mediaPathPick(film, listed(false, true), false);
  assert.deepEqual(pick.options[0], { id: "movies", readOnly: true });
  assert.equal(pick.preselected, "extra");
});

test("with nothing writable nothing is preselected", () => {
  const pick = mediaPathPick(film, listed(false, false), false);
  assert.equal(pick.options.length, 3);
  assert.equal(pick.preselected, undefined);
});

test("files already in a read-only Media path leave no choice", () => {
  const there: MediaPathChoice = { ...film, reason: "already_there" };
  assert.deepEqual(mediaPathPick(there, listed(false, true), false), {
    options: [{ id: "movies", readOnly: true }],
    preselected: undefined,
    fixed: true,
  });
});
