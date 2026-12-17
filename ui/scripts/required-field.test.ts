// pnpm test
// #1473: an emptied required field reads Required, as settings_save answers it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const site = (...fields: Field[]) => field("site", "group", { required: true, fields });

const RATE_LIMIT = field("rate_limit", "group", {
  nullable: true,
  expects: "keys and values",
  fields: [
    field("rate_limit.calls", "frequency", { required: true, expects: "a count per time, like 10/m" }),
    field("rate_limit.burst", "integer", { required: true, minimum: 0, expects: "a whole number, at least 0" }),
  ],
});

const ITEM = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" }, rate_limit: { calls: "10/m", burst: 5 } };

const answers = {
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 }, used_for: ["film", "show"] }] },
  tracker_list: {
    trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
  },
  config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item: ITEM }] }] },
  config_schema: { fields: { tracker: [site(field("site.url", "text", { required: true })), RATE_LIMIT] }, kinds: {} },
  feed_list: { feeds: [] },
  media_path_list: { media_paths: [], tags: [] },
};

test("emptying a required number reads required beside it", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", answers);
  const input = page.find<HTMLInputElement>("rate_limit.burst", "input");
  await page.type(input, "");
  const row = page.findAll((element) => element.dataset.key === "rate_limit.burst")[0];
  assert.equal(row?.querySelector(".field-error"), null, "#2200: not while it is being typed in");
  await page.leave(input);
  assert.equal(row?.querySelector(".field-error")?.textContent, "Required");
});

test("Add Tracker shows each refusal beside its field, a key's under access", async () => {
  const refused = (field: string) => ({ kind: "tracker", id: "quietarchive", field, message: "required" });
  const page = await mount(() => createElement(TrackerPage, { id: "new" }), "/settings/trackers/new", {
    ...answers,
    adapter_list: { adapters: [{ id: "quietarchive", name: "Quiet Archive", origin: "added", access: ["api_key"], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 }, used_for: ["film", "show"] }] },
    tracker_list: {
      trackers: [],
    },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [] }] },
    config_schema: {
      fields: {
        tracker: [
          site(
            field("site.url", "text", { required: true }),
            field("site.access", "map", { expects: "keys and values", item: field("", "secret", { expects: "a Secret's name" }) }),
          ),
        ],
      },
      kinds: {},
    },
    secret_list: { secrets: [] },
    settings_save: { errors: [refused("site.url"), refused("site.access.api_key")], config: [], secrets: [], settings: [], restarting: false, change: null },
  });
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "quietarchive");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Add")[0] as HTMLElement);
  const errorAt = (key: string, under = "") => page.findAll((element) => element.dataset.key === key)[0]?.querySelector(`${under} .field-error`)?.textContent;
  assert.equal(errorAt("site.url"), "Required");
  assert.equal(errorAt("site.access", ".access-row"), "Required");
});
