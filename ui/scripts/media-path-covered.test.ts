// pnpm test
// #2027: a Media path whose every rule an earlier one's takes first reads Covered on its cards, its mark naming them. The
// page reads `covered_by` and `takes_untagged`; it never judges the rules itself.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, PlacementRule, User } from "../src/types.ts";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const RULES: [string, PlacementRule[]][] = [
  ["films", [{ kind: "film" }]],
  ["shows", [{ kind: "show" }]],
  [
    "standup",
    [
      { kind: "film", tags: ["standup"] },
      { kind: "show", tags: ["standup"] },
    ],
  ],
];

type ByPath = Record<string, string[]>;
const answers = (covered: ByPath, untagged: ByPath = { films: ["film"], shows: ["show"] }, defaults: ByPath = {}): Answers => ({
  media_path_list: {
    held: { bytes: 0, files: 0, titles: 0 },
    media_paths: RULES.map(([id, placement]) => ({
      media_path_id: id,
      path: `/srv/${id}`,
      placement,
      covered_by: covered[id] ?? [],
      default_for: defaults[id] ?? [],
      takes_untagged: untagged[id] ?? [],
      effective_methods: ["hardlink"],
      storage: { filesystem: null },
      held: { bytes: 0, files: 0, titles: 0 },
    })),
    tags: [],
  },
  config_list: {
    kinds: [
      { kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: RULES.map(([id, placement]) => ({ id, path: `/srv/${id}`, placement })) } }] },
    ],
  },
  config_schema: {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
    kinds: {},
  },
  settings_get: { fields: [], values: {}, origins: {} },
});

const settings = () => createElement(SettingsSubpage, { page: "storage", user: USER, onChanged: () => {} });

/** Every card of the Media path, in each column it shows in. */
const cards = (id: string) => [...document.querySelectorAll<HTMLElement>(`.media-card[data-media-path="${id}"]`)];
const row = (id: string) => cards(id).map(words).join(" | ");

/** The tip behind a help mark, found by the thing it is about. */
const tip = (page: Page, about: string) =>
  document.getElementById(page.find(`About ${about}`, "button").getAttribute("aria-describedby") ?? "")?.textContent ?? "";

// Mutation: drop the Covered pill from `MediaPathCard`: the standup cards read only their Tags.
for (const [where, page, address] of [
  ["Settings > Storage", settings, "/settings/storage"],
] as const) {
  test(`${where}: a Media path the paths above it cover reads Covered, its mark naming them`, async () => {
    const shown = await mount(page, address, answers({ standup: ["films", "shows"] }));
    assert.equal(cards("standup").length, 2);
    for (const card of cards("standup")) assert.match(words(card), /Covered/);
    assert.equal(tip(shown, "standup covered"), HINTS["storage.covered"].replace("{by}", "films, shows"));
    for (const id of ["films", "shows"]) assert.doesNotMatch(row(id), /Covered/, id);
  });
}

// Mutation: judge the rules on the page (an earlier rule of the Kind with no Tag covers it): the row reads Covered.
test("the same rules read no Covered when the server serves no verdict", async () => {
  await mount(settings, "/settings/storage", answers({}));
  for (const [id] of RULES) assert.doesNotMatch(row(id), /Covered/, id);
});

// #1890: a screen reader lists controls by name, so a row's control names its row. Mutations: the placement mark's
// `about` back to `${id} placement`: the tip lookup fails; Remove… with no row in its name: the repeat check fails.
test("no two controls on Settings > Storage share a name, and a placement mark names its method and Media path", async () => {
  const given = answers({});
  // A filesystem from Config makes the methods known, so the row shows its first one.
  for (const path of (given.media_path_list as { media_paths: { storage: object }[] }).media_paths) path.storage = { filesystem: "ext4" };
  const page = await mount(settings, "/settings/storage", given);
  const names = page
    .findAll((element) => element.tagName === "BUTTON" && !(element as HTMLButtonElement).disabled)
    .map((button) => button.getAttribute("aria-label") ?? words(button));
  assert.deepEqual(names.filter((name, at) => names.indexOf(name) !== at), []);
  assert.equal(tip(page, "Hard link on standup"), HINTS["placement.hardlink"]);
});

const fallback = (kind: string) => document.querySelector<HTMLElement>(`.media-column[data-kind="${kind}"] .media-default`) as HTMLElement;

// #2205: a Default reads Covered when the server sends its Kind's untagged Titles to a Catch-all above it. Mutations:
// Covered read from `default_for`, or from the rules on the page: the films Default reads no Covered.
test("a Default the server passes over for a Catch-all reads Covered, its mark naming the Catch-all", async () => {
  const given = answers({}, { standup: ["film"], shows: ["show"] }, { films: ["film", "show"] });
  const items = (given.config_list as { kinds: { items: { item: Record<string, unknown> }[] }[] }).kinds[0].items[0].item;
  Object.assign(items, { default_for_films: "films", default_for_shows: "shows" });
  const page = await mount(settings, "/settings/storage", given);
  assert.match(words(fallback("film")), /Covered/);
  assert.equal(tip(page, "films covered in Every other film"), HINTS["storage.covered"].replace("{by}", "standup"));
  assert.doesNotMatch(words(fallback("show")), /Covered/);
});
