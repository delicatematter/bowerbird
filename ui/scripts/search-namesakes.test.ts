// node --test scripts/
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { act, type ComponentType } from "react";
import { calls, done, load, mount, settle, words } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

const film = (tmdb_id: number, running_minutes: number) => ({
  title: {
    kind: "film",
    name: "Harbor Lights",
    year: 2016,
    ids: { tmdb_id, tvdb_id: null, imdb_id: null },
    parts: [{ season: null, number: null, name: null, release_dates: {}, running_minutes }],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known: null,
});

test("two films of one name and year show their running times, and Enter takes the first", async () => {
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [film(2, 128), film(1, 22)] : [] }),
    profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
  });
  const input = page.find<HTMLInputElement>("Search films and shows", "input");
  await page.type(input, "harbor lights 2016");
  // `words` reads the no-break space as a space.
  const rows = page.findAll((element) => element.getAttribute("role") === "option").map(words);
  assert.deepEqual(
    rows.map((row) => /\(2016\) Film (\d+ min)/.exec(row)?.[1]),
    ["128 min", "22 min"],
    rows.join(" | "),
  );

  await act(async () => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  const lookup = calls.find((call) => call.name === "title_lookup");
  assert.equal(lookup?.args.tmdb_id, 2, "the first row's film");
});

test("films and shows come in one answer and keep its order", async () => {
  const show = { ...film(3, 0), title: { ...film(3, 0).title, kind: "show", year: 1999, parts: [] } };
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [] : [show, film(2, 128)] }),
    profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
  });
  // The source is asked after a pause in typing: move the clock past it.
  mock.timers.enable({ apis: ["setTimeout"] });
  const typed = page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "harbor lights");
  for (let round = 0; round < 10; round++) {
    mock.timers.tick(100);
    await new Promise((resolve) => setImmediate(resolve));
  }
  await typed;
  mock.timers.reset();
  await settle();
  const asked = calls.filter((call) => call.name === "title_search" && !call.args.local).map((call) => call.args);
  assert.deepEqual(asked, [{ name: "harbor lights" }], "one search, no Kind");
  const rows = page.findAll((element) => element.getAttribute("role") === "option").map(words);
  assert.deepEqual(
    rows.map((row) => /\((\d{4})\) (Film|Show)/.exec(row)?.slice(1).join(" ")),
    ["1999 Show", "2016 Film"],
    rows.join(" | "),
  );
});
