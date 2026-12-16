// node --test scripts/
// #1873: the search results hang from their field as the page scrolls, and only `main` caps a page's width, so a
// wide window leaves no dead band beside a page's content.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { styleCss } from "./css.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

const found = {
  title: {
    kind: "film",
    name: "Harbor Lights",
    year: 2016,
    ids: { tmdb_id: 1, tvdb_id: null, imdb_id: null },
    parts: [],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known: null,
};

type Hung = { gap: number; scrolled: { gap: number; y: number }; shown: boolean };

// The panel's gap below the field, before and after a scroll, and whether a point of the panel below the header is
// the panel's: the header must not clip it.
const HUNG = `(() => {
  const panel = document.querySelector("#search-panel");
  const input = document.querySelector(".search input");
  const gap = () => panel.getBoundingClientRect().top - input.getBoundingClientRect().bottom;
  const header = document.querySelector(".site-header").getBoundingClientRect();
  const box = panel.getBoundingClientRect();
  const shown = panel.contains(document.elementFromPoint(box.left + box.width / 2, header.bottom + 4));
  const before = gap();
  window.scrollTo(0, 400);
  return { gap: before, scrolled: { gap: gap(), y: window.scrollY }, shown };
})()`;

// Mutation: `.search-panel` back to `position: fixed; top: 84px`: the gap changes with the scroll. `overflow:
// hidden` back on `.site-header`: the panel below the header is not shown.
test("the search results stay under their field as the page scrolls", { skip: noChrome }, async () => {
  const page = await mount(SearchBar, "/", { title_search: { titles: [found, found, found] }, profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } });
  await page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "harbor");
  const search = document.querySelector(".search")?.outerHTML;
  const body = `<header class="site-header">${search}</header><main style="height: 3000px"></main>`;
  const seen = measure<Hung>(body, 1440, HUNG, { whole: true });
  assert.equal(seen.scrolled.y, 400, "the page scrolled");
  assert.equal(seen.scrolled.gap, seen.gap, JSON.stringify(seen));
  assert.ok(seen.shown, "the header clips the panel");
});

// A cap no wider than a dialog is a form's own (sign-in); anything wider leaves a band beside a page at 1920.
const DIALOG_REM = 40;

// Mutation: `.form-page { max-width: 72rem }` back: this fails naming it.
test("only main caps a page's width", () => {
  const capped: string[] = [];
  for (const [, selectors, body] of styleCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const [, value, unit] of body.matchAll(/(?:^|;|\s)max-width:\s*([\d.]+)(rem|px)\s*(?:;|$)/g)) {
      const rem = unit === "px" ? Number(value) / 16 : Number(value);
      if (rem > DIALOG_REM) capped.push(`${selectors.trim()}: ${value}${unit}`);
    }
  }
  assert.deepEqual(capped, []);
  assert.match(styleCss, /main\s*\{[^}]*max-width:\s*var\(--max\)/, "main holds the one cap");
});
