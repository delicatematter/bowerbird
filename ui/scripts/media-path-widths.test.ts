// pnpm test
// #2190: Settings > Library's Media paths stay readable at every width, and Remove's confirm moves no column.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import type { Field, User } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage, SettingsLayout } = await load<{ SettingsSubpage: Subpage; SettingsLayout: ComponentType<{ path: string; children: ReactNode }> }>(
  "pages/Settings.tsx",
);

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

// #2453: a 60-character name.
const LONG = "films-collection-of-the-whole-family-kept-on-the-second-pool";
const PATHS = [
  { id: LONG, path: "/srv/storage/media/films-collection", placement: [{ kind: "film" }] },
  { id: "shows", path: "/srv/storage/media/archive/collections/older-seasons/television-series-archive", placement: [{ kind: "show" }] },
  { id: "standup", path: "/srv/storage/media/stand-up-comedy-specials", placement: [{ kind: "film", tags: ["standup"] }] },
];
const HELD = { bytes: 4_000_000_000, files: 12, titles: 3 };

const ANSWERS = {
  media_path_list: {
    held: HELD,
    media_paths: PATHS.map(({ id, path, placement }) => ({
      media_path_id: id,
      path,
      placement,
      covered_by: id === "standup" ? [LONG] : [],
      default_for: [],
      takes_untagged: placement.filter((rule) => !("tags" in rule)).map((rule) => rule.kind),
      effective_methods: ["hardlink"],
      storage: { filesystem: null },
      probe: { found: "hardlink" },
      held: HELD,
    })),
    tags: [],
  },
  config_list: {
    kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: PATHS, default_for_films: LONG, default_for_shows: "shows", adopted_profile: "any-quality-that-fits-a-film" } }] }],
  },
  config_schema: {
    fields: {
      library: [
        field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) }),
        field("adopted_profile", "profile", { nullable: true }),
      ],
    },
    kinds: {},
  },
  profile_list: {
    profiles: [{ id: "any-quality-that-fits-a-film", origin: "builtin", levels: [], item: { levels: [] }, choose_after: "1h", tolerance: "20%", description: null }],
    titles: {},
    remove_refused: {},
    new_want_profile_id: "any-quality-that-fits-a-film",
  },
  settings_get: { fields: [], values: {}, origins: {} },
};

type Seen = { width: number; paths: string[]; marks: string[]; wide: string[]; resets: string[]; cards: number[] };

const WIDTHS = [390, 641, 768, 1024, 1280, 1440, 1920, 2560];

/**
 * At each width: paths broken anywhere but after a `/`, help marks wrapped away from what they explain, a board, card
 * or page wider than its box or the window, a Reset off its input's line, and each card's left, width and height. A
 * fresh frame per width: one resized from width to width kept stale widths about one time in fifty (#2299).
 */
const SEEN = `(() => {
  const lines = (element) => {
    const chars = [];
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      for (let at = 0; at < node.length; at++) {
        if (!node.data[at].trim()) continue;
        const range = document.createRange();
        range.setStart(node, at);
        range.setEnd(node, at + 1);
        const rect = range.getClientRects()[0];
        if (rect) chars.push({ char: node.data[at], top: rect.top });
      }
    }
    return chars;
  };
  const paths = [];
  for (const path of document.querySelectorAll("code.path")) {
    const chars = lines(path);
    chars.forEach((one, at) => {
      if (at > 0 && one.top > chars[at - 1].top + 1 && chars[at - 1].char !== "/") paths.push(path.textContent);
    });
  }
  const marks = [...document.querySelectorAll(".media-board .help-mark, .media-tray .help-mark")]
    .filter((mark) => {
      if (!mark.previousSibling) return true;
      const range = document.createRange();
      range.selectNode(mark.previousSibling);
      const said = [...range.getClientRects()].at(-1);
      const box = mark.getBoundingClientRect();
      return box.top >= said.bottom || box.bottom <= said.top;
    })
    .map((mark) => mark.getAttribute("aria-label"));
  const over = (element) => element.getBoundingClientRect().right > element.parentElement.getBoundingClientRect().right + 0.5 || element.getBoundingClientRect().right > innerWidth + 0.5;
  const wide = [...document.querySelectorAll(".media-board, .media-card, .media-default")].filter(over).map((element) => element.dataset.mediaPath ?? element.className);
  if (document.documentElement.scrollWidth > innerWidth) wide.push("the page");
  const resets = [...document.querySelectorAll(".field-value > button.reset")]
    .filter((reset) => {
      const input = reset.parentElement.firstElementChild.getBoundingClientRect();
      const box = reset.getBoundingClientRect();
      return box.top >= input.bottom || box.bottom <= input.top;
    })
    .map((reset) => reset.closest("[data-key]")?.dataset.key);
  const cards = [...document.querySelectorAll(".media-card, .media-default")].flatMap((card) => {
    const box = card.getBoundingClientRect();
    return [Math.round(box.left), Math.round(box.width), card.querySelector(".confirm") ? -1 : Math.round(box.height)];
  });
  return { width: innerWidth, paths, marks, wide, resets, cards };
})()`;

// Mutations: `code.path > span` without `nowrap`: a path breaks after a `-` at 390. No `span.nowrap` round a method:
// its mark wraps under the word. The board's columns at a fixed width: the board runs past the window at 390. The
// profile select's line wrapping again (#2453): `adopted_profile`'s Reset drops under it at 1440. The confirm in a
// grid cell of its own: the card's other parts change width.
test("each Media path reads whole or broken after a /, the board fits, Reset keeps its line, and Remove's confirm moves no card's width", { skip: noChrome }, async () => {
  const page = await mount(
    () => createElement(SettingsLayout, { path: "/settings/library" }, createElement(SettingsSubpage, { page: "library", user: {} as User, onChanged: () => {} })),
    "/settings/library",
    ANSWERS,
  );
  const fits = (width: number) => ({ width, paths: [], marks: [], wide: [], resets: [] });
  const closed = document.body.innerHTML;
  await page.click(page.find("Remove Media path standup", "button"));
  assert.ok(document.querySelector(".confirm"), "the confirm is open");
  const seen = await measureAll<Seen[]>([closed, document.body.innerHTML].flatMap((body) => WIDTHS.map((width) => ({ body, width, expression: SEEN }))));
  const before = seen.slice(0, WIDTHS.length);
  const asking = seen.slice(WIDTHS.length);
  assert.deepEqual(
    before.map(({ cards, ...seen }) => seen),
    WIDTHS.map(fits),
  );
  // Left and width of every card stay; only the asking card's own height grows.
  const sides = (cards: number[]) => cards.filter((_, at) => at % 3 !== 2);
  assert.deepEqual(asking.map(({ cards }) => sides(cards)), before.map(({ cards }) => sides(cards)), "with the confirm open");
});
