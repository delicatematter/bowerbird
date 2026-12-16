// node --test scripts/
// BEHAVIORS.md 3.8: a built-in Tracker is added by picking its name and giving its key.
import assert from "node:assert/strict";
import { test } from "node:test";
import { newTracker, offeredScripts } from "../src/tracker-add.ts";
import type { ListedScript } from "../src/types.ts";

const script = (id: string, name: string | null, access: string[] = []) =>
  ({ id, name, access, origin: "builtin", url: `https://${id}.example`, rate_limit: { calls: "10/m", burst: 5 }, sign_in: [] }) as unknown as ListedScript;

const scripts = [script("one", "Tracker One", ["api_key"]), script("two", "Tracker Two", ["user", "password"]), script("raw", null)];

test("each named script no Tracker uses is offered by its name", () => {
  assert.deepEqual(
    offeredScripts(scripts, []).map((s) => s.name),
    ["Tracker One", "Tracker Two"],
  );
});

test("a script a Tracker uses, by its id or as its script, is no longer offered", () => {
  const offered = (items: { id: string; item: unknown }[]) => offeredScripts(scripts, items).map((s) => s.id);
  assert.deepEqual(offered([{ id: "one", item: {} }]), ["two"]);
  assert.deepEqual(offered([{ id: "my-td", item: { script: "two" } }]), ["one"]);
});

test("a picked script becomes a Tracker at its address with each key left to fill in", () => {
  assert.deepEqual(newTracker(scripts[1] as ListedScript), {
    script: "two",
    site: { url: "https://two.example", access: { user: "", password: "" } },
  });
});
