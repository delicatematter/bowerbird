// node --test scripts/
// #1902: a canceled Want's search result offers Ask again, as its page does (BEHAVIORS.md 1.31).
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

const WANT_ID = "want_tidewell000000000";
const SEASON_ONE = { selection: { seasons: [1], parts: [] }, specials: false, future: false };

const result = (want_state: string, ask_again: object | null) => ({
  title: {
    kind: "show",
    name: "Tidewell",
    year: 2018,
    ids: { tmdb_id: null, tvdb_id: 7, imdb_id: null },
    parts: [],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known: { title_id: "title_tidewell00000000", want_id: WANT_ID, held: false, gone: false, removed: false, want_state, ask_again },
});

const searched = async (want_state: string, ask_again: object | null) => {
  const page = await mount(SearchBar, "/", {
    title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [result(want_state, ask_again)] : [] }),
    want_rescope: { want: { id: WANT_ID }, unskipped: [], skipped: [], fulfilled: false, changed: true },
  });
  await page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "tidewell");
  return page;
};

const askAgain = (page: Awaited<ReturnType<typeof searched>>) =>
  page.findAll((element) => element.tagName === "BUTTON" && words(element) === "Ask again");

// Mutation: the row drawing no AskAgain, a bare state word as before: no button.
test("a canceled Want's row asks for the Scope it had, then opens its page", async () => {
  const page = await searched("canceled", SEASON_ONE);
  const [button] = askAgain(page);
  assert.ok(button, "Ask again");
  await page.click(button);
  const sent = calls.filter((call) => call.name === "want_rescope").map((call) => call.args);
  assert.deepEqual(sent, [{ want_id: WANT_ID, scope: SEASON_ONE }]);
  assert.equal(page.address(), `/wants/${WANT_ID}`);
});

// Mutation: the row's `offers(wanted, "ask_again")` dropped: the open Want offers it.
test("an open Want's row offers no Ask again", async () => {
  const page = await searched("missing", SEASON_ONE);
  assert.equal(askAgain(page).length, 0);
});
