// How the pages of Tag rules order, edit and preview them. Run by scripts/run.ts under node --test, from pnpm check. BEHAVIORS 5.50, 8.7.
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_ARR, ruleSetsSave, ruleTicked } from "../src/setup-arr.ts";
import {
  changedRules,
  filled,
  inOrder,
  isWhole,
  matchedBy,
  movedSets,
  newSetId,
  previewOrder,
  probeOf,
  setChanges,
  setFile,
  setFrom,
  testsOf,
  valueOf,
  valueWord,
  whyRows,
  withFact,
  type SetOf,
  type TagRule,
} from "../src/tag-rules.ts";
import type { SourceFound } from "../src/types.ts";

const set = (id: string, priority: number, rules: TagRule[] = []): SetOf => ({ id, set: { name: id, enabled: true, priority, rules } });
const rule = (name: string, add = [name]): TagRule => ({ name, conditions: [{ fact: "genre", test: "is", values: [name] }], add });

test("the built-in set stays first, whatever its priority, and never moves", () => {
  const sets = [set("b", 2), set("a", 2), set("built-in", 9), set("c", 1)];
  assert.deepEqual(inOrder(sets).map((one) => one.id), ["built-in", "c", "a", "b"]);
  assert.deepEqual(movedSets(sets, "c", -1), []);
  assert.deepEqual(movedSets(sets, "built-in", 1), []);
  const moved = movedSets(sets, "b", -1);
  assert.deepEqual(inOrder(sets.map((one) => moved.find(({ id }) => id === one.id) ?? one)).map((one) => one.id), ["built-in", "c", "b", "a"]);
});

test("a new set's id is taken by no other, nor by the add page or the built-in set", () => {
  assert.equal(newSetId("Kids", ["kids", "kids-2"]), "kids-3");
  assert.equal(newSetId("New", []), "new-2");
  assert.equal(newSetId("Built-in", []), "built-in-2");
});

test("an edit marks the rules it adds, changes or moves, and counts those it deletes", () => {
  const [a, b, c] = [rule("a"), rule("b"), rule("c")];
  const marked = (now: TagRule[], was: TagRule[]) => changedRules(now, was).rows.map(({ changed }) => changed);
  assert.deepEqual(marked([a, b, c], [a, b, c]), [false, false, false]);
  assert.deepEqual(marked([b, a, c], [a, b, c]), [true, true, false], "moved");
  assert.deepEqual(marked([a, c], [a, b, c]), [false, false], "one deleted above moves none");
  assert.deepEqual(marked([{ ...a, match: "all", remove: [] }], [a]), [false], "what the server fills in is no change");
  const renamed = { ...b, name: "ours" };
  const [first, second] = changedRules([renamed, a], [a, b]).rows;
  assert.deepEqual(first, { was: b, order: 2, changed: true }, "renamed and moved");
  assert.deepEqual(second, { was: a, order: 1, changed: true }, "moved alone");
  const from = { name: "Mine", enabled: true, rules: [a, b, c] };
  assert.equal(setChanges(from, from), 0);
  assert.equal(setChanges({ ...from, name: "Ours", enabled: false, rules: [a, { ...b, add: ["x"] }] }, from), 4);
});

test("a language or country is kept as its code and read as its name", () => {
  assert.equal(valueOf("original_language", " japanese "), "ja");
  assert.equal(valueOf("country", "Norway"), "NO");
  assert.equal(valueOf("genre", " Science  Fiction"), "Science Fiction");
  assert.equal(valueWord("original_language", "ja"), "Japanese");
  assert.equal(valueWord("country", "NO"), "Norway");
  assert.equal(valueWord("show_type", "talk_show"), "Talk show");
});

test("another fact keeps the test and values it takes too, and no others", () => {
  const genre = { fact: "genre", test: "contains", values: ["Anim"] };
  assert.deepEqual(withFact(genre, "keyword"), { ...genre, fact: "keyword" });
  assert.deepEqual(withFact(genre, "year"), { fact: "year", test: "is", values: [] });
  assert.deepEqual(withFact({ fact: "status", test: "is", values: ["ended"] }, "show_type").values, []);
  assert.equal(testsOf("genre").includes("from"), false);
});

test("a rule is whole with a name, full conditions and a Tag change that does not undo itself", () => {
  const kids: TagRule = { name: "Kids", match: "all", conditions: [], add: ["kids"] };
  assert.equal(isWhole(kids), true);
  assert.equal(isWhole({ ...kids, name: " " }), false);
  assert.equal(isWhole({ ...kids, add: [] }), false);
  assert.equal(isWhole({ ...kids, conditions: [{ fact: "genre", test: "is", values: [] }] }), false);
  assert.equal(isWhole({ ...kids, remove: ["kids"] }), false);
});

