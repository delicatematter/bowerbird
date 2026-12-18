// pnpm test
// #2496: while the Library has no Media path, the add dialog says so before anything is filled in.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

const IDS = { tmdb_id: 7, tvdb_id: null, imdb_id: null };

const open = (mediaPaths: string[]) =>
  mount(
    () => createElement(AddDialog, { pick: { kind: "film", name: "Quillmere", year: 2019, ids: IDS }, onAdd: () => {}, onClose: () => {}, adding: false }),
    "/",
    {
      title_lookup: {
        known: null,
        media_path_choice: mediaPaths[0] ? { matches: mediaPaths, media_path_id: mediaPaths[0], path: "/media/films", reason: "rule", rule: null } : null,
        media_paths: mediaPaths.map((media_path_id) => ({ media_path_id, read_only: false })),
        out: [true],
        out_dates: ["2019-03-01"],
        suggested_tags: [],
        tags: [],
        title: { kind: "film", name: "Quillmere", year: 2019, ids: IDS, parts: [{ season: null, number: null, running_minutes: 110 }] },
      },
      media_path_list: { media_paths: mediaPaths.map((media_path_id) => ({ media_path_id })), held: {}, tags: [] },
      profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
    },
  );

// The dialog draws outside the mounted root.
const link = () => [...document.querySelectorAll("a")].find((a) => a.textContent === "No Media path");
const add = () => [...document.querySelectorAll("button")].find((b) => b.textContent === "Add");

// Mutation: `noMediaPath` always false fails both asserts of the first test.
test("with no Media path the add dialog reads No Media path, links to Settings, and offers no Add", async () => {
  await open([]);
  assert.equal(link()?.getAttribute("href"), "/settings/storage");
  assert.equal(add()?.disabled, true);
});

test("with one Media path the add dialog offers Add", async () => {
  await open(["films"]);
  assert.equal(link(), undefined);
  assert.equal(add()?.disabled, false);
});
