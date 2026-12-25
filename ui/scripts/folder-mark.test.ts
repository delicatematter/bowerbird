import assert from "node:assert/strict";
import { test } from "node:test";
import { downloadsAsked, folderAsked, lookedAsked } from "../src/folder-mark.ts";

const found = { folder: true, copies: false };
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
    { folder: false, copies: false },
    { folder: false, copies: false, error: "no folder there" },
    { folder: false, copies: false, failed: true, error: "no answer" },
    { folder: true, copies: false, error: "disk fault" },
    { folder: true, copies: false, found: { ...probe, read_only: true } },
  ]) {
    assert.equal(ok(check), false, JSON.stringify(check));
    assert.ok(reasoned(check), JSON.stringify(check));
  }
});

test("a folder on a disk that cannot move files safely passes with an attention mark", () => {
  const check = { ...found, found: { ...probe, cannot_move: "no_safe_move · why" } };
  const asked = folderAsked("/media", check, false);
  assert.ok(typeof asked === "object" && asked.ok && asked.attention);
});

test("an overlap is a cross whose reason the field says, and a saved folder is not held against itself", () => {
  assert.deepEqual(folderAsked("/media", { folder: true, copies: false, overlaps: "overlaps films" }, false), { ok: false });
  assert.equal(ok({ folder: true, copies: false, overlaps: "overlaps films" }, true), true);
});

test("a folder said to be one of Radarr's has a check only once it is looked at and nothing refused it", () => {
  assert.equal(lookedAsked(" ", undefined, false), undefined);
  assert.equal(lookedAsked("/media", undefined, false), "asking");
  assert.deepEqual(lookedAsked("/media", { refused: null }, false), { ok: true });
  assert.deepEqual(lookedAsked("/media", { refused: "holds none of its files" }, false), { ok: false });
  assert.deepEqual(lookedAsked("/media", { refused: null }, true), { ok: false }, "Next refused it");
});

test("a download folder has a check only once its own check and the copy check both passed", () => {
  assert.equal(downloadsAsked("", undefined, true), undefined);
  assert.equal(downloadsAsked("/downloads", undefined, false), "asking");
  assert.equal(downloadsAsked("/downloads", found, undefined), "asking");
  assert.deepEqual(downloadsAsked("/downloads", found, false), { ok: true });
});

test("a download folder passes with an attention mark when files would be copied, and keeps its own check's cross", () => {
  const copied = downloadsAsked("/downloads", found, true);
  assert.ok(typeof copied === "object" && copied.ok && copied.attention);
  const missing = { folder: false, copies: false };
  assert.deepEqual(downloadsAsked("/downloads", missing, undefined), folderAsked("/downloads", missing, false));
});
