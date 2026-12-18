// pnpm test
// #2008: a Field says beside its key whether its value is the default, from the file, or locked.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { ConfigItemForm } = await load<{ ConfigItemForm: ComponentType<{ kind: string; id?: string; back: { to: string; label: string }; onDone: () => void }> }>("pages/SettingsBlocks.tsx");
/** A Config item's form on a page of its own, as a Tracker's is; `new` adds one. */
const ProfilePage = ({ id }: { id: string }) =>
  createElement(ConfigItemForm, { kind: "profile", id: id === "new" ? undefined : id, back: { to: "/settings/storage", label: "Storage" }, onDone: () => {} });
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

/** The Origin word beside `key`, if any. */
const originAt = (page: Page, key: string) => {
  const row = page.findAll((element) => element.dataset.key === key)[0];
  assert.ok(row, `nothing at ${key}`);
  const mark = row.querySelector(".field-key .origin-mark .origin-word");
  return mark ? words(mark) : undefined;
};

const CHOOSE_AFTER = field("choose_after", "span", { nullable: true, default: "1h", expects: "a length of time" });
const TOLERANCE = field("tolerance", "percent", { nullable: true, default: "20%", expects: "a percentage" });

test("a Config item's field at its default reads default, and a set one nothing", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/storage", {
    profile_list: { profiles: [], titles: {} },
    config_schema: { fields: { profile: [CHOOSE_AFTER, TOLERANCE] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: { tolerance: "15%" } }] }] },
  });
  assert.equal(originAt(page, "choose_after"), "Default");
  assert.equal(page.find<HTMLInputElement>("choose_after", "input").value, "1h", "the default as the value, not a placeholder");
  assert.equal(originAt(page, "tolerance"), undefined);
  await page.click(page.find("Reset tolerance to: 20%", "button"));
  assert.equal(originAt(page, "tolerance"), "Default");
});

const SAVED = { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] };
const STALLED = field("downloads.replace_stalled_after", "span", { default: "1d", expects: "a length of time" });
const LISTEN = field("downloads.listen", "text", { locked: "Set by BOWERBIRD_DOWNLOADS__LISTEN" });

test("a setting saved into the file reads file, its input where it was", async () => {
  let origins: Record<string, string> = {};
  let stalled = "1d";
  const answers = {
    settings_get: () => ({ fields: [field("downloads", "group", { fields: [STALLED, LISTEN] })], values: { downloads: { replace_stalled_after: stalled, listen: "x" } }, origins }),
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    settings_save: () => {
      stalled = "2d";
      origins = { "downloads.replace_stalled_after": "file /state/settings.yaml" };
      return SAVED;
    },
  };
  const open = () => mount(() => createElement(SettingsSubpage, { page: "downloads", user: {} as User, onChanged: () => {} }), "/settings/downloads", answers);
  const value = (page: Page) =>
    [...(page.findAll((element) => element.dataset.key === "downloads.replace_stalled_after")[0]?.querySelector(".field-value")?.children ?? [])].map(
      (child) => `${child.tagName}.${child.className}`,
    );
  const page = await open();
  assert.equal(originAt(page, "downloads.replace_stalled_after"), "Default");
  assert.equal(originAt(page, "downloads.listen"), "Locked");
  const before = value(page);
  await page.type(page.find<HTMLInputElement>("downloads.replace_stalled_after", "input"), "2d");
  await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save")[0] as HTMLElement);
  // Read again as a reload does: a re-read after a save waits on a timer.
  const after = await open();
  assert.equal(originAt(after, "downloads.replace_stalled_after"), "File");
  assert.deepEqual(value(after), before, "the mark adds nothing beside the input");
});

const { SettingsLayout } = await load<{ SettingsLayout: ComponentType<{ path: string; children: ReactNode }> }>("pages/Settings.tsx");

const LONG = "downloads.replace_stalled_download_after";

