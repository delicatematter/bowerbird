// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { changeCount, changesOf, moveLevel, levelRefusals, nameRefusal, namesSaved, removalOf, rename, type Draft, type Saved } from "../src/tuner.ts";
import type { Profile } from "../src/types.ts";

const profile = (...resolutions: Profile["levels"][number]["resolution"][]): Profile => ({ levels: resolutions.map((resolution) => ({ resolution })) });
const draft: Draft = { engine: {} as Draft["engine"], scoring: {}, wait: "1h", trackers: {}, profiles: { mine: profile("720p", "2160p", "1080p"), other: profile("1080p") }, names: {}, default: "mine" };
const saved: Saved = { draft, trackerItems: {}, profileItems: {} };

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

test("a new name is a change, sent with the Profile's other edits and the name it had", () => {
  const file = { levels: [{ resolution: "1080p" }] };
  const from: Saved = { ...saved, profileItems: { mine: file } };
  const named = structuredClone(draft);
  rename(named, "mine", "ours");
  assert.equal(changeCount(named, from), 1);
  assert.deepEqual(changesOf(named, from).config, [{ kind: "profile", id: "ours", item: file, was: file, renamed_from: "mine" }]);
  named.profiles.mine = profile("sd");
  assert.equal(changeCount(named, from), 1, "one Profile");
  assert.deepEqual(changesOf(named, from).config[0].item, profile("sd"));
  rename(named, "mine", "mine");
  assert.equal(changesOf(named, from).config[0].renamed_from, undefined, "typed back");
  named.profiles.fresh = profile("sd");
  rename(named, "fresh", "new");
  const added = changesOf(named, from).config.find((change) => change.id === "new");
  assert.ok(added && !added.renamed_from, "one never saved is added under its new name");
});

test("an edit made while a new name is saved goes to the Profile under that name", () => {
  const file = { levels: [{ resolution: "1080p" }] };
  const now: Draft = { ...draft, profiles: { ...draft.profiles, mine: profile("sd") }, names: { mine: "ours" } };
  const after = namesSaved({ draft: now, saved: { ...saved, profileItems: { mine: file } } }, { mine: "ours" });
  const [change] = changesOf(after.draft, after.saved).config;
  assert.deepEqual([change.id, change.renamed_from, change.was], ["ours", undefined, file]);
  assert.equal(after.draft.default, "ours");
  const again = namesSaved({ draft: { ...now, names: { mine: "theirs" } }, saved }, { mine: "ours" });
  assert.deepEqual(again.draft.names, { ours: "theirs" }, "named anew meanwhile");
});

test("an edit is sent on the item it began on, as its file holds it", () => {
  const file = { levels: [{ resolution: "1080p" }], description: "mine" };
  const filled: Profile = { ...profile("1080p"), description: "mine", tolerance: "10%" };
  const alpha = { adapter: "alpha", film_points: 5 };
  const from: Saved = { ...saved, draft: { ...draft, profiles: { mine: filled }, trackers: { alpha: { film_points: 5, show_points: 0 } } }, profileItems: { mine: file }, trackerItems: { alpha } };
  const levels = profile("sd").levels;
  const edited: Draft = { ...from.draft, profiles: { mine: { ...filled, levels } }, trackers: { alpha: { film_points: 0, show_points: 7 } } };
  assert.deepEqual(changesOf(edited, from).config, [
    { kind: "tracker", id: "alpha", item: { adapter: "alpha", show_points: 7 }, was: alpha },
    { kind: "profile", id: "mine", item: { levels, description: "mine" }, was: file },
  ]);
  assert.deepEqual(changesOf({ ...edited, profiles: { mine: null } }, from).config[1], { kind: "profile", id: "mine", item: null, was: file });
});

test("removing a Profile whose file does not load is a change, sent with the save", () => {
  const from: Saved = { ...saved, profileItems: { broken: undefined } };
  const removed: Draft = { ...draft, profiles: { ...draft.profiles, broken: null } };
  assert.equal(changeCount(removed, from), 1);
  assert.deepEqual(changesOf(removed, from).config, [{ kind: "profile", id: "broken", item: null, was: undefined }]);
});

test("the default is a change of its own", () => {
  assert.equal(changeCount({ ...draft, default: "other" }, saved), 1);
});

test("sizes out of order are refused as the engine refuses them, whatever their units", () => {
  const refusals = (...levels: Omit<Profile["levels"][number], "resolution">[]) =>
    levelRefusals({ ...draft, profiles: { mine: { levels: levels.map((level) => ({ resolution: "1080p", ...level })) }, gone: null } });
  assert.deepEqual(refusals({}, { min: "2GB/h", target: "2GB/h", max: "2000MB/h" }, { min: "900MB/h", max: "1GB/h" }, { min: "3GB/h" }, { target: "1GB/h" }), {});
  const wrong = refusals({ min: "10GB/h", target: "5GB/h", max: "3GB/h" }, { min: "1500MB/h", target: "1GB/h" }, { target: "11GB/h", max: "10GB/h" });
  assert.deepEqual(Object.keys(wrong), ["profile/mine/levels.0.min", "profile/mine/levels.1.target", "profile/mine/levels.2.target"]);
  assert.notEqual(wrong["profile/mine/levels.1.target"], wrong["profile/mine/levels.2.target"], "under the smallest, over the largest");
});

test("a Profile with no Level is refused as the engine refuses it; a removed one is not", () => {
  assert.deepEqual(Object.keys(levelRefusals({ ...draft, profiles: { mine: { levels: [] }, other: profile("sd"), gone: null } })), ["profile/mine/levels"]);
});

test("a Profile offers Remove only where it works, and one in use says why", () => {
  const profiles = { mine: profile("sd"), other: profile("sd"), gone: null };
  const now: Draft = { ...draft, profiles, default: "mine" };
  const removal = (id: string, refused: string[] = [], tried = now) => removalOf(id, tried, { ...saved, draft: now }, refused);
  assert.equal(removal("other"), "remove");
  assert.equal(removal("gone"), "nothing", "one already removed");
  assert.equal(removal("new", [], { ...now, profiles: { ...profiles, new: profile("sd") } }), "remove", "one not saved yet");
  const isDefault = removal("mine");
  assert.ok(typeof isDefault === "object" && isDefault.why.length === 1);
  assert.deepEqual(removal("other", ["a film uses it"]), { why: ["a film uses it"] });
  assert.deepEqual(removal("other", [], { ...now, default: "other" }), isDefault, "picked, not applied");
});

test("a name is refused when empty or another Profile's, one whose file does not load too", () => {
  const files: Saved = { ...saved, profileItems: { broken: undefined } };
  assert.ok(nameRefusal("", draft, files));
  assert.ok(nameRefusal("other", draft, files));
  assert.ok(nameRefusal("broken", draft, files));
  assert.equal(nameRefusal("fresh", draft, files), undefined);
  const named: Draft = { ...draft, names: { mine: "ours" } };
  assert.ok(nameRefusal("ours", named, files), "typed for another");
  assert.equal(nameRefusal("ours", named, files, "mine"), undefined, "its own");
  assert.equal(nameRefusal("mine", named, files, "mine"), undefined, "its saved name typed back");
});

