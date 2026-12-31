// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { addedWith, canAdd, clicked, listedOf, noneRecommended, pickAtOf, pickAtParts, packsOnly, topRows } from "../src/release-pick.ts";

import type { ListedRelease } from "../src/types.ts";

const chosen = (...seasons: number[]) => ({
  selection: { seasons },
  future: false,
});
const film = (out: boolean) => [{ season: null, number: null, out }];
const episodes = [
  { season: 1, number: 1, out: true },
  { season: 1, number: 2, out: true },
  { season: 2, number: 1, out: false },
];

test("a film or one season can be picked for; a whole show or more cannot", () => {
  assert.deepEqual(pickAtOf("film", { selection: "all", future: false }, film(true)), {});
  assert.deepEqual(pickAtOf("show", chosen(1), episodes), { season: 1 });
  assert.equal(pickAtOf("show", { selection: "all", future: true }, episodes), undefined);
  assert.equal(pickAtOf("show", chosen(1, 2), episodes), undefined);
  assert.equal(pickAtOf("show", chosen(), episodes), undefined);
});

test("a file's parts pick at their episode, their one season, or the whole title", () => {
  assert.deepEqual(pickAtParts(film(true)), {});
  assert.deepEqual(pickAtParts(episodes.slice(1, 2)), { season: 1, episode: 2 });
  assert.deepEqual(pickAtParts(episodes.slice(0, 2)), { season: 1 });
  assert.deepEqual(pickAtParts(episodes), {});
});

test("Choose is off for what is not out", () => {
  assert.equal(pickAtOf("film", { selection: "all", future: false }, film(false)), undefined);
  assert.equal(pickAtOf("film", { selection: "all", future: false }, []), undefined);
  assert.equal(pickAtOf("show", chosen(2), episodes), undefined);
  assert.equal(pickAtOf("show", chosen(3), episodes), undefined, "a season with no episodes yet");
});

const ready = (...pickable: boolean[]) => listedOf({ status: "ready", asking: [], releases: pickable.map((one) => ({ pickable: one })) });

// With nothing to pick, the Want is added on Best.
test("with nothing to pick, Choose falls back to Best and Add works", () => {
  for (const nothing of [ready(), ready(false), listedOf({ status: "failed" })]) {
    assert.equal(nothing, "nothing");
    assert.equal(addedWith("pick", nothing), "best");
    assert.equal(canAdd("pick", nothing, undefined), true);
  }
});

test("Add waits only while releases are listed, or coming, and none is picked", () => {
  const some = ready(false, true);
  assert.equal(some, "some");
  assert.equal(canAdd("best", some, undefined), true);
  assert.equal(canAdd("pick", some, undefined), false);
  assert.equal(canAdd("pick", some, "Some.Film.2018.1080p.WEB-DL-X"), true);
  assert.equal(addedWith("pick", some), "pick");
  for (const loading of [listedOf({ status: "loading" }), listedOf({ status: "ready", asking: ["fern"], releases: [] })]) {
    assert.equal(canAdd("pick", loading, undefined), false);
    assert.equal(canAdd("best", loading, undefined), true);
  }
});

test("a release can be picked while other trackers are still asked", () => {
  const asked = (...pickable: boolean[]) => listedOf({ status: "ready", asking: ["fern"], releases: pickable.map((one) => ({ pickable: one })) });
  assert.equal(asked(true), "some");
  assert.equal(asked(false), "loading", "one to pick may still come");
});

test("a list shows ten by score, the held and the recommended among them where their scores put them", () => {
  const rows = [...Array(30)].map((_, at) => ({ score: at, held: at === 2, recommended: at === 20 }));
  const shown = topRows(rows).map((row) => row.score);
  assert.deepEqual(shown, [29, 28, 27, 26, 25, 24, 23, 22, 20, 2]);
  const tied = ["a", "b"].map((name) => ({ name, score: 5, held: false, recommended: false }));
  assert.deepEqual(topRows(tied).map((row) => row.name), ["a", "b"]);
  assert.equal(topRows(rows, true).length, 30);
  const picked = rows.map((row) => ({ ...row, picked: row.score === 4 }));
  assert.ok(topRows(picked).some((row) => row.picked), "a later tracker's releases never push the picked one out");
});

test("a second click unchooses, and one on another row moves the choice", () => {
  const [a, b] = [{ name: "a" }, { name: "b" }];
  assert.equal(clicked(a, undefined), a);
  assert.equal(clicked(b, "a"), b);
  assert.equal(clicked(a, "a"), undefined);
});

test("with none recommended, the reason is that of the release that came closest", () => {
  const row = (ruled_out: string | null, reason?: string, best = false) => ({ best, ruled_out, reason: reason ? "not_upgrade" : null, compared: reason ? [{ better: false, reason }] : [] }) as unknown as ListedRelease;
  const short = row("Not better", "score_short");
  const picked = row("Not better", "picked");
  const seeders = row("Few seeders");
  const running = { ...short, ruled_out: "Running", reason: null } as ListedRelease;
  for (const [name, rows, why] of [
    ["one recommended", [row(null, undefined, true), short], undefined],
    ["no rows", [], undefined],
    ["one reason", [picked, picked], "picked"],
    ["the best ranked of two", [short, picked], "score_short"],
    ["one a rule refuses comes after", [seeders, short], "score_short"],
    ["only refused by rules", [seeders, row("Outside the profile")], "Few seeders"],
    ["one that runs", [running], "Running"],
    ["none ruled out", [row(null)], null],
  ] as const) {
    const found = noneRecommended([...rows]);
    assert.equal(found && typeof found === "object" ? found.reason : found, why, name);
  }
});

test("a whole season lists season packs only, and says single episodes were left out", () => {
  const list = { releases: [{ pack: true }, { pack: false }] as ListedRelease[] };
  assert.deepEqual(packsOnly(list, { season: 13 }), { releases: [{ pack: true }], singles: true });
  assert.equal(packsOnly(list, { season: 13, episode: 2 }).releases.length, 2);
  assert.equal(packsOnly(list, {}).singles, false);
});
