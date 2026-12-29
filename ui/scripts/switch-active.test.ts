// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { choicesOf, leadWords, missingWords, qualityWords, rowsNow } from "../src/switch-active.ts";
import type { HeldQuality, UnmetTitle } from "../src/types.ts";
import { numbersIn } from "./numbers-in.ts";

const held = (resolution: HeldQuality["resolution"], modifier: HeldQuality["modifier"] = null, pre_release: HeldQuality["pre_release"] = null): HeldQuality => ({ resolution, modifier, pre_release, no_resolution: null });

const row = (over: Partial<UnmetTitle>): UnmetTitle => ({
  title_id: "title_a",
  kind: "film",
  name: "Aliens",
  year: 1986,
  profile_id: "1080p-compressed",
  qualities: [held("720p")],
  quality_met: false,
  bytes: 1,
  target_resolution: "1080p",
  target_remux_only: false,
  target_bytes: 2,
  ...over,
});

test("a remux is said only where the level is Remux only", () => {
  const cases: [HeldQuality[], UnmetTitle["target_resolution"], boolean, string, string][] = [
    [[held("720p")], "1080p", false, "720p", "1080p"],
    [[held("480p"), held("720p")], "1080p", false, "480p and 720p", "1080p"],
    [[held("1080p"), held("1080p", "remux")], "2160p", true, "1080p and 1080p remux", "2160p remux only"],
    [[held("1080p")], "1080p", true, "1080p", "1080p remux only"],
    [[held("576p", "disc")], "sd", false, "576p", "SD"],
    [[held("1080p", null, "cam")], "1080p", false, "1080p CAM", "1080p"],
    [[held(null)], "1080p", false, "Unread", "1080p"],
    [[{ ...held(null), no_resolution: "unreadable" }], "1080p", false, "Unreadable", "1080p"],
  ];
  for (const [qualities, target_resolution, target_remux_only, yours, target] of cases)
    assert.deepEqual(qualityWords(row({ qualities, target_resolution, target_remux_only })), { yours, target });
});

test("a title judged since the list was read replaces its row, or leaves it once it meets its profile", () => {
  const plan = { titles: 9, missing_titles: 0, unmet: [row({}), row({ title_id: "title_b", bytes: 48 })] };
  const now = (at: number, again?: UnmetTitle) => rowsNow(plan, 10, new Map([["title_b", { at, row: again }]]));
  assert.deepEqual(now(20, row({ title_id: "title_b", bytes: 3 })).map((one) => one.bytes), [1, 3]);
  assert.deepEqual(now(20).map((one) => one.title_id), ["title_a"]);
  assert.deepEqual(now(5), plan.unmet);
});

test("every line and button counts titles, and the third button counts nothing", () => {
  const rows = [row({}), row({ title_id: "title_b", kind: "show" })];
  assert.deepEqual(choicesOf(rows).map(({ upgrades, words, button }) => [upgrades, numbersIn(words), numbersIn(button)]), [
    ["queue", ["2"], ["2"]],
    ["lock", ["2"], ["2"]],
    ["skip", [], []],
  ]);
  assert.deepEqual(numbersIn(leadWords(2, 650)), ["2", "650"]);
  assert.deepEqual(numbersIn(leadWords(0, 650)), ["650"]);
  assert.equal(missingWords(0), undefined);
});
