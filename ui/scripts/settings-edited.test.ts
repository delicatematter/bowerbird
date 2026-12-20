// pnpm test
// #2932: on every Settings page an edit not yet saved marks its row with the shared edited mark (`.field.changed` or
// `tr.changed`). A page with no edit of its own says why; a new page fails here until it is listed.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage, SETTINGS } = await load<{ SettingsSubpage: Subpage; SETTINGS: { page: string }[] }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;
const section = (key: string, fields: Field[]) => field(key, "group", { fields });
const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;

/** One text setting homed on its page, and how to edit it. */
const setting = (sectionKey: string, key: string, value = "old"): Edit => ({
  answers: { settings_get: { fields: [section(sectionKey, [field(key, "text")])], values: { [sectionKey]: { [key.slice(sectionKey.length + 1)]: value } }, origins: {} } },
  edit: (page) => page.type(page.find<HTMLInputElement>(key, "input"), "new"),
  row: (page) => page.find<HTMLInputElement>(key, "input"),
});

type Edit = { answers: Answers; edit: (page: Page) => Promise<void>; row: (page: Page) => HTMLElement };

const ENGINE = section("engine", [
  section("engine.points", [field("engine.points.hdr", "integer")]),
  section("engine.min_increase", [field("engine.min_increase.film", "integer")]),
]);

const EDITS: Record<string, Edit | string> = {
  storage: setting("engine", "engine.place_unchecked"),
  tuner: {
    answers: {
      settings_get: { fields: [ENGINE], values: { engine: { points: { hdr: 200 }, min_increase: { film: 100 } } }, origins: {} },
      config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [] }] },
      config_schema: { fields: { profile: [] }, kinds: {} },
      profile_list: { new_want_profile_id: "hd", remove_refused: {}, titles: {}, profiles: [{ id: "hd", origin: "builtin", item: { levels: [] }, levels: [], choose_after: "1h", tolerance: "10%", description: null }] },
      title_list: { all: 0, items: [], media_paths: [], next_offset: null, total: 0 },
    },
    edit: (page) => page.type(page.find<HTMLInputElement>("HDR", "input"), "300"),
    row: (page) => page.find<HTMLInputElement>("HDR", "input"),
  },
  trackers: "a list of Trackers: each is edited on its own page, through the shared Field rows",
  downloads: setting("downloads", "downloads.category"),
  metadata: {
    answers: {
      settings_get: {
        fields: [section("metadata", [field("metadata.films", "choice", { choices: ["relay", "tmdb"] }), field("metadata.shows", "choice", { choices: ["relay", "skyhook"] })])],
        values: { metadata: { films: "relay", shows: "relay" } },
        origins: {},
      },
      secret_list: { secrets: [] },
    },
    edit: (page) => page.click(page.find("Relay", "button")),
    row: (page) => page.find("Relay", "button"),
  },
  account: setting("auth", "auth.session_lifetime"),
  connections: "its connections and servers are edited in dialogs that save at once",
  schedules: setting("trackers", "trackers.backlog_search"),
  warnings: setting("wants", "wants.ask_after"),
  stats: "it shows numbers only",
  advanced: setting("serve", "serve.bind"),
};

test("every Settings page is listed here, with an edit or why it has none", () => {
  assert.deepEqual(SETTINGS.map((entry) => entry.page).sort(), Object.keys(EDITS).sort());
});

// Mutation: `changed` dropped from FieldEditor, the Tuner's Row, or MetadataSources' Relay row: that page fails.
for (const [name, spec] of Object.entries(EDITS)) {
  if (typeof spec === "string") continue;
  test(`an edit on ${name} marks its row as edited`, async () => {
    const page = await mount(() => createElement(SettingsSubpage, { page: name, user: USER, onChanged: () => {} }), `/settings/${name}`, spec.answers);
    const row = () => spec.row(page).closest(".field, tr") as HTMLElement;
    assert.equal(row().classList.contains("changed"), false, "unmarked before the edit");
    await spec.edit(page);
    assert.equal(row().classList.contains("changed"), true);
  });
}
