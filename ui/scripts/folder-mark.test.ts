import assert from "node:assert/strict";
import { test } from "node:test";
import { folderAsked, lookedAsked } from "../src/folder-mark.ts";

const found = { folder: true };
const probe = { filesystem: "ext4", methods: [], fell_back: [] };
const ok = (check: Parameters<typeof folderAsked>[1], saved = false) => {
  const asked = folderAsked("/media", check, saved);
  return typeof asked === "object" ? asked.ok : asked;
};
const reasoned = (check: Parameters<typeof folderAsked>[1]) => {
  const asked = folderAsked("/media", check, false);
  return typeof asked === "object" && !asked.ok && Boolean(asked.reason);
};

test("a folder has no mark until one is given, a spinner until its check answers, then a check", () => {
  assert.equal(folderAsked("", undefined, false), undefined);
  assert.equal(folderAsked("", found, false), undefined);
  assert.equal(ok(undefined), "asking");
  assert.equal(ok(undefined, true), "asking", "a saved folder too");
  assert.equal(ok(found), true);
});

test("a folder that is missing, read-only or not checked has a cross with its reason", () => {
  for (const check of [
    { folder: false },
    { folder: false, error: "no folder there" },
    { folder: false, failed: true, error: "no answer" },
    { folder: true, error: "disk fault" },
    { folder: true, found: { ...probe, read_only: true } },
    { folder: true, save_path_unknown: "no answer" },
  ]) {
    assert.equal(ok(check), false, JSON.stringify(check));
    assert.ok(reasoned(check), JSON.stringify(check));
  }
});

test("an overlap is a cross whose reason the field says, and a saved folder is not held against itself", () => {
  assert.deepEqual(folderAsked("/media", { folder: true, overlaps: "overlaps films" }, false), { ok: false });
  assert.equal(ok({ folder: true, overlaps: "overlaps films" }, true), true);
  assert.equal(ok({ folder: true, save_path_unknown: "no answer" }, true), true);
});

test("a folder said to be one of Radarr's has a check only once it is looked at and nothing refused it", () => {
  assert.equal(lookedAsked(" ", undefined, false), undefined);
  assert.equal(lookedAsked("/media", undefined, false), "asking");
  assert.deepEqual(lookedAsked("/media", { refused: null }, false), { ok: true });
  assert.deepEqual(lookedAsked("/media", { refused: "holds none of its files" }, false), { ok: false });
  assert.deepEqual(lookedAsked("/media", { refused: null }, true), { ok: false }, "Next refused it");
});
