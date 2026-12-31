// pnpm check
// BEHAVIORS.md 9.4: each kind of field a Settings page edits waits in the Draft, and Save sends it in one
// settings_save. Keys are real ones; the server side is `an_agent_changes_each_config_kind_over_mcp_and_a_mistake_names_its_field`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { chosen, draftAnew, draftItem, itemChanges, itemsLeft, draftRead, readLeft, draftSetting, fromText, rowAdded, rowRemoved, rowSet, saveInput, settingChanges, withEdit, type ItemsDraft, type SettingsDraft } from "../src/draft.ts";
import { lastWins } from "../src/settings-save.ts";
import { withAt } from "../src/tree.ts";
import type { Field } from "../src/types.ts";

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, ...more }) as Field;

const settings = (draft: SettingsDraft) => saveInput(draft, {}, {});
const items = (draft: ItemsDraft) => saveInput({}, draft, {});

test("an item edit drafts its item whole, and editing it back drafts nothing", () => {
  const tracker = { url: "https://tracker.example/", adapter: "made-up", feed: true };
  const off = draftItem({}, "tracker", "made-up", withAt(tracker, "feed", false), tracker);
  assert.deepEqual(items(off).config, [{ kind: "tracker", id: "made-up", item: { ...tracker, feed: false }, was: tracker }]);
  assert.deepEqual(items(draftItem(off, "tracker", "made-up", tracker, tracker)).config, []);
  // The sync took its file away while its form was open: a save writes a new one, with nothing it was.
  assert.deepEqual(items(draftAnew(off, "tracker", "made-up")).config, [{ kind: "tracker", id: "made-up", item: withAt(tracker, "feed", false) }]);
});

test("a draft is saved as an edit of the item it began on, whatever was saved since", () => {
  const read = { enabled: true, feed: true };
  const mine = draftItem({}, "tracker", "one", { enabled: true, feed: false }, read);
  const more = draftItem(mine, "tracker", "one", { enabled: true, feed: false, rss: 1 }, { enabled: false, feed: true });
  assert.deepEqual(items(more).config[0].was, read);
  // Edited again while `mine` was being saved: what is left is an edit of `mine`.
  assert.deepEqual(items(itemsLeft(more, mine)).config[0].was, { enabled: true, feed: false });
  assert.deepEqual(itemsLeft(mine, mine), {});
});

test("a new item renamed as it is typed leaves nothing under its old name", () => {
  const typed = draftItem({}, "tracker", "o", { enabled: true }, undefined);
  assert.deepEqual(draftItem(typed, "tracker", "o", null, null), {});
  assert.deepEqual(items(typed).config, [{ kind: "tracker", id: "o", item: { enabled: true } }]);
});

test("an item edit counts one change per row it marks; a new item counts one", () => {
  const library = { watch_for_changes: true, theme: "a", media_paths: [] };
  const two = draftItem({}, "library", "library", { ...library, watch_for_changes: false, theme: "b" }, library);
  assert.equal(itemChanges(two["library/library"]), 2);
  assert.equal(itemChanges(draftItem({}, "tracker", "new", { adapter: "made-up" }, undefined)["tracker/new"]), 1);
});

test("the count is of rows: the Relay switch's two keys are one, and so is a secret with the setting that names it", () => {
  const off = draftSetting(draftSetting({}, "metadata.films", "tmdb", "relay"), "metadata.shows", "tvdb", "relay");
  assert.equal(settingChanges(off, {}), 1);
  assert.equal(settingChanges(draftSetting({}, "metadata.shows", "relay", "tvdb"), {}), 1);
  assert.equal(settingChanges(draftSetting(off, "tmdb.api_key", "tmdb.api_key", null), { "tmdb.api_key": "typed" }), 2);
  assert.equal(settingChanges(off, { "tmdb.api_key": "typed" }), 2);
});

test("a choice drafts the option picked, and the empty option unsets it", () => {
  const level = field("server.log_level", "choice", { choices: ["debug", "info", "warn", "error", "fatal"], default: "info" });
  const picked = draftSetting({}, level.key, chosen("debug"), "info");
  assert.deepEqual(settings(picked), { values: { "server.log_level": "debug" }, reset: [], was: {}, config: [], secrets: {} });
});

