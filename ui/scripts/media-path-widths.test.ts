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

const PATHS = [
  { id: "films", path: "/srv/storage/media/films-collection", placement: [{ kind: "film" }] },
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
      covered_by: id === "standup" ? ["films"] : [],
      default_for: [],
      takes_untagged: placement.filter((rule) => !("tags" in rule)).map((rule) => rule.kind),
      effective_methods: ["hardlink"],
      storage: { filesystem: null },
      probe: { found: "hardlink" },
      held: HELD,
    })),
    tags: [],
  },
  config_list: { kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: PATHS } }] }] },
  config_schema: {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
    kinds: {},
  },
  settings_get: { fields: [], values: {}, origins: {} },
};

type Seen = { width: number; cells: string[]; paths: string[]; marks: string[]; split: string[]; wide: string[]; rows: number[] };

const WIDTHS = [390, 641, 768, 1024, 1280, 1440, 1920, 2560];

/**
 * At each width: cells whose text sits under two characters a line, paths broken anywhere but after a `/`, help marks
 * wrapped away from what they explain, Order, Method or actions cells over one line where the table has room, tables
 * wider than their box or the window, and each Media path row's height and path width. A fresh frame per width: one
 * resized from width to width kept stale column widths about one time in fifty (#2299).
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
  // A help mark sits a pixel off its line.
  const lineCount = (chars) => chars.map((one) => one.top).sort((a, b) => a - b).filter((top, at, tops) => at === 0 || top > tops[at - 1] + 4).length;
  const cells = [];
  for (const cell of document.querySelectorAll("td")) {
    const chars = lines(cell);
    if (chars.length >= 4 && chars.length / lineCount(chars) < 2) cells.push(cell.textContent);
  }
  const paths = [];
  for (const path of document.querySelectorAll("code.path")) {
    const chars = lines(path);
    chars.forEach((one, at) => {
      if (at > 0 && one.top > chars[at - 1].top + 1 && chars[at - 1].char !== "/") paths.push(path.textContent);
    });
  }
  const marks = [...document.querySelectorAll("td .help-mark")]
    .filter((mark) => {
      if (!mark.previousSibling) return true;
      const range = document.createRange();
      range.selectNode(mark.previousSibling);
      const said = [...range.getClientRects()].at(-1);
      const box = mark.getBoundingClientRect();
      return box.top >= said.bottom || box.bottom <= said.top;
    })
    .map((mark) => mark.getAttribute("aria-label"));
  const split = innerWidth < 1280 ? [] : [...document.querySelectorAll(".media-paths td.move, .media-paths td[data-label='Method'], .media-paths td.row-actions")]
    .filter((cell) => lineCount(lines(cell)) > 1)
    .map((cell) => cell.textContent);
  const wide = [...document.querySelectorAll("table")]
    .filter((table) => table.getBoundingClientRect().width > table.parentElement.clientWidth + 0.5 || table.getBoundingClientRect().right > innerWidth + 0.5)
    .map((table) => table.className);
  const rows = [...document.querySelectorAll("tr[data-media-path]")].flatMap((row) => [row.offsetHeight, Math.round(row.querySelector("code.path").getBoundingClientRect().width)]);
  return { width: innerWidth, cells, paths, marks, split, wide, rows };
})()`;

// Mutations: `code.path > span` without `nowrap`: a path breaks after a `-` at 390. No `span.nowrap`: Covered's mark
// wraps under it at 1024. The arrows not in one `inline-flex`: the Order cell reads a character a line at 641. The
// short cells wrapping at every width, not only under the container query: the long path takes their room at 1440.
// The confirm back in the actions cell: at 1024 and 1440 the other rows change height and the paths narrow.
test("each Media path reads whole or broken after a /, the table fits, and Remove's confirm moves no row", { skip: noChrome }, async () => {
  const page = await mount(
    () => createElement(SettingsLayout, { path: "/settings/library" }, createElement(SettingsSubpage, { page: "library", user: {} as User, onChanged: () => {} })),
    "/settings/library",
    ANSWERS,
  );
  const fits = (width: number) => ({ width, cells: [], paths: [], marks: [], split: [], wide: [] });
  const closed = document.body.innerHTML;
  await page.click(page.find("Remove Media path shows", "button"));
  assert.ok(document.querySelector(".confirm"), "the confirm is open");
  const seen = await measureAll<Seen[]>([closed, document.body.innerHTML].flatMap((body) => WIDTHS.map((width) => ({ body, width, expression: SEEN }))));
  const before = seen.slice(0, WIDTHS.length);
  const asking = seen.slice(WIDTHS.length);
  assert.deepEqual(
    before.map(({ rows, ...seen }) => seen),
    WIDTHS.map(fits),
  );
  assert.deepEqual(asking, before, "with the confirm open");
});
