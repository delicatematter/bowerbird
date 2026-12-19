// pnpm test
// #1854: the Library item is one per instance. Settings > Storage shows its fields with no Remove, which would drop every
// Media path at once, and no Settings page shows a Config file's path.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, isBin, load, mount, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const NO_SETTINGS = { fields: [], values: {}, origins: {} };
const subpage = (page: string) => () => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} });

// A Media path named after its folder `/library`.
const IDS = ["films", "library"];
const status = (id: string) => ({
  media_path_id: id,
  path: `/srv/${id}`,
  placement: [],
  default_for: [],
  takes_untagged: ({ films: ["film"], shows: ["show"] } as Record<string, string[]>)[id] ?? [],
  effective_methods: ["hardlink"],
  storage: { filesystem: null },
  probe: null,
  held: { bytes: 0, files: 0, titles: 0 },
});
const library = (): Answers => ({
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: IDS.map(status), tags: [] },
  config_list: {
    kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: IDS.map((id) => ({ id, path: `/srv/${id}` })), max_gone: 20 } }] }],
  },
  config_schema: {
    fields: {
      library: [
        field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) }),
        field("max_gone", "number"),
      ],
    },
    kinds: {},
  },
  settings_get: NO_SETTINGS,
});

const removes = (page: Awaited<ReturnType<typeof mount>>) =>
  page.findAll((element) => isBin(element) && (element.getAttribute("aria-label") ?? "").startsWith("Remove ")).map((button) => button.getAttribute("aria-label") ?? words(button));

test("Settings > Storage shows the Library item's fields with no Remove and no file path", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library());
  assert.ok(page.find("max_gone", "input"), "the Library item's own field shows");
  assert.deepEqual(removes(page), ["Remove Media path films", "Remove Media path library"]);
  assert.doesNotMatch(page.text(), /\.yaml|config\//);
});

test("a Config item's row shows no file path", async () => {
  const page = await mount(subpage("connections"), "/settings/connections", {
    config_list: { kinds: [{ kind: "jellyfin_sink", folder: "jellyfin_sinks", items: [{ id: "den", errors: [], item: { url: "http://jellyfin.example:8096/" } }] }] },
    config_schema: { fields: { jellyfin_sink: [field("url", "text", { required: true })] }, kinds: {} },
    settings_get: NO_SETTINGS,
    jellyfin_test: { sinks: { den: "ready" } },
  });
  assert.match(page.text(), /den/);
  assert.doesNotMatch(page.text(), /\.yaml|jellyfin_sinks\//);
});
