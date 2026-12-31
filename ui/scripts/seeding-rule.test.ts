// pnpm check
// A Tracker page's section Remove seeded downloads, as it edits the Tracker in the Draft.
import assert from "node:assert/strict";
import { test } from "node:test";
import { checked, needsCondition, withChecked, withEnabled } from "../src/seeding-rule.ts";
import { at, withAt } from "../src/tree.ts";

const tracker = { adapter: "lanternhall", url: "https://lantern.example" };
const seed = (item: unknown, next: unknown) => withAt(item, "remove_seeded", next);

test("checking and then unchecking remove_seeded.ratio leaves the item without the key", () => {
  const on = seed(tracker, withEnabled(undefined, true));
  const checkedOn = seed(on, withChecked(at(on, "remove_seeded"), "ratio", true));
  assert.ok(checked(at(checkedOn, "remove_seeded"), "ratio"));
  const off = seed(checkedOn, withChecked(at(checkedOn, "remove_seeded"), "ratio", false));
  assert.deepEqual(off, { ...tracker, remove_seeded: { enabled: true } });
});

test("checking keeps a value already there", () => {
  assert.deepEqual(withChecked({ enabled: true, ratio: 2 }, "ratio", true), { enabled: true, ratio: 2 });
});

test("turning remove_seeded.enabled off keeps ratio and seed_time", () => {
  const item = { ...tracker, remove_seeded: { enabled: true, ratio: 2, seed_time: "5d", remove_when: "all" } };
  const off = seed(item, withEnabled(item.remove_seeded, false));
  assert.deepEqual(at(off, "remove_seeded"), { enabled: false, ratio: 2, seed_time: "5d", remove_when: "all" });
});

test("turning remove_seeded.enabled on and off again leaves no rule", () => {
  const on = seed(tracker, withEnabled(undefined, true));
  assert.deepEqual(seed(on, withEnabled(at(on, "remove_seeded"), false)), tracker);
});

test("Managed needs a condition with a value", () => {
  assert.ok(needsCondition({ enabled: true }));
  assert.ok(needsCondition({ enabled: true, ratio: null }));
  assert.ok(!needsCondition({ enabled: true, seed_time: "0s" }));
  assert.ok(!needsCondition({ enabled: false }));
  assert.ok(!needsCondition(undefined));
});
