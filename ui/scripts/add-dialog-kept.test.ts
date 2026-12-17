// pnpm test
// #2221: Add on a removed film says how many of its files on disk come back.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

const IDS = { tmdb_id: 7, tvdb_id: null, imdb_id: null };

const lookup = (kept: number) => ({
  known: { ask_again: null, gone: false, held: false, kept, removed: true, title_id: "title_quill", want_id: null, want_state: null },
  media_path_choice: { matches: ["films"], media_path_id: "films", path: "/media/films", reason: "already_there", rule: null },
  media_paths: [{ media_path_id: "films", read_only: false }],
  out: [true],
  out_dates: ["2019-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids: IDS, parts: [{ season: null, number: null, running_minutes: 110 }] },
});

const open = (kept: number) =>
  mount(
    () => createElement(AddDialog, { pick: { kind: "film", name: "Quillmere", year: 2019, ids: IDS }, onAdd: () => {}, onClose: () => {}, adding: false }),
    "/",
    { title_lookup: lookup(kept), profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } },
  );

test("Add on a removed film with one kept file says 1 file is on disk", async () => {
  await open(1);
  assert.match(document.body.textContent ?? "", /On disk.*1 file(?!s)/);
});

test("Add on a removed film with no kept file says nothing of files", async () => {
  await open(0);
  assert.doesNotMatch(document.body.textContent ?? "", /On disk/);
});