test("a set whose file has a refused value reads with a blank there, and a sound one as it is", () => {
  const sound = { name: "Mine", enabled: true, priority: 3, rules: [rule("kids")] };
  assert.deepEqual(filled(sound), sound);
  assert.deepEqual(filled({ name: "Mine", priority: 3, rules: [{ conditions: [{ test: "is" }] }] }).rules, [{ name: "", conditions: [{ fact: "", test: "is", values: [] }] }]);
});

test("an exported file reads back as the same set, and another file as none", () => {
  const { name, rules } = set("mine", 4, [rule("a")]).set;
  assert.deepEqual(setFrom(setFile({ name, rules, enabled: false, priority: 4 })), { name, rules });
  for (const text of ["", "{", "null", '{"name":"x"}', '{"name":"x","rules":[1]}']) assert.equal(setFrom(text), undefined, text);
});

test("Move brings the Titles that move to the top, and leaves out one without files or refused", () => {
  const change = (name: string, to: string, more = {}) => ({ name, media_path: { from: "tv", to, has_files: true, ...more } });
  const all = [change("same", "tv"), change("no files", "kids", { has_files: false }), change("refused", "kids", { refused: "why" }), change("moves", "kids")];
  const names = (rows: { name: string }[]) => rows.map((row) => row.name);
  assert.deepEqual(names(previewOrder(all, { onlyShifts: false, moving: false })), ["same", "no files", "refused", "moves"]);
  assert.deepEqual(names(previewOrder(all, { onlyShifts: false, moving: true })), ["moves", "same", "no files", "refused"]);
  assert.deepEqual(names(previewOrder(all, { onlyShifts: true, moving: true })), ["moves", "no files", "refused"]);
});

test("Matches lists the Titles the rule alone gives its probe to", () => {
  const probe = probeOf({ ...rule("kids"), remove: ["animation"] });
  const [only] = probe.rules ?? [];
  const added = only.add?.[0] ?? "";
  assert.deepEqual([only.conditions, only.remove], [rule("kids").conditions, []]);
  const changes = [
    { name: "Bluey", year: 2018, before: [], after: ["kids", added] },
    { name: "Older save", year: 2000, before: [], after: ["kids"] },
  ];
  assert.deepEqual(matchedBy(changes), ["Bluey (2018)"]);
});

test("why a Title has a Tag: each set that gave it once, with its rules, or a person", () => {
  const by = { rule_set: "built-in", rule: "Genres" };
  const taker = { rule_set: "mine", rule: "Kids" };
  const rows = whyRows([
    { tag: "kids", origin: "rule", shown: true, given_by: [by, by] },
    { tag: "comedy", origin: "rule", shown: true, given_by: [by, taker, { ...by, rule: "Fun" }] },
    { tag: "own", origin: "added", shown: true, given_by: [] },
    { tag: "animation", origin: "rule", shown: false, given_by: [by], taken_by: taker },
    { tag: "drama", origin: "removed", shown: false, given_by: [by] },
  ]);
  assert.deepEqual(rows, [
    { tag: "animation", shown: false, why: [{ did: "added", by }, { did: "removed", by: taker }] },
    { tag: "drama", shown: false, why: [{ did: "added", by }, { did: "removed" }] },
    { tag: "kids", shown: true, why: [{ did: "given", by }] },
    { tag: "comedy", shown: true, why: [{ did: "given", by: { ...by, rule: "Genres and Fun" } }, { did: "given", by: taker }] },
    { tag: "own", shown: true, why: [{ did: "added" }] },
  ]);
});

test("setup brings in the ticked rules, never one left out, and keeps what a person changed since", () => {
  const theirs = (...names: string[]) => names.map((name) => ({ rule: rule(name) as never }));
  const refused = { rule: rule("big") as never, left_out: "quality_profile" as const };
  const found = { radarr: { tag_rules: [...theirs("a", "b"), refused] } as unknown as SourceFound, sonarr: null };
  const [first] = ruleSetsSave(NO_ARR, found, [set("built-in", 0), set("mine", 3)]);
  assert.equal(first.id, "radarr");
  assert.deepEqual(first.item, { name: "Radarr", priority: 4, rules: [rule("a"), rule("b")] });

  const edited = { ...rule("a"), add: ["mine"] };
  const held = [set("radarr", 4, [edited, rule("own")])];
  assert.deepEqual(ruleSetsSave(NO_ARR, found, held), [], "run again, it changes nothing");
  assert.equal(ruleTicked(NO_ARR, held, "radarr", found.radarr.tag_rules[1]), false, "left out before stays out");
  const [again] = ruleSetsSave({ rules: { radarr: { a: false, b: true } } }, found, held);
  assert.deepEqual((again.item as { rules: TagRule[] }).rules, [rule("own"), rule("b")]);

  const none = { rules: { radarr: { a: false, b: false } } };
  assert.deepEqual(ruleSetsSave(none, found, [], found), []);
  assert.deepEqual(ruleSetsSave(NO_ARR, found, [], found), [], "all left out before stay out after a reload");
});
