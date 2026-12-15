// node --test scripts/
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

const title_lookup = {
  known: null,
  media_path_choice: { matches: ["films", "archive"], media_path_id: "films", path: "/media/films", reason: "rule", rule: null },
  media_paths: [
    { media_path_id: "films", read_only: true },
    { media_path_id: "archive", read_only: true },
  ],
  out: [true],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids: { tmdb_id: 7, tvdb_id: null, imdb_id: null }, parts: [{ season: null, number: null, running_minutes: 110 }] },
};

test("the add dialog says no Media path takes new files in words, not a key", async () => {
  await mount(
    () => createElement(AddDialog, { pick: { kind: "film", name: "Quillmere", year: 2019, ids: { tmdb_id: 7, tvdb_id: null, imdb_id: null } }, onAdd: () => {}, onClose: () => {}, adding: false }),
    "/",
    { title_lookup, profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} } },
  );
  const text = document.body.textContent ?? "";
  assert.match(text, /writable/i, "the dialog says it");
  assert.doesNotMatch(text, /media_path/);
});
