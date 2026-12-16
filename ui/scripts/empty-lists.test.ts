// node --test scripts/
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
  library_scan: { media_paths: {} },
  warning_list: { items: [], total: 0, next_offset: null },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
};
const wants = {
  want_list: { items: [], total: 0, next_offset: null, by_state: [{ state: "missing", wants: 2 }] },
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
  assert.match((await mount(Wants, "/wants", wants)).text(), /No wants/);
  assert.match((await mount(Activity, "/activity", activity)).text(), /No Jobs running.*No Events/);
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
