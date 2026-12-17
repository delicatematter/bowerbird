// pnpm test
// #2010: one type scale, one face for figures and one kind mark on every page.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { styleCss } from "./css.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const rules = [...styleCss.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => ({ selector: selector.trim(), body }));

// Mutation: `.card-name { font-size: 15px }` fails it; so does a `font: 600 19px var(--display)`.
test("every font size in style.css is a step of the type scale", () => {
  const stray = rules.flatMap(({ selector, body }) =>
    [...body.matchAll(/(?:^|[;\s])(font-size|font)\s*:\s*([^;]+)/g)]
      .map(([, property, value]) => ({ property, value: value.trim() }))
      .filter(({ property, value }) => {
        if (value === "inherit" || (property === "font-size" && value === "0")) return false;
        // The line height after the size's slash is not a size.
        const sizes = value.replace(/\/\S+/, "");
        return !/var\(--type-[\w-]+\)/.test(sizes) || /\d(px|em|rem|pt|%)/.test(sizes);
      })
      .map(({ property, value }) => `${selector} { ${property}: ${value} }`),
  );
  assert.deepEqual(stray, []);
});

// Mutation: `style={{ fontSize: 13 }}` on any element fails it.
test("no page sets a font size of its own", () => {
  const src = new URL("../src/", import.meta.url).pathname;
  const files = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".tsx"));
  const own = files.filter((file) => /fontSize|font-size/.test(readFileSync(join(src, file), "utf8")));
  assert.deepEqual(own, []);
});

// Mutation: `.figure { font-family: var(--mono) }` fails it.
test("a figure is set in the text's face", () => {
  const figure = rules.filter(({ selector }) => selector.split(",").some((part) => part.trim() === ".figure"));
  assert.ok(figure.length > 0);
  for (const { body } of figure) assert.doesNotMatch(body, /font-family|var\(--mono\)/);
});

const IDS = { imdb_id: null, tmdb_id: 7, tvdb_id: null };
const title = { id: "title_quillmere", ids: IDS, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: null, removed: false, tags: [], year: 2019 };
const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const empty = { items: [], total: 0, next_offset: null };
const profile_list = { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} };

const card = () =>
  mount(Library, "/", {
    title_list: {
      all: 1, total: 1, next_offset: null, media_paths: [],
      items: [{ ...counts, title, bytes: 0, downloads: [], held: true, not_found: 0, resolution: null, unchecked: null, upgrading: false, want_state: null }],
    },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
    warning_list: empty,
  });

const searchRow = async () => {
  const found = {
    title: { kind: "film", name: "Quillmere", year: 2019, ids: IDS, parts: [], status: null, facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] } },
    known: null,
  };
  const page = await mount(SearchBar, "/", { title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [found] : [] }), profile_list });
  await page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "quillmere");
  return page;
};

const titlePage = () =>
  mount(() => createElement(TitlePage, { titleId: title.id, onTab: () => {} }), `/titles/${title.id}`, {
    title_get: {
      ...counts, bytes: 0, downloads: [], file_gone: [], held: true, jobs: [], media_files: [], not_found: 0, resolution: null,
      seasons: [], title, unchecked: null, upgrades: [], upgrading: false, want: null,
    },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list,
  });

const drawn = (page: Page) => ({
  year: page.findAll((element) => element.children.length === 0 && words(element) === "2019").map((element) => element.className),
  mark: page.findAll((element) => element.classList.contains("kind-mark")).map((element) => element.className),
});

// Mutation: the search row's year back in plain text (`({title.year})`), or `KindTag` drawing a mark of its own class.
test("a year and a kind mark look the same on a card, a search row and a Title page", async () => {
  const seen = { card: drawn(await card()), search: drawn(await searchRow()), title: drawn(await titlePage()) };
  const one = { year: ["figure"], mark: ["kind-mark kind-mark-film"] };
  assert.deepEqual(seen, { card: one, search: one, title: one });
});

// Mutation: `.kind-mark-film` dropped from the rule that gives a film its `--kind`.
test("the kind mark carries its kind's color itself, so it is colored outside a card too", () => {
  for (const kind of ["film", "show"]) {
    const colored = rules.some(
      ({ selector, body }) => selector.split(",").some((part) => part.trim() === `.kind-mark-${kind}`) && body.includes(`--kind: var(--${kind})`),
    );
    assert.ok(colored, `.kind-mark-${kind} sets --kind`);
  }
});
