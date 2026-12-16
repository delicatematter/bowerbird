// pnpm test
// #2210: a Title's IMDb id typed in the search lists that Title alone (BEHAVIORS.md 1.9). The
// server reads the id; the page sends the text as typed and asks nothing else.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, settle, words } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

const IMDB_ID = "tt0900001";

const held = {
  title: {
    kind: "film",
    name: "Lantern Field",
    year: 2019,
    ids: { tmdb_id: 900002, tvdb_id: null, imdb_id: IMDB_ID },
    parts: [],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known: { title_id: "title_lanternfield00000", want_id: null, held: true, gone: false, removed: false, want_state: null, ask_again: null },
};

// Mutation: the page trimming the text to a name, or dropping a non-name, sends no search
// for the id; the row then never shows.
test("a held Title's IMDb id lists that Title alone and asks only title_search", async () => {
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) => ({ titles: args.name === IMDB_ID ? [held] : [] }),
  });
  mock.timers.enable({ apis: ["setTimeout"] });
  const typed = page.type(page.find<HTMLInputElement>("Search films and shows", "input"), IMDB_ID);
  for (let round = 0; round < 10; round++) {
    mock.timers.tick(100);
    await new Promise((resolve) => setImmediate(resolve));
  }
  await typed;
  mock.timers.reset();
  await settle();

  const rows = page.findAll((element) => element.getAttribute("role") === "option").map(words);
  assert.equal(rows.length, 1, rows.join(" | "));
  assert.match(rows[0] ?? "", /^Lantern Field \(2019\) Film/);
  const asked = calls.filter((call) => call.name === "title_search").map((call) => call.args);
  assert.deepEqual(asked.at(-1), { name: IMDB_ID }, "the source's turn, as typed");
  assert.deepEqual(asked.at(-2), { local: true, name: IMDB_ID });
  assert.ok(!calls.some((call) => call.name === "title_lookup"), "no lookup");
});
