// pnpm test
// #1891: an empty list reads one way on every page (ui.md, "An empty list reads one way").
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const library = {
  title_list: { items: [], total: 0, next_offset: null, media_paths: [], all: 4 },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
};
const wants = {
  want_list: { items: [], total: 0, next_offset: null, by_state: [{ state: "missing", wants: 2 }], open: 2 },
  job_list: { items: [], total: 0, next_offset: null },
};
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "film", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };
const activity = {
  feed_list: { feeds: [] },
  job_list: { items: [], next_offset: null, total: 0 },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  title_get: { title: TITLE },
};

const clears = (page: Page) => page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Clear filters");

// Mutation: Library passing `clear` to FilterChips while empty: two Clear filters.
for (const [name, Shown, address, answers] of [
  ["the Library", Library, "/?name=zzz&kind=show", library],
  ["Wants", Wants, "/wants?name=zzz&state=all", wants],
  ["Activity", Activity, `/activity?title=${TITLE.id}&event=wants`, activity],
] as const) {
  test(`${name} filtered to nothing reads Nothing matches with one Clear filters, which clears them`, async () => {
    const page = await mount(Shown, address, answers);
    assert.match(page.text(), /Nothing matches/);
    assert.equal(clears(page).length, 1);
    await page.click(clears(page)[0]!);
    assert.equal(page.address().split("?")[1] ?? "", "");
  });
}

test("an unfiltered empty list reads No and what it lists", async () => {
  assert.match((await mount(Wants, "/wants", { ...wants, want_list: { ...wants.want_list, by_state: [], open: 0 } })).text(), /No Wants/);
  assert.match((await mount(Activity, "/activity", activity)).text(), /No Jobs running.*No Events/);
});

const filters = (page: Page) =>
  page.findAll((element) => ["INPUT", "SELECT"].includes(element.tagName) || element.getAttribute("aria-label") === "State");

// Mutation: Wants' toolbar and tabs drawn whatever `none` says: the name box, sort and State tabs show.
test("Wants with no Want at all reads No Wants with no tabs, filter or sort", async () => {
  const page = await mount(Wants, "/wants", { ...wants, want_list: { ...wants.want_list, by_state: [], open: 0 } });
  assert.match(page.text(), /No Wants/);
  assert.deepEqual(filters(page).map((element) => element.getAttribute("aria-label")), []);
});

// Mutation: `none` without its count check: Open empty hides the All tab that holds 2.
test("Wants with only closed Wants keeps its tabs and filters on an empty Open", async () => {
  const page = await mount(Wants, "/wants", { ...wants, want_list: { ...wants.want_list, by_state: [{ state: "available", wants: 2 }], open: 0 } });
  assert.match(page.text(), /No open Wants/);
  assert.deepEqual(filters(page).map((element) => element.getAttribute("aria-label")), ["State", "Filter by name", "Sort"]);
});

// #2468. Mutation: the Open tab's empty line always "No Wants": the canceled case reads it.
test("Wants' empty Open tab beside a canceled Want does not read No Wants; with no Want at all it does", async () => {
  const canceled = await mount(Wants, "/wants", { ...wants, want_list: { ...wants.want_list, by_state: [{ state: "canceled", wants: 1 }], open: 0 } });
  assert.doesNotMatch(canceled.text(), /No Wants/);
  assert.match(canceled.text(), /No open Wants/);
  const none = await mount(Wants, "/wants", { ...wants, want_list: { ...wants.want_list, by_state: [], open: 0 } });
  assert.match(none.text(), /No Wants/);
});

// Mutation: Library's FilterBar drawn whatever `none` says.
test("the Library with no Title reads No Titles with no filter or sort", async () => {
  const page = await mount(Library, "/", { ...library, title_list: { ...library.title_list, all: 0 } });
  assert.match(page.text(), /No Titles/);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Filter by name").length, 0);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Sort").length, 0);
});

// #2454: a Media path's tab is no filter. Mutation: the empty line chosen by `filtered`, which counts the tab:
// Nothing matches and Clear filters show.
test("an empty Media path's tab with no filter reads No Titles with no Clear filters", async () => {
  const tabs = { ...library.title_list, media_paths: [{ media_path_id: "films", titles: 4 }, { media_path_id: "stage", titles: 0 }] };
  const page = await mount(Library, "/?media_path=stage", { ...library, title_list: tabs });
  assert.match(page.text(), /No Titles/);
  assert.doesNotMatch(page.text(), /Nothing matches/);
  assert.equal(clears(page).length, 0);
});

function sources(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return sources(path);
    return /\.tsx?$/.test(entry.name) ? [path] : [];
  });
}

// Mutation: Library's empty back to <Empty title="Library empty" />.
test("every Empty says No and what it lists; only NoMatches says Nothing matches", () => {
  const src = join(import.meta.dirname, "..", "src");
  const wrong: string[] = [];
  for (const path of sources(src)) {
    const code = readFileSync(path, "utf8");
    const name = path.slice(src.length + 1);
    for (const match of code.matchAll(/<Empty title="([^"]*)"/g)) {
      if (!/^No [A-Za-z ]+$/.test(match[1]) && !(name === "common.tsx" && ["Nothing matches", "Not found"].includes(match[1]))) {
        wrong.push(`${name}: ${match[1]}`);
      }
    }
    if (name !== "common.tsx" && /Nothing matches/.test(code)) wrong.push(`${name}: Nothing matches outside NoMatches`);
  }
  assert.deepEqual(wrong, []);
});
