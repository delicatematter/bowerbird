// pnpm test
// #1946: a stacked list's columns read the same labels at every width: each header is its cells' `data-label`.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const PATHS = [
  { id: "films", path: "/srv/media/films", placement: [{ kind: "film" }] },
  { id: "shows", path: "/srv/media/shows", placement: [] },
];
const HELD = { bytes: 0, files: 0, titles: 0 };

const ANSWERS = {
  media_path_list: {
    held: HELD,
    media_paths: PATHS.map(({ id, path, placement }) => ({
      media_path_id: id,
      path,
      placement,
      covered_by: [],
      default_for: [],
      takes_untagged: placement.map((rule) => rule.kind),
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

/** Each column of each `.stack` table with a row: its header, and the labels its cells carry on a phone. */
function columns() {
  return [...document.querySelectorAll("table.stack")].flatMap((table) => {
    const head = [...table.querySelectorAll("thead th")].map(words);
    return [...table.querySelectorAll("tbody tr")].flatMap((row) =>
      [...row.querySelectorAll(":scope > td")].flatMap((cell, at) => (cell.hasAttribute("data-label") ? [[cell.getAttribute("data-label"), head[at]]] : [])),
    );
  });
}

// Mutation: the Media path table's `thead` removed: every label pairs with nothing. Its Placement and Method headers
// swapped: both pairs differ.
test("Settings > Library's Media path columns are headed by the labels a phone shows", async () => {
  await mount(() => createElement(SettingsSubpage, { page: "library", user: {} as User, onChanged: () => {} }), "/settings/library", ANSWERS);
  const seen = columns();
  assert.deepEqual(
    seen.map(([label]) => label),
    ["Order", "Placement", "Method", "Order", "Placement", "Method"],
  );
  assert.deepEqual(
    seen.map(([, header]) => header),
    seen.map(([label]) => label),
  );
});
