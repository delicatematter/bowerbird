// pnpm test
// #2794: the Library reads every held Title page by page; a Title added between two pages
// shifts the offsets, and the page still lists each Title once.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";
import { listed, titleList } from "./listed.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const rest = {
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
};

test("a Title added between two pages lists every Title once", async () => {
  const rows: object[] = Array.from({ length: 70 }, (_, n) => listed(`title_${n}`, n + 1));
  let pages = 0;
  const title_list = (args: Record<string, unknown>) => {
    const page = titleList(rows)(args);
    // After the first page a newer Title arrives at the head, so the second page repeats the first page's last row.
    if (pages++ === 0) rows.unshift(listed("title_new", 0));
    return page;
  };
  const page = await mount(Library, "/", { ...rest, title_list });
  const summary = page.findAll((element) => element.classList.contains("head-summary"))[0]?.textContent;
  assert.equal(summary, "71 Titles");
  const reads = calls.filter((call) => call.name === "title_list");
  assert.equal(reads.length, 4, "two pages, then the whole list once more");
});
