// pnpm check
// BEHAVIORS.md 3.8: a built-in Tracker is added by picking its name and giving its key.
import assert from "node:assert/strict";
import { test } from "node:test";
import { newTracker, offeredAdapters, signInFields, switchedAdapter } from "../src/tracker-add.ts";
import type { Field, ListedAdapter } from "../src/types.ts";

const adapter = (id: string, name: string | null, access: string[] = []) =>
  ({ id, name, access, origin: "builtin", url: `https://${id}.example`, rate_limit: { calls: "10/m", burst: 5 }, sign_in: [] }) as unknown as ListedAdapter;

const adapters = [adapter("one", "Tracker One", ["api_key"]), adapter("two", "Tracker Two", ["user", "password"]), adapter("raw", null)];

test("each named Adapter no Tracker uses is offered by its name", () => {
  assert.deepEqual(
    offeredAdapters(adapters, []).map((s) => s.name),
    ["Tracker One", "Tracker Two"],
  );
});

test("an Adapter a Tracker uses, by its id or as its adapter, is no longer offered", () => {
  const offered = (items: { id: string; item: unknown }[]) => offeredAdapters(adapters, items).map((s) => s.id);
  assert.deepEqual(offered([{ id: "one", item: {} }]), ["two"]);
  assert.deepEqual(offered([{ id: "my-td", item: { adapter: "two" } }]), ["one"]);
});

test("a picked Adapter becomes a Tracker at its address with each key left to fill in", () => {
  assert.deepEqual(newTracker(adapters[1] as ListedAdapter), {
    adapter: "two",
    site: { url: "https://two.example" }, user: "", password: "",
  });
});

// #1819. Mutation: every name left empty on a switch: this fails.
test("a switched Tracker keeps the Secret of each name both Adapters read, and drops the rest", () => {
  const saved = { adapter: "two", site: { url: "https://two.example" }, user: "tracker.two.user", password: "tracker.two.password" };
  const copy = adapter("td-copy", "Tracker Two copy", ["user", "password", "passkey"]);
  assert.deepEqual(switchedAdapter(saved, copy), {
    adapter: "td-copy",
    site: { url: "https://two.example" }, user: "tracker.two.user", password: "tracker.two.password", passkey: "",
  });
  assert.deepEqual(switchedAdapter(saved, adapters[0] as ListedAdapter), { adapter: "one", site: { url: "https://two.example" }, api_key: "" });
});

// Mutation: `saved` ignored: this fails.
test("switching away and back in one draft brings the saved Secrets back", () => {
  const saved = { adapter: "two", site: { url: "https://two.example" }, user: "tracker.two.user", password: "tracker.two.password" };
  const away = switchedAdapter(saved, adapters[0] as ListedAdapter, saved);
  assert.deepEqual(switchedAdapter(away, adapters[1] as ListedAdapter, saved), { ...saved, adapter: "two" });
});

test("a Tracker's rows are the Adapter's names, required, then a value the Adapter no longer reads", () => {
  const fields = [{ key: "site" }, { key: "*", shape: "secret" }] as Field[];
  const item = { adapter: "two", site: {}, cookie: "tracker.two.cookie", user: "tracker.two.user" };
  assert.deepEqual(
    signInFields(fields, ["user", "password"], item).map((field) => [field.key, field.shape, field.required]),
    [
      ["user", "secret", true],
      ["password", "secret", true],
      ["cookie", "secret", false],
    ],
  );
});