test("a span is sent as typed, trimmed; typed back to the saved value it is no change, and a reset resets", () => {
  const jobs = field("pruning.keep_jobs", "span", { default: "90d" });
  const typed = draftSetting({}, jobs.key, fromText(jobs, " 30d "), "90d");
  assert.deepEqual(settings(typed).values, { "pruning.keep_jobs": "30d" });
  assert.deepEqual(settings(draftSetting(typed, jobs.key, fromText(jobs, "90d"), "90d")).values, {});
  const reset = draftSetting({}, jobs.key, undefined, "30d");
  assert.deepEqual(settings(reset), { values: {}, reset: ["pruning.keep_jobs"], was: {}, config: [], secrets: {} });
});

test("a frequency is sent as typed; emptied, a nullable one is unset", () => {
  const calls = field("tmdb.rate_limit.calls", "frequency", { default: "40/m" });
  assert.deepEqual(settings(draftSetting({}, calls.key, fromText(calls, "10/m"), "40/m")).values, { "tmdb.rate_limit.calls": "10/m" });
  const quota = field("tmdb.rate_limit.daily", "frequency", { nullable: true });
  assert.equal(fromText(quota, " "), null);
});

test("a size per hour in a new list row drafts the profile whole", () => {
  const level = field("", "group", {
    fields: [field("resolution", "choice", { choices: ["720p", "1080p", "2160p"], required: true }), field("target", "rate", { nullable: true })],
  });
  const target = level.fields[1];
  const profile = { levels: [{ resolution: "720p" }] };
  const added = rowAdded(profile.levels, level);
  assert.deepEqual(added, [{ resolution: "720p" }, { resolution: "720p" }]);
  const levels = rowSet(added, 1, withAt(withAt(added[1], "resolution", chosen("1080p")), "target", fromText(target, "4GB/h")));
  const drafted = draftItem({}, "profile", "mine", { ...profile, levels }, profile);
  assert.deepEqual(items(drafted).config, [
    { kind: "profile", id: "mine", item: { levels: [{ resolution: "720p" }, { resolution: "1080p", target: "4GB/h" }] }, was: profile },
  ]);
});

test("a list row added, filled in and removed again is no change", () => {
  const mapping = field("", "group", { fields: [field("path_in_client", "text", { required: true }), field("path_in_bowerbird", "text", { required: true })] });
  const key = "qbittorrent.path_mappings";
  const added = rowAdded([], mapping);
  assert.deepEqual(added, [{ path_in_client: "", path_in_bowerbird: "" }]);
  const filled = rowSet(added, 0, { path_in_client: "/downloads", path_in_bowerbird: "/media/downloads" });
  const draft = draftSetting({}, key, filled, []);
  assert.deepEqual(settings(draft).values, { [key]: [{ path_in_client: "/downloads", path_in_bowerbird: "/media/downloads" }] });
  assert.deepEqual(settings(draftSetting(draft, key, rowRemoved(filled, 0), [])).values, {});
});

test("a key under a drafted group joins the group, and the group drafted again replaces its keys", () => {
  const group = draftSetting({}, "tmdb.rate_limit", { calls: "40/m", at_once: 20 }, null);
  const inside = draftSetting(group, "tmdb.rate_limit.at_once", 5, 20);
  assert.deepEqual(settings(inside).values, { "tmdb.rate_limit": { calls: "40/m", at_once: 5 } });
  const keys = draftSetting({}, "tmdb.rate_limit.at_once", 5, 20);
  assert.deepEqual(Object.keys(draftSetting(keys, "tmdb.rate_limit", null, { calls: "40/m", at_once: 20 })), ["tmdb.rate_limit"]);
});

test("a number typed as words stays words", () => {
  const pages = field("max_pages", "integer", { minimum: 1, default: 3 });
  assert.equal(fromText(pages, " 5 "), 5);
  assert.equal(fromText(pages, "five"), "five");
  assert.equal(fromText(pages, ""), null);
});

