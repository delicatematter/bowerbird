// pnpm test
// #2029: the Add dialog's episode chooser opens at the newest season with an episode out, folds the
// seasons before it into one row, and shows each episode's date as the Title page does.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Scope } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

// Seasons 1 to 5 out, season 6 announced, two specials; three episodes each.
const parts = [0, 1, 2, 3, 4, 5, 6].flatMap((season) =>
  [1, 2, 3].map((number) => ({
    season,
    number,
    name: `Made-up ${season}.${number}`,
    release_dates: { air: `${2015 + season}-03-0${number}`, cinema: null, digital: null, physical: null },
  })),
);
const ids = { tmdb_id: null, tvdb_id: 77, imdb_id: null };
const title_lookup = {
  known: null,
  media_path_choice: null,
  media_paths: [],
  out: parts.map((part) => part.season !== 6),
  // `part::out_day`: the day after airing.
  out_dates: parts.map((part) => `${2015 + part.season}-03-0${part.number + 1}`),
  suggested_tags: [],
  tags: ["show"],
  title: { kind: "show", name: "Quillon Harbor", year: 2016, ids, parts },
};

async function open(scope?: Scope): Promise<Page> {
  const page = await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "show", name: "Quillon Harbor", year: 2016, ids },
        held: [],
        scope,
        onAdd: () => {},
        onClose: () => {},
        adding: false,
      }),
    "/",
    { title_lookup, release_list: { out: true, unsearched: [], releases: [] }, profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } },
  );
  const choose = [...document.querySelectorAll<HTMLElement>("[role=dialog] button")].find((button) => words(button) === "Choose seasons or episodes");
  if (!scope) await page.click(choose!);
  return page;
}

/** Each row of the seasons list, and whether its fold is open. */
const seasons = () =>
  [...document.querySelectorAll<HTMLElement>("[role=dialog] .scope > .scope-seasons > li")].map((row) => {
      const details = row.querySelector(":scope > details");
      const head = details?.classList.contains("folded") ? words(details.querySelector("summary")!) : words(row.querySelector("label, .check")!);
      return `${head}${details?.hasAttribute("open") ? " (open)" : ""}`;
    });

// Mutations: `bySeason` oldest first (Season 1 leads); `opened` the newest season whatever is out
// (Season 6 opens); no fold (Seasons 1, 2, 3 each get a row); `EpisodeName` without its date.
test("the chooser opens at the newest season out, folds the older ones and shows each date", async () => {
  await open();
  assert.deepEqual(seasons(), [
    "Season 6 all 3 episodes, and any added later",
    "Season 5 all 3 episodes, and any added later (open)",
    "Seasons 1–4 12 of 12 episodes",
    "Specials 3 episodes",
  ]);
  assert.match(words(document.querySelector("[role=dialog]")!), /S05E02 Made-up 5\.2 Out 3 Mar 2020/);
});

// Mutation: the fold's `open` ignoring a season picked in part: Season 2's episode stays hidden.
test("a season picked in part opens the fold, so what was asked for is in view", async () => {
  await open({ future: false, selection: { seasons: [], parts: [{ season: 2, number: 3 }] } });
  assert.deepEqual(seasons(), ["Season 6 3 episodes", "Season 5 3 episodes (open)", "Seasons 1–4 1 of 12 episodes (open)", "Specials 3 episodes"]);
});
