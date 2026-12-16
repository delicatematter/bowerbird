// node --test scripts/
// #1602: each refusal a save answers reads beside what it names, where the input has no place of its own for it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, SaveFieldError } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

// A row holding a list is not flat, so the list is drawn as raw JSON.
const RULES = field("rules", "list", {
  item: field("", "group", { fields: [field("name", "text"), field("tags", "list", { item: field("", "text") })] }),
});
const LIMIT = field("limit", "group", { fields: [field("limit.calls", "frequency"), field("limit.burst", "integer")] });
const NOTE = field("note", "text", { nullable: true });
const PROFILE = { note: "made-up", limit: { calls: "10/m", burst: 5 }, rules: [{ name: "one", tags: ["a"] }, { name: "two", tags: [] }] };

/** The Profile page after an edit and a Save that `refused` answers. */
async function savedProfile(refused: Pick<SaveFieldError, "field" | "message">[]): Promise<Page> {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/profiles/made-up", {
    profile_list: { profiles: [], titles: {} },
    config_schema: { fields: { profile: [NOTE, LIMIT, RULES] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: PROFILE }] }] },
    settings_save: { errors: refused.map((error) => ({ kind: "profile", id: "made-up", ...error })) },
  });
  await page.type(page.find<HTMLInputElement>("note", "input"), "changed");
  await page.click(page.find("Save", "button"));
  return page;
}

const at = (page: Page, key: string) => {
  const found = page.findAll((element) => element.dataset.key === key)[0];
  assert.ok(found, `nothing at ${key}`);
  return words(found);
};

test("each refusal inside a raw list reads under that list, with the key it names", async () => {
  const page = await savedProfile([
    { field: "rules.1", message: "needs a tag" },
    { field: "rules.0.tags.0", message: "not a tag" },
  ]);
  const box = page.find<HTMLTextAreaElement>("rules", "textarea").closest(".any-input");
  assert.ok(box);
  assert.match(words(box), /rules\.1 needs a tag/);
  assert.match(words(box), /rules\.0\.tags\.0 not a tag/);
});

test("a refusal naming a group reads on the group", async () => {
  const page = await savedProfile([{ field: "limit", message: "burst under calls" }]);
  assert.match(at(page, "limit"), /burst under calls/);
});

test("a refusal naming one of a Tracker's rules reads on its rules", async () => {
  const rule = field("", "group", { fields: [field("kind", "choice", { choices: ["film", "show"] }), field("tags", "list", { item: field("", "text") })] });
  const item = { script: "lanternhall", site: { url: "https://lanternhall.example/" }, searching: { used_for: [{ kind: "film" }] } };
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", {
    tracker_list: {
      scripts: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }],
      trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
    },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item }] }] },
    config_schema: {
      fields: {
        tracker: [
          field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] }),
          field("searching", "group", { fields: [field("searching.used_for", "list", { item: rule })] }),
        ],
      },
      kinds: {},
    },
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
    settings_save: { errors: [{ kind: "tracker", id: "lanternhall", field: "searching.used_for.0.tags", message: "no such Tag" }] },
  });
  await page.type(page.find<HTMLInputElement>("site.url", "input"), "https://lanternhall.example/new");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0] as HTMLElement);
  assert.match(at(page, "searching.used_for"), /no such Tag/);
});