test("a save names what each setting read when its edits began, whatever was saved since", () => {
  const key = "engine.min_seeders";
  const began = draftRead({}, key, 2, 1);
  const more = draftRead(began, key, 3, 5);
  assert.deepEqual(saveInput({ [key]: 3 }, {}, {}, more).was, { [key]: 1 });
  assert.deepEqual(draftRead(more, key, 5, 5), {}, "back at what is saved, nothing is drafted");
  assert.deepEqual(draftRead({}, key, undefined, 5), { [key]: 5 }, "a reset");
  assert.deepEqual(draftRead({}, key, 2, undefined), { [key]: null }, "a key that was unset");
  assert.deepEqual(draftRead({ [key]: null }, key, 3, 5), { [key]: null }, "unset when its edits began");
  assert.deepEqual(readLeft({ [key]: 1, "pruning.keep_jobs": 7 }, { [key]: 2 }), { "pruning.keep_jobs": 7 }, "edited while a save of another was out");
  const group = draftRead(draftRead({}, "tmdb.rate_limit.at_once", 5, 20), "tmdb.rate_limit", null, { at_once: 20 });
  assert.deepEqual(group, { "tmdb.rate_limit": { at_once: 20 } }, "the group stands for its keys");
  assert.equal(draftRead(group, "tmdb.rate_limit.at_once", 5, 20), group);
});

test("a key the stored item leaves out is left out again once it reads as before", () => {
  const on = field("cross.enabled", "switch");
  const fields = [
    field("feed", "switch", { default: true }),
    field("pages", "integer", { default: 3 }),
    field("cross", "group", { fields: [on, field("cross.partly", "switch")] }),
    field("limit", "group", { nullable: true, fields: [field("limit.at_once", "integer", { default: 20 })] }),
    field("*", "secret"),
  ];
  type Edit = [key: string, value: unknown];
  const edited = (original: unknown, ...edits: Edit[]) => edits.reduce((item, [key, value]) => withEdit(fields, item, original, key, value), original);
  const bare = { adapter: "made-up" };
  const rows: [string, unknown, Edit[], unknown][] = [
    ["a Switch on by default, off", bare, [["feed", false]], { ...bare, feed: false }],
    ["and on again", bare, [["feed", false], ["feed", true]], bare],
    ["a number typed back to its default", bare, [["pages", 35], ["pages", 3]], bare],
    ["a Switch with no default, in a group left out", bare, [["cross.enabled", true], ["cross.enabled", false]], bare],
    ["one of two in it", bare, [["cross.enabled", true], ["cross.partly", true], ["cross.enabled", false]], { ...bare, cross: { enabled: false, partly: true } }],
    ["both of them", bare, [["cross.enabled", true], ["cross.partly", true], ["cross.enabled", false], ["cross.partly", false]], bare],
    ["a group that takes null, once set, stays", bare, [["limit", { at_once: 5 }], ["limit.at_once", 20]], { ...bare, limit: { at_once: 20 } }],
    ["null is unset, not the default", bare, [["pages", null]], { ...bare, pages: null }],
    ["a stored default stays", { feed: true }, [["feed", false], ["feed", true]], { feed: true }],
    ["and can be reset", { feed: true }, [["feed", undefined]], {}],
    ["a key no field names", bare, [["api_key", ""]], { ...bare, api_key: "" }],
  ];
  for (const [name, original, edits, item] of rows) assert.deepEqual(edited(original, ...edits), item, name);
  assert.deepEqual(withEdit(fields, bare, undefined, "feed", true), { ...bare, feed: true }, "a new item has nothing to go back to");
});

test("of many quick changes the first is sent at once and then the last, each over what was stored", async () => {
  const sent: [string, string][] = [];
  const settled: number[] = [];
  let fail = false;
  const send = async (value: string, was: string) => {
    sent.push([value, was]);
    await Promise.resolve();
    if (fail) throw new Error("refused");
  };
  const save = lastWins(send, async () => settled.push(sent.length));
  await Promise.all([save("1", "0"), save("2", "1"), save("3", "2"), save("4", "3")]);
  assert.deepEqual(sent, [["1", "0"], ["4", "1"]]);
  assert.deepEqual(settled, [2], "read back once");
  fail = true;
  const [first] = await Promise.allSettled([save("5", "4"), save("6", "5")]);
  assert.equal(first.status, "rejected");
  assert.equal(sent.length, 3, "one built on a refused one is not sent");
  fail = false;
  await save("7", "4");
  assert.deepEqual(sent.at(-1), ["7", "4"]);
});
