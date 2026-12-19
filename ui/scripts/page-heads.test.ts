// pnpm test
// #2007, BEHAVIORS.md 9.25: every page lays out its head one way (`PageHead`), a list's Add ends its heading's line
// (`ListHead`), a key breaks only after a `.`, and an empty list of rows shows no column labels.
// Asserts compare words and flags only: a failed assert on two happy-dom nodes inspects the whole window and runs
// out of memory (#2101). `mount` unmounts the page before, so one page is drawn at a time.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";
import { listed, titleList } from "./listed.ts";

after(done);

const BOUNDED = { timeout: 20_000 };

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "user_1", email: "wren@example.invalid", display_name: "Wren", password: true } as unknown as User;
const subpage = (page: string) => () => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} });

const TITLE = { id: "title_larkspur0000000000", name: "Larkspur", year: 2020, kind: "film", ids: {}, tags: [] };
const NONE = { items: [], total: 0, next_offset: null };

const answers: Answers = {
  title_list: titleList([listed("title_a", 1), listed("title_b", 2), listed("title_c", 3)]),
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: NONE,
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
  want_list: { items: [], total: 2, next_offset: null, by_state: [{ state: "missing", wants: 2 }], open: 2 },
  job_list: NONE,
  download_list: { client: "ready", error: null, items: [], total: 0, next_offset: null },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  title_get: { title: TITLE },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false } }] },
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: "x", items: args.kind === "tracker" ? [{ id: "lanternhall", errors: [], item: { adapter: "x", site: { on: false } } }] : [] }],
  }),
  feed_list: { feeds: [] },
  config_schema: { fields: { jellyfin_sink: [field("url", "text")] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
  secret_list: { secrets: [] },
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: "http://bowerbird.example/mcp" },
  "/auth/session": { oidc: null, setup: false, user: USER },
};

const count = (page: Page, selector: string) => page.findAll((element) => element.matches(selector)).length;

const summary = (page: Page) => {
  const found = page.findAll((element) => element.matches(".page-head > .head-summary"));
  assert.equal(found.length, 1, "one summary in the head");
  return words(found[0]);
};

// Mutation: Trackers draws its "1 of 1 on" as a span of its own after the heading: no summary in the head.
test("Library, Wants, Downloads and Trackers put their summary in one place in the head", BOUNDED, async () => {
  assert.equal(summary(await mount(Library, "/", answers)), "3 Titles");
  assert.equal(summary(await mount(Wants, "/wants", answers)), "2 Wants · Open");
  assert.equal(summary(await mount(Downloads, "/downloads", answers)), "qBittorrent Answering");
  assert.equal(summary(await mount(Trackers, "/settings/trackers", answers)), "0 of 1 on");
});

// #1891: Activity's Title is a filter, so it is a chip, not a summary.
test("Activity filtered to a Title shows it as a chip under the head", BOUNDED, async () => {
  const page = await mount(Activity, `/activity?title=${TITLE.id}`, answers);
  assert.equal(count(page, ".page-head > .head-summary"), 0);
  page.find("Remove Larkspur", "BUTTON");
});

// Mutation: Wants draws its state counts as the head's actions, on the heading's line as Warnings did.
test("tabs sit on the line under the head", BOUNDED, async () => {
  for (const [component, address] of [
    [Library, "/"],
    [Wants, "/wants"],
  ] as const) {
    const page = await mount(component, address, answers);
    assert.equal(count(page, ".page-head .segmented"), 0, `${address}: no tabs in the head`);
    assert.equal(count(page, ".page-head + .head-tabs > .segmented"), 1, `${address}: tabs right under the head`);
  }
});

// Mutation: `ListHead` draws Add before the heading.
for (const [name, adds] of [
  ["storage", 1],
  ["connections", 2],
  ["account", 1],
] as const) {
  test(`Settings > ${name} draws each Add at the end of its list's heading line`, BOUNDED, async () => {
    const page = await mount(subpage(name), `/settings/${name}`, answers);
    const found = page.findAll((element) => element.matches("button.add-button"));
    assert.equal(found.length, adds);
    for (const add of found) {
      const head = add.parentElement;
      assert.equal(head?.matches(".list-head"), true, `${words(add)} sits in a list head`);
      assert.equal(head?.lastElementChild === add, true, `${words(add)} ends its line`);
      assert.equal(head?.querySelector("h2") !== null, true, `${words(add)} shares its line with the heading`);
    }
  });
}

// Mutation: `ListInput` draws its column labels with no row under them.
test("a list of rows with no row shows no column labels", BOUNDED, async () => {
  const mappings = field("qbittorrent.path_mappings", "list", {
    item: field("", "group", { fields: [field("client", "text", { required: true }), field("local", "text", { required: true })] }),
  });
  const page = await mount(subpage("downloads"), "/settings/downloads", {
    ...answers,
    settings_get: { fields: [field("qbittorrent", "group", { fields: [mappings] })], values: { "qbittorrent.path_mappings": [] }, origins: {} },
  });
  assert.equal(page.find("qbittorrent.path_mappings", "DIV").querySelectorAll("th").length, 0);
});

// Mutation: `FieldKey` splits after `_` too, so `replace_not_started_after` breaks inside its name.
test("a key breaks only after a dot, and its help mark stays with its last piece", BOUNDED, async () => {
  const page = await mount(subpage("downloads"), "/settings/downloads", {
    ...answers,
    settings_get: {
      fields: [field("downloads", "group", { fields: [field("downloads.replace_not_started_after", "span", { description: "When." })] })],
      values: {},
      origins: {},
    },
  });
  const key = page.findAll((element) => element.matches(".field-key"))[0];
  assert.equal([...key.querySelectorAll("code")].map((code) => code.textContent).join(""), "downloads.replace_not_started_after");
  assert.deepEqual([...key.querySelectorAll("wbr")].map((wbr) => wbr.previousSibling?.textContent), ["downloads."]);
  const end = key.querySelector(".key-end");
  assert.equal(end?.querySelector("code")?.textContent, "replace_not_started_after");
  assert.equal(end?.querySelector("button.help-mark") !== null, true, "the help mark sits in the unbreaking end");
});

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const tsx = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? tsx(join(dir, entry.name)) : entry.name.endsWith(".tsx") ? [join(dir, entry.name)] : [],
  );

// Mutation: a page draws `<div className="page-head">` itself.
test("only PageHead and ListHead draw a page or list head", () => {
  const drawn = tsx(src)
    .filter((file) => !file.endsWith("page-head.tsx"))
    .filter((file) => /className=["{`][^"}`]*\b(page-head|list-head)(?![\w-])/.test(readFileSync(file, "utf8")));
  assert.deepEqual(drawn, []);
});
