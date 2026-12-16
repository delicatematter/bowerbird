// node --test scripts/
// A Tracker page's Seeding section, as it edits the Tracker in the Draft (#1230).
import assert from "node:assert/strict";
import { test } from "node:test";
import { checked, needsCondition, withChecked, withManaged } from "../src/seeding-rule.ts";
import { at, withAt } from "../src/tree.ts";

const tracker = { script: "lanternhall", site: { url: "https://lantern.example" } };
const seed = (item: unknown, next: unknown) => withAt(item, "seeding", next);

test("checking and then unchecking seeding.ratio leaves the item without the key", () => {
  const on = seed(tracker, withManaged(undefined, true));
  const checkedOn = seed(on, withChecked(at(on, "seeding"), "ratio", true));
  assert.ok(checked(at(checkedOn, "seeding"), "ratio"));
  const off = seed(checkedOn, withChecked(at(checkedOn, "seeding"), "ratio", false));
  assert.deepEqual(off, { ...tracker, seeding: { managed: true } });
});

test("checking keeps a value already there", () => {
  assert.deepEqual(withChecked({ managed: true, ratio: 2 }, "ratio", true), { managed: true, ratio: 2 });
});

test("turning seeding.managed off keeps ratio and seed_time", () => {
  const item = { ...tracker, seeding: { managed: true, ratio: 2, seed_time: "5d", remove_when: "all" } };
  const off = seed(item, withManaged(item.seeding, false));
  assert.deepEqual(at(off, "seeding"), { managed: false, ratio: 2, seed_time: "5d", remove_when: "all" });
});

test("turning seeding.managed on and off again leaves no rule", () => {
  const on = seed(tracker, withManaged(undefined, true));
  assert.deepEqual(seed(on, withManaged(at(on, "seeding"), false)), tracker);
});

test("Managed needs a condition with a value", () => {
  assert.ok(needsCondition({ managed: true }));
  assert.ok(needsCondition({ managed: true, ratio: null }));
  assert.ok(!needsCondition({ managed: true, seed_time: "0s" }));
  assert.ok(!needsCondition({ managed: false }));
  assert.ok(!needsCondition(undefined));
});
