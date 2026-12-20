// pnpm test
// #2946: Explain on Settings > Storage draws one fixed example that ships with the binary. The Rust test
// `the_explain_example_lands_where_it_is_drawn` holds the example to the real placement.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, settle, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;
const NONE = { bytes: 0, files: 0, titles: 0 };

const answers: Answers = {
  media_path_list: { held: NONE, media_paths: [], tags: [] },
  config_list: { kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: [] } }] }] },
  config_schema: { fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
};

const settings = () => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} });
const panel = () => document.querySelector<HTMLElement>(".explain") as HTMLElement;
const columns = () => [...panel().querySelectorAll<HTMLElement>(".explain-col")].map((column) => [...column.children].map(words));
const lit = () => [...panel().querySelectorAll<HTMLElement>(".explain-row.lit")].map(words);

// Mutations: the panel reading title_list or placement_explain again; a Title moved to another Media path in the
// example (the Rust test fails); hover lighting nothing: each fails.
test("Explain draws the fixed example in three columns, asks the server for no Title, and hover lights a line", async () => {
  const page = await mount(settings, "/settings/storage", answers);
  await page.click(page.find("Explain", "button"));
  assert.deepEqual(columns(), [
    ["Spirited Away 2001animation japanese", "Heat 1995crime", "Bluey 2018kids animation", "Severance 2022thriller"],
    ["1Films tagged animation", "2Shows tagged kids", "3Every other film", "4Every other show"],
    ["animation/media/animation/Spirited Away (2001)", "kids/media/kids/Bluey (2018)", "films/media/films/Heat (1995)", "shows/media/shows/Severance (2022)"],
  ]);
  assert.deepEqual(
    calls.map((call) => call.name).filter((name) => ["title_list", "placement_explain", "title_get"].includes(name)),
    [],
  );
  const bluey = panel().querySelector<HTMLElement>('[data-title="Bluey"]') as HTMLElement;
  await act(async () => bluey.dispatchEvent(new MouseEvent("mouseover", { bubbles: true })));
  await settle();
  assert.deepEqual(lit(), ["Bluey 2018kids animation", "2Shows tagged kids", "kids/media/kids/Bluey (2018)"]);
  assert.equal(panel().querySelectorAll("button, a, .pill, .tag").length, 0, "nothing in the panel looks clickable");
  assert.equal(words(panel().querySelector("h2") as HTMLElement), "Explain");
  await page.click(page.find("Hide", "button"));
  assert.equal(document.querySelector(".explain"), null);
});
