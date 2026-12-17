// pnpm test
// #1852: a Secret already set under a field's own name reads set, and Add Tracker saves with the field empty.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { secretNamed } from "../src/secret-typed.ts";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { SECRET_MASK } = await load<{ SECRET_MASK: string }>("fields.tsx");
const { Secrets } = await load<{ Secrets: ComponentType }>("pages/Secrets.tsx");

test("Advanced names a setting keyed as its Secret by its page, not the same name again", async () => {
  const use = (field: string) => ({ by: "settings", field });
  const page = await mount(() => createElement(Secrets), "/settings/advanced", {
    secret_list: {
      secrets: [
        { name: "tmdb.api_key", set: true, used_by: [use("tmdb.api_key")] },
        { name: "tvdb.spare", set: true, used_by: [use("tvdb.api_key")] },
      ],
    },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    config_list: { kinds: [] },
  });
  const usedBy = (name: string) => page.findAll((element) => element.tagName === "TR" && element.textContent?.startsWith(name) === true)[0]?.lastElementChild?.previousElementSibling?.textContent;
  assert.equal(usedBy("tmdb.api_key"), "Metadata");
  assert.equal(usedBy("tvdb.spare"), "tvdb.api_key");
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

test("a field left empty takes its own; null on a nullable field takes none", () => {
  assert.equal(secretNamed("tmdb.other", true, "tmdb.api_key"), "tmdb.other");
  assert.equal(secretNamed("", false, "tracker.x.site.access.username"), "tracker.x.site.access.username");
  assert.equal(secretNamed(undefined, true, "tmdb.api_key"), "tmdb.api_key");
  assert.equal(secretNamed(null, false, "qbittorrent.login.password"), "qbittorrent.login.password");
  assert.equal(secretNamed(null, true, "tmdb.api_key"), null);
});

const set = (name: string) => ({ name, set: true, used_by: [] });

test("Add Tracker shows Secrets set under its own names as stored and saves with them left empty", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "new" }), "/settings/trackers/new", {
    adapter_list: { adapters: [{ id: "quietarchive", name: "Quiet Archive", origin: "added", access: ["username", "password"], sign_in: [], url: "https://quietarchive.example/", rate_limit: { calls: "10/m", burst: 5 }, used_for: ["film", "show"] }] },
    tracker_list: {
      trackers: [],
    },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [] }] },
    config_schema: {
      fields: {
        tracker: [
          field("site", "group", {
            required: true,
            fields: [
              field("site.url", "text", { required: true }),
              field("site.access", "map", { expects: "keys and values", item: field("", "secret", { expects: "a Secret's name" }) }),
            ],
          }),
        ],
      },
      kinds: {},
    },
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
    secret_list: { secrets: [set("tracker.quietarchive.site.access.username"), set("tracker.quietarchive.site.access.password")] },
    settings_save: { errors: [], config: [], secrets: [], settings: [], restarting: false, change: null },
  });
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "quietarchive");
  for (const name of ["site.access.username", "site.access.password"]) {
    assert.equal(page.find<HTMLInputElement>(name, "input").placeholder, SECRET_MASK, name);
  }
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Add")[0] as HTMLElement);
  const save = calls.find((call) => call.name === "settings_save");
  const sent = (save?.args.config as { item: { site: { access: unknown } } }[] | undefined)?.[0]?.item.site.access;
  assert.deepEqual(sent, { username: "", password: "" });
  assert.deepEqual(save?.args.secrets ?? {}, {});
});
