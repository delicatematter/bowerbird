// How a form's conditions are edited, and how setup brings Radarr's and Sonarr's rules in. Run by scripts/run.ts under node --test, from pnpm check.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Automation, AutomationOf } from "../src/automations.ts";
import { newItemId, tagFactsFor, testsOf, valueOf, valueWord, withFact } from "../src/conditions.ts";
import { NO_ARR, automationsSave, automationsShown } from "../src/setup-arr.ts";
import type { SourceFound } from "../src/types.ts";

test("a new item's id is taken by no other, nor by the add page", () => {
  assert.equal(newItemId("Kids", ["kids", "kids-2"], "automation"), "kids-3");
  assert.equal(newItemId("New", [], "automation"), "new-2");
  assert.equal(newItemId("子供", [], "automation"), "automation");
});

test("a language or country is kept as its code and read as its name", () => {
  assert.equal(valueOf("original_language", " japanese "), "ja");
  assert.equal(valueOf("country", "Norway"), "NO");
  assert.equal(valueOf("genre", " Science  Fiction"), "Science Fiction");
  assert.equal(valueWord("original_language", "ja"), "Japanese");
  assert.equal(valueWord("country", "NO"), "Norway");
  assert.equal(valueWord("show_type", "talk_show"), "Talk show");
  assert.equal(valueWord("size_gb", "40"), "40 GB");
  assert.equal(valueWord("size_gb", valueOf("size_gb", "1.5", "TB")), "1.5 TB");
  assert.equal(valueOf("size_gb", "500", "MB"), "0.5");
  assert.equal(valueOf("size_gb", "a lot"), "a lot");
});

test("another fact keeps the test and values it takes too, and no others", () => {
  const genre = { fact: "genre", test: "contains", values: ["Anim"] };
  assert.deepEqual(withFact(genre, "keyword"), { ...genre, fact: "keyword" });
  assert.deepEqual(withFact(genre, "year"), { fact: "year", test: "is", values: [] });
  assert.deepEqual(withFact({ fact: "status", test: "is", values: ["ended"] }, "show_type").values, []);
  assert.equal(testsOf("genre").includes("from"), false);
});

const theirs = (name: string): Automation => ({ name, enabled: true, priority: 0, triggers: ["title.metadata_refreshed"], conditions: [{ fact: "genre", test: "is", values: [name] }], actions: { tag_add: [name] } });
const held = (id: string, priority: number, automation = theirs(id)): AutomationOf => ({ id, automation: { ...automation, priority } });

test("a fact of what is held takes no test that would hold where it is not known", () => {
  assert.deepEqual(testsOf("wanted"), ["is"]);
  assert.deepEqual(testsOf("days_since_played"), ["is", "from", "to"]);
  assert.deepEqual(withFact({ fact: "wanted", test: "is", values: ["yes"] }, "size_gb").values, []);
  assert.deepEqual(withFact({ fact: "days_since_played", test: "from", values: ["365"] }, "days_since_added"), { fact: "days_since_added", test: "from", values: ["365"] });
});

test("setup brings each ticked rule in as an automation of its own after the others, never one left out, and keeps what a person changed since", () => {
  const found = {
    radarr: { automations: [{ automation: theirs("a") }, { automation: theirs("b") }, { automation: theirs("big"), left_out: "quality_profile" }] } as unknown as SourceFound,
    sonarr: { automations: [{ automation: theirs("a") }] } as unknown as SourceFound,
  };
  const others = [held("kids", 3)];
  assert.deepEqual(
    automationsSave(NO_ARR, found, others).map(({ id, item }) => [id, (item as Automation).priority, (item as Automation).name]),
    [["radarr-a", 4, "a"], ["radarr-b", 5, "b"], ["sonarr-a", 6, "a"]],
  );

  // Run again, with one edited since and one deleted.
  const since = [...others, held("radarr-a", 4, theirs("mine")), held("sonarr-a", 6)];
  assert.deepEqual(automationsSave(NO_ARR, found, since, found), []);
  const ticked = automationsShown(NO_ARR, found, since, "radarr", found).map((one) => one.ticked);
  assert.deepEqual(ticked, [true, false, false]);
  const again = automationsSave({ rules: { radarr: { a: false, b: true } } }, found, since, found);
  assert.deepEqual(again.map(({ id, item }) => [id, (item as Automation | null)?.priority]), [["radarr-a", undefined], ["radarr-b", 7]]);
});

test("two of their rules of one name each keep an id of their own", () => {
  const found = { radarr: { automations: [{ automation: theirs("Kids") }, { automation: theirs("kids") }] } as unknown as SourceFound, sonarr: null };
  assert.deepEqual(automationsSave(NO_ARR, found, []).map(({ id }) => id), ["radarr-kids", "radarr-kids-2"]);
});

test("Add tag offers the facts that fit what is typed and are not added yet", () => {
  const offered = (typed: string, held: string[] = []) => tagFactsFor(typed, held).map((one) => one.fact);
  assert.equal(offered("").length, 9);
  assert.deepEqual(offered("K"), ["kind", "keyword"]);
  assert.deepEqual(offered("language"), ["original_language"]);
  assert.deepEqual(offered("its-genre"), ["genre"]);
  assert.deepEqual(offered("k", ["kind"]), ["keyword"]);
  assert.deepEqual(offered("heist"), []);
});
