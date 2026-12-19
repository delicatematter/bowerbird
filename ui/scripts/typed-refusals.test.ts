// pnpm test
// #2467: a Schedule's Every, a new Config item's Name and a new Media path's id refuse once left or sent, never
// while typing (#2200, #2433).
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");
const { ConfigItemForm } = await load<{ ConfigItemForm: ComponentType<{ kind: string; id?: string; back: { to: string; label: string }; onDone: () => void }> }>("pages/SettingsBlocks.tsx");
/** A Config item's form on a page of its own, as a Tracker's is; `new` adds one. */
const ProfilePage = ({ id }: { id: string }) =>
  createElement(ConfigItemForm, { kind: "profile", id: id === "new" ? undefined : id, back: { to: "/settings/storage", label: "Storage" }, onDone: () => {} });
const { SettingsSubpage } = await load<{ SettingsSubpage: ComponentType<{ page: string; user: User; onChanged: () => void }> }>(
  "pages/Settings.tsx",
);

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;
const SAVED = { change: null, config: [], errors: [], restarts: [], secrets: [], settings: [] };
const refusal = (row: Element | undefined) => {
  const error = row?.querySelector(".field-error");
  return error ? words(error) : undefined;
};

const scheduleAnswers = {
  schedule_list: {
    schedules: [{ id: "schedule_feed", name: "feed_poll", description: "", on: true, when: "15m", next_run_at: null, running_since: null, runs: [] }],
  },
};

// Mutation: Row's `wrong` without `shown`: "1" is refused on the way to 15m.
test("an Every on its way to 15m is not refused until its box is left", async () => {
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", scheduleAnswers);
  const every = page.find<HTMLInputElement>("feed_poll every", "input");
  const cell = () => every.closest("td") ?? undefined;
  await page.type(every, "1");
  assert.equal(refusal(cell()), undefined, "nothing while typing");
  assert.equal(every.getAttribute("aria-invalid"), null);
  await page.leave(every);
  assert.equal(refusal(cell()), "A length of time, like 1w2d, 6h or 90s");
});

// Mutation: `save` not setting `tried`: Enter in a box never left sends nothing and says nothing.
test("Enter in an Every never left shows its refusal and sends nothing", async () => {
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", scheduleAnswers);
  const every = page.find<HTMLInputElement>("feed_poll every", "input");
  await page.type(every, "1");
  await page.press(every, "Enter");
  assert.equal(refusal(every.closest("td") ?? undefined), "A length of time, like 1w2d, 6h or 90s");
  assert.equal(calls.filter((call) => call.name === "schedule_set").length, 0);
});

const profileAnswers = {
  profile_list: { profiles: [], titles: {} },
  config_schema: { fields: { profile: [field("levels", "list")] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "small", errors: [], item: {} }] }] },
  settings_save: SAVED,
};

// Mutation: ItemForm's `problem` without `shown`: "small" is refused on the way to small-hd.
test("a new Config item's Name passing a taken one says Taken only once left, with Add off meanwhile", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "new" }), "/settings/storage", profileAnswers);
  const row = () => page.findAll((element) => element.dataset.key === "id")[0];
  const name = row()?.querySelector("input") as HTMLInputElement;
  await page.type(name, "small");
  assert.equal(refusal(row()), undefined, "nothing while typing");
  assert.equal(page.find<HTMLButtonElement>("Add", "button").disabled, true);
  await page.leave(name);
  assert.equal(refusal(row()), "Taken");
  await page.type(name, "small-hd");
  assert.equal(refusal(row()), undefined);
});

// Mutation: Dialog and FormPage not calling `onAttempt`: Enter on a taken Name never left says nothing.
test("Enter on a taken Name never left says Taken", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "new" }), "/settings/storage", profileAnswers);
  const row = () => page.findAll((element) => element.dataset.key === "id")[0];
  const name = row()?.querySelector("input") as HTMLInputElement;
  await page.type(name, "small");
  await page.press(name, "Enter");
  assert.equal(refusal(row()), "Taken");
});

const NONE = { bytes: 0, files: 0, titles: 0 };
const libraryAnswers = {
  media_path_list: {
    held: NONE,
    media_paths: [
      {
        media_path_id: "films",
        path: "/srv/media/films",
        placement: [{ kind: "film" }],
        covered_by: [],
        default_for: [],
        remove_refused: [],
        takes_untagged: [],
        effective_methods: ["hardlink"],
        storage: { filesystem: null },
        probe: { found: "hardlink" },
        held: NONE,
      },
    ],
    tags: [],
  },
  config_list: {
    kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: [{ id: "films", path: "/srv/media/films" }] } }] }],
  },
  config_schema: {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
    kinds: {},
  },
  settings_get: { fields: [], values: {}, origins: {} },
  settings_save: SAVED,
};

// Mutation: MediaPathFields' `nameError` without `left`: "films" is refused on the way to films-hd.
test("a new Media path's id passing a taken one says Taken only once left", async () => {
  const page = await mount(
    () => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} }),
    "/settings/storage",
    libraryAnswers,
  );
  await page.click(page.find("Add Media path", "button"));
  const row = () => document.body.querySelector("[role=dialog] [data-key=id]") ?? undefined;
  const id = row()?.querySelector("input") as HTMLInputElement;
  await page.type(id, "films");
  assert.equal(refusal(row()), undefined, "nothing while typing");
  await page.leave(id);
  assert.equal(refusal(row()), "Taken");
});

// Mutation: `save` not clearing `tried` once it works: after one Save every Every refuses on each key again.
test("after a Save that works, an Every on its way to 15m is not refused until left", async () => {
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", {
    ...scheduleAnswers,
    schedule_set: {},
  });
  const every = () => page.find<HTMLInputElement>("feed_poll every", "input");
  await page.type(every(), "30m");
  await page.press(every(), "Enter");
  assert.equal(calls.filter((call) => call.name === "schedule_set").length, 1);
  await page.type(every(), "1");
  assert.equal(refusal(every().closest("td") ?? undefined), undefined, "nothing while typing");
});
