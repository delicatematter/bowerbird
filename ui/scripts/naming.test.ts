import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { nameChanges, nameExample, namesSave, namesWords, nameTicked, ruleExample, ruleMoved, usedInstead, type NameRule } from "../src/naming.ts";
import type { ImportCheckOutput, SourceName } from "../src/types.ts";

test("the example under a name is what a file gets", () => {
  const cases: { name: string; tag?: string; format: string; gives: string }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-library/src/naming-example.cases.json", import.meta.url), "utf8"),
  );
  for (const { name, tag, format, gives } of cases) assert.equal(nameExample(name, format, tag), gives, format);
  for (const half of ["{title} ({yea", "{title} ({years})", ""]) assert.equal(nameExample("film_file", half), undefined, half);
});

test("setup saves the ticked names and keeps one a person set here", () => {
  const own = "{title} ({year})";
  const one = (name: SourceName["name"], format: string | null): SourceName => ({ name, format, theirs: "theirs", without: [], other_ids: [], ...(format === null && { left_out: "other" }) });
  const folder = one("film_folder", "{title} ({year}) {id}");
  const file = one("film_file", "{title} ({year}) {quality}");
  const found = { radarr: { names: [folder, file, one("colon", null)] }, sonarr: null } as unknown as ImportCheckOutput;
  const settings = (naming: Record<string, string>, origins: Record<string, string>) => ({ values: { naming: { film_folder: own, film_file: own, ...naming } }, origins, fields: [] });

  const fresh = settings({}, {});
  assert.deepEqual(namesSave({}, found, fresh), { values: { "naming.film_folder": folder.format, "naming.film_file": file.format } });

  const changed = settings({ film_file: "{title} {year}" }, { "naming.film_file": "file settings.yaml" });
  assert.deepEqual(namesSave({}, found, changed), { values: { "naming.film_folder": folder.format } }, "one set here stays");
  assert.deepEqual(namesSave({ names: { radarr: { film_file: true, film_folder: false } } }, found, changed), { values: { "naming.film_file": file.format } });

  const taken = settings({ film_file: file.format ?? "" }, { "naming.film_file": "file settings.yaml" });
  assert.equal(nameTicked({}, taken, "radarr", file), true, "shown as brought in");
  assert.deepEqual(namesSave({ names: { radarr: { film_file: false, film_folder: false } } }, found, taken), { reset: ["naming.film_file"] });

  const read = found;
  const after = settings({ film_folder: folder.format ?? "" }, { "naming.film_folder": "file settings.yaml" });
  assert.equal(nameTicked({}, after, "radarr", file, read), false, "one left out before stays out after a reload");
  assert.equal(nameTicked({}, after, "radarr", folder, read), true);
  assert.deepEqual(namesSave({}, found, after, read), {}, "and Next again changes nothing");

  const pinned = settings({}, { "naming.film_folder": "environment BOWERBIRD_NAMING_FILM_FOLDER", "naming.film_file": "environment X" });
  assert.deepEqual(namesSave({ names: { radarr: { film_folder: true } } }, found, pinned), {}, "no save changes a pinned one");
});

const rule = (tag: string, format: string, more: Partial<NameRule> = {}): NameRule => ({ kind: "show", match: "all", conditions: [{ fact: "tag", test: "is", values: [tag] }], format, ...more });
const SHIPPED = [rule("daily", "{title} {air_date}"), rule("anime", "{title} S{season}E{episode}")];

test("a rule's example is of a show it is about", () => {
  assert.equal(ruleExample(rule("Anime", "{title}")), "Frieren - Beyond Journey's End.mkv");
  assert.equal(ruleExample(rule("daily", "{title}")), "Last Week Tonight with John Oliver.mkv");
  assert.equal(ruleExample(rule("anime", "{title}", { conditions: [{ fact: "tag", test: "is_not", values: ["anime"] }] })), "Severance.mkv");
  assert.equal(ruleExample(rule("anime", "{title}", { kind: "film" })), "Dune - Part Two.mkv");
});

test("a rule moves one place and never past an end", () => {
  assert.deepEqual(ruleMoved(SHIPPED, 1, -1), [SHIPPED[1], SHIPPED[0]]);
  assert.equal(ruleMoved(SHIPPED, 0, -1), undefined);
  assert.equal(ruleMoved(SHIPPED, 1, 1), undefined);
});

test("an edit is told by the column it changed, and counted once for each row", () => {
  const [daily, anime] = SHIPPED;
  const named = { ...daily, format: "{title} {air_date} [{quality}]" };
  assert.deepEqual(nameChanges([anime, named], SHIPPED), {
    rows: [{ was: anime, order: 2, changed: true }, { was: daily, order: 1, changed: true }],
    count: 2,
  });
  const news = rule("news", "{title}");
  assert.deepEqual(nameChanges([news, daily, anime], SHIPPED), { rows: [{ changed: true }, { was: daily, changed: false }, { was: anime, changed: false }], count: 1 }, "one added moves none");
  assert.equal(nameChanges([anime], SHIPPED).count, 1, "one deleted");
  assert.deepEqual(nameChanges([rule("news", daily.format), anime], SHIPPED).rows[0], { was: daily, changed: true }, "known by its name");
});

test("setup puts a daily or anime name into the rule for that Tag", () => {
  const anime: SourceName = { name: "anime_episode_file", format: "{title} {absolute} S{season}E{episode}", theirs: "theirs", without: [], other_ids: [] };
  const found = { radarr: null, sonarr: { names: [anime] } } as unknown as ImportCheckOutput;
  const settings = (rules: NameRule[], origins: Record<string, string> = {}) =>
    ({ values: { naming: { rules, episode_file: "{title} S{season}E{episode}" } }, origins, fields: [{ key: "naming", fields: [{ key: "naming.rules", default: SHIPPED }] }] }) as unknown as Parameters<typeof namesSave>[2];
  const theirs = rule("anime", anime.format ?? "");
  const saved = { "naming.rules": "file settings.yaml" };

  assert.deepEqual(namesSave({}, found, settings(SHIPPED)), { values: { "naming.rules": [SHIPPED[0], theirs] } });
  assert.deepEqual(namesSave({}, found, settings([], {})), { values: { "naming.rules": [theirs] } }, "a rule that is gone comes back");
  assert.deepEqual(namesSave({}, found, settings([rule("anime", "{title} own")], saved)), {}, "one set here stays");
  const off = { names: { sonarr: { anime_episode_file: false } } };
  assert.deepEqual(namesSave(off, found, settings([SHIPPED[0], theirs], saved)), { reset: ["naming.rules"] });
  assert.deepEqual(namesSave(off, found, settings([rule("news", "{title}"), theirs], saved)), { values: { "naming.rules": [rule("news", "{title}"), SHIPPED[1]] } }, "another rule stays");

  const out = { ...anime, format: null, left_out: "no_episode" } as SourceName;
  assert.equal(usedInstead(settings(SHIPPED), out), "Frieren - Beyond Journey's End S01E05.mkv");
  assert.equal(usedInstead(settings(SHIPPED), { ...out, fixed: "Face-Off" }), "Face-Off");
});

test("only a save that changes a name asks first", () => {
  for (const key of ["naming.rules", "naming.film_file", "naming.show_folder", "naming"]) assert.ok(namesWords({ settings: ["storage.allow_unchecked_files", key] }), key);
  assert.equal(namesWords({ settings: ["storage.allow_unchecked_files"] }), undefined);
  assert.equal(namesWords({ settings: [] }), undefined);
});
