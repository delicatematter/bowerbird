// pnpm check
// BEHAVIORS.md 3.8: a Tracker is added by picking an Adapter and giving what it asks for.
import assert from "node:assert/strict";
import { test } from "node:test";
import { directDraft, directTracker, idsWithSecrets, isUnread, newTracker, newTrackerId, offeredAdapters, renamedSecrets, renamedTracker, secretsOf, switchedAdapter, variableRows, variableValue } from "../src/tracker-add.ts";
import type { Field, ListedAdapter, Variable } from "../src/types.ts";

const secret = (name: string, more: Partial<Variable> = {}): Variable => ({ name, label: name, secret: true, ...more });
const adapter = (id: string, name: string | null, variables: Variable[] = [], url: string | null = `https://${id}.example`) =>
  ({ id, name, variables, url, used_by: [] }) as unknown as ListedAdapter;

const KEY = adapter(
  "key",
  "Key site",
  [
    secret("api_key", { label: "API Key", help: "On the account page." }),
    { name: "key_header", label: "Key header Name", example: "X-Api-Key" },
    { name: "key_in", label: "Key In", choices: ["header", "query"], optional: true },
    { name: "path", label: "Path", default: "api" },
    secret("passkey", { optional: true }),
  ],
  null,
);
const FORM = adapter("form", "Form site", [secret("user"), secret("password")]);

const FIELDS = [{ key: "url" }, { key: "variables", shape: "map", item: { key: "", shape: "text" } }, { key: "*", shape: "secret" }] as Field[];

test("each named adapter is offered, used or not", () => {
  const used = { ...FORM, used_by: ["mine"] };
  assert.deepEqual(offeredAdapters([KEY, used, adapter("raw", null)]), [KEY, used]);
});

test("a picked adapter becomes a tracker at its address with each secret it needs left to fill in", () => {
  assert.deepEqual(newTracker(FORM), { adapter: "form", url: "https://form.example", user: "", password: "" });
  assert.deepEqual(newTracker(KEY, "Mine"), { adapter: "key", name: "Mine", url: "", api_key: "" });
});

test("a tracker has a row for each variable, then one for each value its adapter no longer reads", () => {
  const item = { adapter: "key", enabled: true, variables: { path: "v2", zone: "UTC" }, cookie: "tracker.key.cookie" };
  assert.deepEqual(
    variableRows(FIELDS, KEY.variables, item).map(({ field, label, help }) => [field.key, field.shape, field.required, field.default, label, help]),
    [
      ["api_key", "secret", true, undefined, "API Key", "On the account page."],
      ["variables.key_header", "text", true, null, "Key header Name", undefined],
      ["variables.key_in", "choice", false, null, "Key In", undefined],
      ["variables.path", "text", true, "api", "Path", undefined],
      ["passkey", "secret", false, undefined, "passkey", undefined],
      ["cookie", "secret", false, undefined, undefined, undefined],
      ["variables.zone", "text", false, undefined, undefined, undefined],
    ],
  );
});

test("what the site says by itself has no row, a stored value of it neither", () => {
  const found = { name: "film_by", label: "Search Films By", found: true, default: "Name" };
  const rows = variableRows(FIELDS, [found, ...KEY.variables], { adapter: "key", variables: { film_by: "IMDb id" } });
  assert.ok(rows.every(({ field }) => field.key !== "variables.film_by"));
});

test("only a value the adapter does not name is unread", () => {
  assert.deepEqual(["url", "adapter", "remove_seeded.enabled", "rate_limit.calls", "api_key", "variables.path", "cookie", "variables.api_key"].filter((key) => isUnread(key, KEY.variables)), ["cookie", "variables.api_key"]);
});

test("a removed tracker's id is not given again while its secret is kept", () => {
  assert.equal(newTrackerId("", "key", idsWithSecrets(["tracker.key.api_key", "tmdb.api_key"])), "key-2");
});

test("a variable emptied is left out, a secret it needs is not", () => {
  const written = (key: string, value: unknown) => variableValue(key, value, KEY.variables);
  assert.equal(written("variables.path", ""), undefined);
  assert.equal(written("variables.key_in", null), undefined);
  assert.equal(written("passkey", ""), undefined);
  assert.equal(written("api_key", ""), "");
  assert.equal(written("variables.path", "v2"), "v2");
  const keyless = [{ ...secret("api_key"), optional: true }];
  assert.deepEqual([null, ""].map((value) => variableValue("api_key", value, keyless)), [undefined, ""], "none, and one to come");
});

