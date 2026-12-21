// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { changeCount, changesOf, moveLevel, nameRefusal, renameChanges, renamed, type Draft, type Saved } from "../src/tuner.ts";
import type { Profile } from "../src/types.ts";

const profile = (...resolutions: Profile["levels"][number]["resolution"][]): Profile => ({ levels: resolutions.map((resolution) => ({ resolution })) });
const draft: Draft = { engine: {} as Draft["engine"], scoring: {}, trackers: {}, profiles: { mine: profile("720p", "2160p", "1080p"), other: profile("1080p") }, default: "mine" };
const saved: Saved = { draft, trackerItems: {}, origins: { mine: "added", other: "added" }, library: { id: "library", item: { profile_for_files_found_on_disk: "mine", paths: [] } } as unknown as Saved["library"] };

test("a Level moves one place, in any order of resolutions, and is a change like any other", () => {
  const levels = draft.profiles.mine?.levels ?? [];
  const order = (moved: typeof levels) => moved.map((level) => level.resolution);
  assert.deepEqual(order(moveLevel(levels, 0, 1)), ["2160p", "720p", "1080p"]);
  assert.deepEqual(order(moveLevel(levels, 2, -1)), ["720p", "1080p", "2160p"]);
  assert.deepEqual(order(levels), ["720p", "2160p", "1080p"], "the list given is not changed");
  const edited = { ...draft, profiles: { ...draft.profiles, mine: { levels: moveLevel(levels, 0, 1) } } };
  assert.equal(changeCount(draft, saved), 0);
  assert.equal(changeCount(edited, saved), 1);
  assert.deepEqual((changesOf(edited, saved).config[0].item as Profile).levels, edited.profiles.mine.levels);
});

test("a rename sends the Profile as it is saved, the Library follows it, and unsaved edits move", () => {
  assert.deepEqual(renameChanges("mine", "ours", saved), [
    { kind: "profile", id: "ours", item: draft.profiles.mine, renamed_from: "mine" },
    { kind: "library", id: "library", item: { profile_for_files_found_on_disk: "ours", paths: [] } },
  ]);
  assert.equal(renameChanges("other", "ours", saved).length, 1, "the Library names another");
  const edited = renamed({ ...draft, profiles: { ...draft.profiles, mine: profile("sd") } }, "mine", "ours");
  assert.deepEqual(edited.profiles, { other: draft.profiles.other, ours: profile("sd") });
  assert.equal(edited.default, "ours");
});

test("the default is a change of its own", () => {
  assert.equal(changeCount({ ...draft, default: "other" }, saved), 1);
});

test("a name is refused when empty or a Profile's already here", () => {
  assert.equal(nameRefusal("", draft), "Required");
  assert.equal(nameRefusal("other", draft), "Taken");
  assert.equal(nameRefusal("fresh", draft), undefined);
});
