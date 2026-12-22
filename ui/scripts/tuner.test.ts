// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { changeCount, changesOf, moveLevel, levelRefusals, nameRefusal, removalOf, renameChanges, renamed, topReleases, type Draft, type Saved } from "../src/tuner.ts";
import type { Profile, RankedRelease } from "../src/types.ts";

const profile = (...resolutions: Profile["levels"][number]["resolution"][]): Profile => ({ levels: resolutions.map((resolution) => ({ resolution })) });
const draft: Draft = { engine: {} as Draft["engine"], scoring: {}, wait: "1h", trackers: {}, profiles: { mine: profile("720p", "2160p", "1080p"), other: profile("1080p") }, default: "mine" };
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
    { kind: "library", id: "library", item: { profile_for_files_found_on_disk: "ours", paths: [] }, was: saved.library?.item },
  ]);
  assert.equal(renameChanges("other", "ours", saved).length, 1, "the Library names another");
  const edited = renamed({ ...draft, profiles: { ...draft.profiles, mine: profile("sd") } }, "mine", "ours");
  assert.deepEqual(edited.profiles, { other: draft.profiles.other, ours: profile("sd") });
  assert.equal(edited.default, "ours");
});

test("the default is a change of its own", () => {
  assert.equal(changeCount({ ...draft, default: "other" }, saved), 1);
});

test("sizes out of order are refused as the engine refuses them, whatever their units", () => {
  const refusals = (...levels: Omit<Profile["levels"][number], "resolution">[]) =>
    levelRefusals({ ...draft, profiles: { mine: { levels: levels.map((level) => ({ resolution: "1080p", ...level })) }, gone: null } });
  assert.deepEqual(refusals({}, { min: "2GB/h", target: "2GB/h", max: "2000MB/h" }, { min: "900MB/h", max: "1GB/h" }, { min: "3GB/h" }, { target: "1GB/h" }), {});
  assert.deepEqual(refusals({ min: "10GB/h", target: "5GB/h", max: "3GB/h" }, { min: "1500MB/h", target: "1GB/h" }, { target: "11GB/h", max: "10GB/h" }), {
    "profile/mine/levels.0.min": "over the largest",
    "profile/mine/levels.1.target": "under the smallest",
    "profile/mine/levels.2.target": "over the largest",
  });
});

test("a Profile with no Level is refused as the engine refuses it; a removed one is not", () => {
  assert.deepEqual(levelRefusals({ ...draft, profiles: { mine: { levels: [] }, other: profile("sd"), gone: null } }), { "profile/mine/levels": "at least one Level" });
});

test("a Profile offers Remove only where it works: a built-in has none, and one in use says why", () => {
  const profiles = { "4k": profile("2160p"), "1080p": profile("1080p"), mine: profile("sd"), other: profile("sd"), gone: null };
  const now: Draft = { ...draft, profiles, default: "mine" };
  const origins: Saved["origins"] = { "4k": "builtin", "1080p": "replaces_builtin", mine: "added", other: "added", gone: "added" };
  const removal = (id: string, refused: string[] = [], tried = now) => removalOf(id, tried, { ...saved, draft: now, origins }, refused);
  assert.equal(removal("4k"), "nothing");
  assert.equal(removal("1080p"), "reset");
  assert.equal(removal("other"), "remove");
  assert.equal(removal("gone"), "nothing", "one already removed");
  assert.equal(removal("new", [], { ...now, profiles: { ...profiles, new: profile("sd") } }), "remove", "one not saved yet");
  assert.deepEqual(removal("mine"), { why: ["the default Profile"] });
  assert.deepEqual(removal("other", ["a film uses it"]), { why: ["a film uses it"] });
  assert.deepEqual(removal("other", [], { ...now, default: "other" }), { why: ["the default Profile"] }, "picked, not applied");
});

test("a name is refused when empty or a Profile's already here", () => {
  assert.equal(nameRefusal("", draft), "Required");
  assert.equal(nameRefusal("other", draft), "Taken");
  assert.equal(nameRefusal("fresh", draft), undefined);
});

const ranked = (name: string, total: number, marks: Partial<RankedRelease> = {}) => ({ name, held: false, best: false, score: { total, parts: [] }, ...marks }) as RankedRelease;
const names = (releases: RankedRelease[]) => topReleases(releases).map((one) => one.name);

test("a Title lists its ten best scores, highest first, a tie in the engine's order", () => {
  const twelve = Array.from({ length: 12 }, (_, n) => ranked(`r${n}`, n * 10));
  assert.deepEqual(names(twelve), ["r11", "r10", "r9", "r8", "r7", "r6", "r5", "r4", "r3", "r2"]);
  assert.deepEqual(names([ranked("a", 5), ranked("out", 9, { cause: "rules" }), ranked("b", 5)]), ["out", "a", "b"]);
});

test("the held and the recommended Release keep a row among the ten", () => {
  const twelve = Array.from({ length: 12 }, (_, n) => ranked(`r${n}`, 100 - n, { best: n === 9, held: n === 11 }));
  assert.deepEqual(names(twelve), ["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r9", "r11"]);
});