test("a switched tracker keeps what both adapters ask for, and drops the rest", () => {
  const saved = { adapter: "key", name: "Mine", url: "https://a.example", api_key: "tracker.a.api_key", variables: { path: "v2", key_header: "X-Key" } };
  const copy = adapter("copy", "Copy", [secret("api_key"), secret("extra"), { name: "path", label: "Path", default: "api" }]);
  assert.deepEqual(switchedAdapter(saved, copy), {
    adapter: "copy", name: "Mine", url: "https://a.example", api_key: "tracker.a.api_key", extra: "", variables: { path: "v2" },
  });
  assert.deepEqual(switchedAdapter(saved, FORM), { adapter: "form", name: "Mine", url: "https://a.example", user: "", password: "" });
});

test("switching away and back in one draft brings the saved values back", () => {
  const saved = { adapter: "key", url: "https://a.example", api_key: "tracker.a.api_key", variables: { key_header: "X-Key" } };
  assert.deepEqual(switchedAdapter(switchedAdapter(saved, FORM, saved), KEY, saved), saved);
});

test("a new tracker's id is its name's, else its adapter's, and never one in use", () => {
  assert.equal(newTrackerId("Café tracker (HD)", "key", []), "cafe-tracker-hd");
  assert.equal(newTrackerId("", "key", []), "key");
  assert.equal(newTrackerId("日本", "key", ["key", "key-2"]), "key-3");
  assert.equal(newTrackerId("New", "key", []), "new-2");
});

test("a tracker named after its secrets were typed takes them along", () => {
  const item = { adapter: "key", api_key: "tracker.key.api_key", passkey: "tracker.other.passkey" };
  assert.deepEqual(renamedTracker(item, "key", "mine"), { adapter: "key", api_key: "tracker.mine.api_key", passkey: "tracker.other.passkey" });
  assert.deepEqual(renamedSecrets({ "tracker.key.api_key": "typed", "tracker.key-2.api_key": "other" }, "key", "mine"), [
    { from: "tracker.key.api_key", to: "tracker.mine.api_key", value: "typed" },
  ]);
});

test("a test of a tracker takes the typed secrets it names, and no other", () => {
  const item = { adapter: "quay", api_key: "tracker.quay.api_key" };
  assert.deepEqual(secretsOf(item, { "tracker.quay.api_key": "k", "tracker.quay.cookie": "c" }), { "tracker.quay.api_key": "k" });
});

test("a key Prowlarr has for the site is taken from there, and any other is left to type", () => {
  const from = { prowlarr: 3 };
  const both = adapter("both", "Both", [secret("api_key"), secret("rss_key")], null);
  const direct = { adapter: "both", url: "https://mine.example/", keys: ["api_key", "passkey"] };
  const item = { adapter: "both", url: direct.url, rss_key: "" };
  assert.deepEqual(directDraft("mine", {}, both, direct, from), { item: { ...item, api_key: "tracker.mine.api_key" }, secrets: { "tracker.mine.api_key": from } });
  assert.deepEqual(directDraft("mine", {}, both, direct, undefined), { item: { ...item, api_key: "" }, secrets: {} });
});

// BEHAVIORS.md 3.44: a site leaves Prowlarr as the same tracker, and Prowlarr's key is not sent to it.
test("a tracker taken off Prowlarr keeps what the person set and asks for the site's own keys", () => {
  const held = { adapter: "torznab", name: "Mine", url: "http://127.0.0.1:9696/3/", prowlarr: 3, api_key: "tracker.mine.api_key", variables: { path: "api" }, remove_seeded: { enabled: true }, film_points: 7, enabled: false };
  const kept = { name: "Mine", remove_seeded: { enabled: true }, film_points: 7, enabled: false };
  const direct = { adapter: "key", url: "https://mine.example/", variables: { path: "v2" } };
  assert.deepEqual(directTracker(held, KEY, direct), { ...kept, ...direct, api_key: "" });
  const keyless = adapter("torznab", "Torznab", [secret("api_key", { optional: true })], null);
  assert.deepEqual(directTracker(held, keyless, { adapter: "torznab", url: "https://mine.example/" }), { ...kept, adapter: "torznab", url: "https://mine.example/", api_key: "" });
  // The save that names it anew still says which feed it was.
  const feed = adapter("rss", "RSS Feed", [], null);
  assert.deepEqual(directTracker(held, feed, { adapter: "rss", url: "https://mine.example/" }), { ...kept, adapter: "rss", url: "https://mine.example/", prowlarr_feed: "Mine" });
});
