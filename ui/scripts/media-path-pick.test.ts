// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { mediaPathPick } from "../src/media-path-pick.ts";
import type { MediaPathChoice, MediaPathOffer } from "../src/types.ts";

const offer = (media_path_id: string, read_only = false): MediaPathOffer => ({ media_path_id, read_only });

const choice = (reason: MediaPathChoice["reason"] = "rule"): MediaPathChoice => ({
  matches: ["movies"],
  media_path_id: "movies",
  path: "/media/movies",
  reason,
  rule: reason === "rule" ? { kind: "film" } : null,
});

test("the choice is preselected when writable", () => {
  const pick = mediaPathPick([offer("movies"), offer("extra"), offer("archive")], choice());
  assert.equal(pick.preselected, "movies");
  assert.equal(pick.fixed, false);
});

test("a read-only choice stays offered; the next writable one is preselected", () => {
  const pick = mediaPathPick([offer("movies", true), offer("extra")], choice());
  assert.equal(pick.offers.length, 2);
  assert.equal(pick.preselected, "extra");
});

test("with nothing writable nothing is preselected", () => {
  assert.equal(mediaPathPick([offer("movies", true), offer("extra", true)], choice()).preselected, undefined);
});

test("files already in a read-only Media path leave no choice", () => {
  assert.deepEqual(mediaPathPick([offer("movies", true)], choice("already_there")), {
    offers: [offer("movies", true)],
    preselected: undefined,
    fixed: true,
  });
});