// One of every field kind under a long last name, marked default, locked or nothing.
const KINDS = [
  field("downloads.upgrade_language_when_done", "switch", { default: true, description: "Swap a done Want for a better language." }),
  field(LONG, "span", { default: "1d", expects: "a length of time", description: "When a stalled download is replaced." }),
  field("downloads.most_downloads_at_once_per_tracker", "integer", { default: 3, expects: "a whole number" }),
  field("downloads.preferred_resolution_when_unsure", "choice", { default: "1080p", choices: ["720p", "1080p", "2160p"] }),
  field("downloads.languages_in_order_of_preference", "list", { item: field("", "text"), locked: "Set by BOWERBIRD_DOWNLOADS__LANGUAGES" }),
  field("downloads.download_client_password_secret", "secret", { nullable: true, locked: "Set by BOWERBIRD_DOWNLOADS__PASSWORD" }),
  field("downloads.languages_spoken_by_the_household", "list", { item: field("", "text") }),
  field("downloads.metadata_source_password_secret", "secret", { nullable: true }),
];

type Overlaps = { fields: number; origins: number; overlaps: string[] };

/** Each field whose key, help mark or Origin mark shares a pixel with a control in its row. */
const OVERLAPS = `(() => {
  const box = (element) => [...element.getClientRects()].filter((rect) => rect.width > 0 && rect.height > 0);
  const meet = (a, b) => a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
  const overlaps = [];
  const fields = document.querySelectorAll(".field");
  for (const row of fields) {
    const marks = [...row.querySelectorAll(".field-key code, .field-key .help-mark, .field-key .origin-mark")].flatMap(box);
    const controls = [...row.querySelectorAll(".field-value > *")].flatMap(box);
    if (marks.some((mark) => controls.some((control) => meet(mark, control)))) overlaps.push(row.dataset.key);
  }
  return { fields: fields.length, origins: document.querySelectorAll(".field-key .origin-mark").length, overlaps };
})()`;

// #2179, #2617. Mutations: `.field`'s key column back to `minmax(140px, 210px)`: the long keys run under
// their controls at 1440 and 1920; no `origin-room`: the edited row shrinks.
test("no field's control covers its key, help mark or Origin mark at 1440, 1920 or 390, and default going moves nothing", { skip: noChrome }, async () => {
  const page = await mount(
    () => createElement(SettingsLayout, { path: "/settings/downloads" }, createElement(SettingsSubpage, { page: "downloads", user: {} as User, onChanged: () => {} })),
    "/settings/downloads",
    {
      settings_get: { fields: [field("downloads", "group", { fields: KINDS })], values: { downloads: {} }, origins: {} },
      config_list: { kinds: [] },
      config_schema: { fields: {}, kinds: {} },
      secret_list: { secrets: [] },
    },
  );
  assert.equal(originAt(page, "downloads.upgrade_language_when_done"), "Default");
  assert.equal(originAt(page, "downloads.download_client_password_secret"), "Locked");
  const HEIGHTS = `[...document.querySelectorAll(".field")].map((row) => row.offsetHeight)`;
  const marked = document.body.innerHTML;
  await page.type(page.find<HTMLInputElement>(LONG, "input"), "2d");
  await page.click(page.find("downloads.upgrade_language_when_done", "button"));
  assert.equal(originAt(page, LONG), undefined);
  assert.equal(originAt(page, "downloads.upgrade_language_when_done"), undefined);
  const WIDTHS = [1440, 1920, 390];
  const [before, after, ...seen] = await measureAll<[number[], number[], ...Overlaps[]]>([
    { body: marked, width: 1440, expression: HEIGHTS },
    { body: document.body.innerHTML, width: 1440, expression: HEIGHTS },
    ...WIDTHS.map((width) => ({ body: marked, width, expression: OVERLAPS })),
  ]);
  WIDTHS.forEach((width, at) => assert.deepEqual(seen[at], { fields: KINDS.length, origins: 6, overlaps: [] }, `at ${width} px`));
  assert.deepEqual(after, before, "default going moves nothing");
});
