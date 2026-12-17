// pnpm test
// #2320: Enter in the header search opens the row drawn as chosen, whichever answer drew it.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, settle, words, type Page } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

const film = (name: string, tmdb_id: number, known: object | null) => ({
  title: {
    kind: "film",
    name,
    year: 2016,
    ids: { tmdb_id, tvdb_id: null, imdb_id: null },
    parts: [],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known,
});

const HELD = film("Harbor Lights", 1, {
  title_id: "title_harbor0000000000",
  want_id: null,
  held: true,
  gone: false,
  removed: false,
  kept: 0,
  want_state: null,
  ask_again: null,
});
const OTHER = film("Harbor", 2, null);

const chosen = (page: Page) =>
  page.findAll((element) => element.getAttribute("role") === "option" && element.getAttribute("aria-selected") === "true").map((row) => words(row.querySelector(".card-name") ?? row));

// Mutation: `current` left at -1 when no row was stepped to (`index` alone): no row is drawn as chosen and Enter opens nothing.
test("with a known row first and a source row arriving after, Enter opens the row drawn as chosen", async () => {
  let answer: (titles: unknown) => void = () => {};
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) =>
      args.local ? { titles: [HELD] } : new Promise((resolve) => (answer = (titles) => resolve({ titles }))),
  });
  // The source is asked after a pause in typing: move the clock past it.
  mock.timers.enable({ apis: ["setTimeout"] });
  const typed = page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "harbor");
  for (let round = 0; round < 10; round++) {
    mock.timers.tick(100);
    await new Promise((resolve) => setImmediate(resolve));
  }
  await typed;
  mock.timers.reset();
  await settle();
  assert.ok(calls.some((call) => call.name === "title_search" && !call.args.local), "the source was asked");
  assert.deepEqual(chosen(page), ["Harbor Lights"], "the known row, before the source answers");

  answer([OTHER, HELD]);
  await settle();
  const rows = page.findAll((element) => element.getAttribute("role") === "option").length;
  assert.equal(rows, 2, "the source's other row arrived");
  assert.deepEqual(chosen(page), ["Harbor Lights"]);

  await page.press(page.find<HTMLInputElement>("Search films and shows", "input"), "Enter");
  assert.equal(page.address(), "/titles/title_harbor0000000000");
});
