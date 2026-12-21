// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { changeCount, changesOf, moveLevel, nameRefusal, type Draft, type Saved } from "../src/tuner.ts";
import type { Profile } from "../src/types.ts";

const profile = (...resolutions: Profile["levels"][number]["resolution"][]): Profile => ({ levels: resolutions.map((resolution) => ({ resolution })) });
const draft: Draft = { engine: {} as Draft["engine"], scoring: {}, trackers: {}, profiles: { mine: profile("720p", "2160p", "1080p"), other: profile("1080p") }, names: {}, default: "mine" };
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

test("a rename is one change, sent with the Profile's other edits, and the Library follows it", () => {
  const edited = { ...draft, profiles: { ...draft.profiles, mine: profile("1080p") }, names: { mine: "ours" } };
  assert.equal(changeCount(edited, saved), 1);
  assert.deepEqual(changesOf(edited, saved).config, [
    { kind: "profile", id: "ours", item: profile("1080p"), renamed_from: "mine" },
    { kind: "library", id: "library", item: { profile_for_files_found_on_disk: "ours", paths: [] } },
  ]);
  const removed = { ...draft, profiles: { ...draft.profiles, other: null }, names: { other: "gone" } };
  assert.deepEqual(changesOf(removed, saved).config, [{ kind: "profile", id: "other", item: null }]);
  const added = { ...draft, profiles: { ...draft.profiles, fresh: profile("sd") }, names: { fresh: "new" } };
  assert.deepEqual(changesOf(added, saved).config, [{ kind: "profile", id: "new", item: profile("sd") }], "one never saved has no old name");
});

test("the default is a change of its own", () => {
  assert.equal(changeCount({ ...draft, default: "other" }, saved), 1);
});

test("a name is refused when empty or another Profile's, before or after its own rename", () => {
  const edited = { ...draft, names: { other: "ours" } };
  assert.equal(nameRefusal("", edited, "mine"), "Required");
  assert.equal(nameRefusal("other", edited, "mine"), "Taken");
  assert.equal(nameRefusal("ours", edited, "mine"), "Taken");
  assert.equal(nameRefusal("mine", edited, "mine"), undefined);
  assert.equal(nameRefusal("fresh", edited), undefined);
});
