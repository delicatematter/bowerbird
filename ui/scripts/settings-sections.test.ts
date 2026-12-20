// pnpm test
// #2958: a Settings section is a plain h2 and always open, however many sections the page draws.
// Mutation: `Values` drawing its h2 as a button with aria-expanded fails this test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

// Advanced homes five groups, one more than the old limit of four open.
const GROUPS: [string, string][] = [
  ["observability", "observability.endpoint"],
  ["retention", "retention.events"],
  ["serve", "serve.port"],
  ["tmdb", "tmdb.rate_limit"],
  ["tvdb", "tvdb.pin"],
];

test("every section of a page with many draws open, under a plain h2", async () => {
  const fields = GROUPS.map(([group, key]) => field(group, "group", { fields: [field(key, "text")] }));
  const page = await mount(() => createElement(SettingsSubpage, { page: "advanced", user: {} as User, onChanged: () => {} }), "/settings/advanced", {
    settings_get: { fields, values: {}, origins: {}, restarting: false },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    secret_list: { secrets: [] },
    system_info: { version: "0.1.0", commit: "unknown", certificate: { state: "off" } },
  });
  const sections = page.findAll((element) => element.dataset.section !== undefined && element.classList.contains("panel"));
  assert.equal(sections.length, GROUPS.length);
  for (const section of sections) {
    const head = section.querySelector("h2");
    assert.ok(head && head.querySelector("button") === null, `${section.dataset.section}: a plain h2`);
    assert.equal(section.querySelectorAll("[aria-expanded]").length, 0);
    assert.ok(section.querySelector(".field[data-key]"), `${section.dataset.section}: its row is drawn`);
  }
});

test("Metadata's Relay row has a key with a base, under the Sources h2", async () => {
  const fields = [
    field("metadata", "group", { fields: [field("metadata.films", "choice", { choices: ["tmdb", "relay"], default: "relay" }), field("metadata.shows", "choice", { choices: ["tmdb", "skyhook", "relay"], default: "relay" })] }),
    field("relay", "group", { fields: [field("relay.address", "text")] }),
  ];
  const page = await mount(() => createElement(SettingsSubpage, { page: "metadata", user: {} as User, onChanged: () => {} }), "/settings/metadata", {
    settings_get: { fields, values: { metadata: { films: "relay", shows: "relay" } }, origins: {}, restarting: false },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    secret_list: { secrets: [] },
    system_info: { films_source: "relay", shows_source: "relay", install_id: "made-up-install", certificate: { state: "off" } },
  });
  const row = page.findAll((element) => element.matches(".field") && element.dataset.key === "metadata.films")[0];
  assert.ok(row, "the Relay row");
  assert.deepEqual([...row.querySelectorAll(".field-key")].map((key) => words(key as HTMLElement)), ["metadata.films", "metadata.shows"]);
  const heads = [...(row.closest(".panel") as HTMLElement).querySelectorAll("h2")].map(words);
  assert.deepEqual(heads, ["Sources"]);
});
