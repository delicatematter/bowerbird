import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { nameExample, namesSave, nameTicked } from "../src/naming.ts";
import type { ImportCheckOutput, SourceName } from "../src/types.ts";

test("the example under a name is what a file gets", () => {
  const cases: { name: string; format: string; gives: string }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-library/src/naming-example.cases.json", import.meta.url), "utf8"),
  );
  for (const { name, format, gives } of cases) assert.equal(nameExample(name, format), gives, format);
  for (const half of ["{title} ({yea", "{title} ({years})", ""]) assert.equal(nameExample("film_file", half), undefined, half);
});

test("setup saves the ticked names and keeps one a person set here", () => {
  const own = "{title} ({year})";
  const one = (name: SourceName["name"], format: string | null): SourceName => ({ name, format, theirs: "theirs", without: [], ...(format === null && { left_out: "other" }) });
  const folder = one("film_folder", "{title} ({year}) {id}");
  const file = one("film_file", "{title} ({year}) {quality}");
  const found = { radarr: { names: [folder, file, one("colon", null)] }, sonarr: null } as unknown as ImportCheckOutput;
  const settings = (naming: Record<string, string>, origins: Record<string, string>) => ({ values: { naming: { film_folder: own, film_file: own, ...naming } }, origins });

  const fresh = settings({}, {});
  assert.deepEqual(namesSave({}, found, fresh), { values: { "naming.film_folder": folder.format, "naming.film_file": file.format } });

  const changed = settings({ film_file: "{title} {year}" }, { "naming.film_file": "file settings.yaml" });
  assert.deepEqual(namesSave({}, found, changed), { values: { "naming.film_folder": folder.format } }, "one set here stays");
  assert.deepEqual(namesSave({ names: { radarr: { film_file: true, film_folder: false } } }, found, changed), { values: { "naming.film_file": file.format } });

  const taken = settings({ film_file: file.format ?? "" }, { "naming.film_file": "file settings.yaml" });
  assert.equal(nameTicked({}, taken, "radarr", file), true, "shown as brought in");
  assert.deepEqual(namesSave({ names: { radarr: { film_file: false, film_folder: false } } }, found, taken), { reset: ["naming.film_file"] });

  const pinned = settings({}, { "naming.film_folder": "environment BOWERBIRD_NAMING_FILM_FOLDER", "naming.film_file": "environment X" });
  assert.deepEqual(namesSave({ names: { radarr: { film_folder: true } } }, found, pinned), {}, "no save changes a pinned one");
});
