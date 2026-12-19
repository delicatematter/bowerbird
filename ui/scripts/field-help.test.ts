// pnpm test
// #1805: a typed field shows its form before anything is typed, and each Seeding condition has its own question mark.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", example: null, ...more }) as Field;

const SEEDING = field("seeding", "group", {
  nullable: true,
  description: "When Bowerbird removes this Tracker's downloads.",
  fields: [
    field("seeding.managed", "switch", { required: true, description: "Bowerbird removes this Tracker's downloads." }),
    field("seeding.ratio", "number", { nullable: true, example: "2", description: "Removed once its upload ratio reaches this." }),
    field("seeding.seed_time", "span", { nullable: true, example: "7d", description: "Removed once it has seeded this long." }),
    field("seeding.remove_when", "choice", { choices: ["any", "all"], description: "Remove at the first condition met, or once all are." }),
  ],
});

const page = (seeding: unknown) =>
  mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", {
    adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
    tracker_list: {
      trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: true }, standing: "none" }],
    },
    config_list: {
      kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item: { adapter: "lanternhall", site: { url: "https://lanternhall.example/" }, seeding } }] }],
    },
    config_schema: {
      fields: {
        tracker: [
          field("site", "group", { required: true, fields: [field("site.url", "text", { required: true, example: "https://tracker.example/" })] }),
          SEEDING,
        ],
      },
      kinds: {},
    },
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
  });

test("each condition switched on shows its form and its own question mark", async () => {
  const shown = await page({ managed: true, ratio: null, seed_time: null });
  for (const [key, example] of [
    ["seeding.ratio", "2"],
    ["seeding.seed_time", "7d"],
  ]) {
    assert.equal(shown.find<HTMLInputElement>(key, "input").placeholder, example, key);
    assert.equal(shown.findAll((element) => (element.getAttribute("aria-label") ?? "").startsWith(`About ${key}`)).length, 1, key);
  }
  assert.equal(shown.findAll((element) => (element.getAttribute("aria-label") ?? "").startsWith("About seeding.remove_when")).length, 1);
});

test("an emptied text field shows its example", async () => {
  const shown = await page(undefined);
  const url = shown.find<HTMLInputElement>("site.url", "input");
  await shown.type(url, "");
  assert.equal(url.placeholder, "https://tracker.example/");
});
