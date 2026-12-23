// pnpm check
// A Tracker page's Seeding section, as it edits the Tracker in the Draft (#1230).
import assert from "node:assert/strict";
import { test } from "node:test";
import { checked, needsCondition, withChecked, withEnabled } from "../src/seeding-rule.ts";
import { at, withAt } from "../src/tree.ts";

const tracker = { adapter: "lanternhall", url: "https://lantern.example" };
const seed = (item: unknown, next: unknown) => withAt(item, "seeding", next);

test("checking and then unchecking seeding.ratio leaves the item without the key", () => {
  const on = seed(tracker, withEnabled(undefined, true));
  const checkedOn = seed(on, withChecked(at(on, "seeding"), "ratio", true));
  assert.ok(checked(at(checkedOn, "seeding"), "ratio"));
  const off = seed(checkedOn, withChecked(at(checkedOn, "seeding"), "ratio", false));
  assert.deepEqual(off, { ...tracker, seeding: { enabled: true } });
});

test("checking keeps a value already there", () => {
  assert.deepEqual(withChecked({ enabled: true, ratio: 2 }, "ratio", true), { enabled: true, ratio: 2 });
});

test("turning seeding.enabled off keeps ratio and seed_time", () => {
  const item = { ...tracker, seeding: { enabled: true, ratio: 2, seed_time: "5d", remove_when: "all" } };
  const off = seed(item, withEnabled(item.seeding, false));
  assert.deepEqual(at(off, "seeding"), { enabled: false, ratio: 2, seed_time: "5d", remove_when: "all" });
});

test("turning seeding.enabled on and off again leaves no rule", () => {
  const on = seed(tracker, withEnabled(undefined, true));
  assert.deepEqual(seed(on, withEnabled(at(on, "seeding"), false)), tracker);
});

test("Managed needs a condition with a value", () => {
  assert.ok(needsCondition({ enabled: true }));
  assert.ok(needsCondition({ enabled: true, ratio: null }));
  assert.ok(!needsCondition({ enabled: true, seed_time: "0s" }));
  assert.ok(!needsCondition({ enabled: false }));
  assert.ok(!needsCondition(undefined));
});
