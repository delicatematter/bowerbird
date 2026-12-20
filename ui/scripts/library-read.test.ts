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

test("the rest of a long Library is asked at once, in even pages", async () => {
  const rows: object[] = Array.from({ length: 1_200 }, (_, n) => listed(`title_${n}`, n + 1));
  const answer = titleList(rows);
  // The later pages answer only once all of them are asked: one after another, the first would wait for ever.
  const waiting: (() => void)[] = [];
  const title_list = (args: Record<string, unknown>) => {
    if (args.offset === 0) return answer(args);
    return new Promise((resolve) => {
      waiting.push(() => resolve(answer(args)));
      if (waiting.length === 3) waiting.forEach((release) => release());
    });
  };
  const page = await mount(Library, "/", { ...rest, title_list });
  const summary = page.findAll((element) => element.classList.contains("head-summary"))[0]?.textContent;
  assert.equal(summary, "1200 Titles");
  const reads = calls.filter((call) => call.name === "title_list").map((call) => [call.args.offset, call.args.limit]);
  assert.deepEqual(reads, [
    [0, 60],
    [60, 380],
    [440, 380],
    [820, 500],
  ]);
});

test("the Library asks each question once as its parts appear", async () => {
  const rows: object[] = Array.from({ length: 3 }, (_, n) => listed(`title_${n}`, n + 1, { media_path_id: "movies" }));
  // A Media path: the head's Scan is drawn once `media_path_list` has answered, and reads it too.
  const movies = { effective_methods: [], held: { bytes: 0, files: 0, titles: 0 }, last_scan: null, media_path_id: "movies", path: "/media/movies", placement: [], storage: {} };
  const media_path_list = { media_paths: [movies], held: { files: 3, bytes: 0 }, tags: [] };
  await mount(Library, "/", { ...rest, media_path_list, title_list: titleList(rows, ["movies"]) });
  const asked = new Map<string, number>();
  for (const call of calls) {
    const question = `${call.name} ${JSON.stringify(call.args)}`;
    asked.set(question, (asked.get(question) ?? 0) + 1);
  }
  assert.deepEqual(
    [...asked].filter(([, times]) => times > 1),
    [],
  );
  assert.equal(calls.filter((call) => call.name === "match_attempt_list").length, 2, "Needs a match, and No match with its count");
});

// #2842: the tabs count the rows, so no page asks the server to place every Title.
test("the Library asks title_list for no counts", async () => {
  const rows: object[] = Array.from({ length: 70 }, (_, n) => listed(`title_${n}`, n + 1));
  await mount(Library, "/", { ...rest, title_list: titleList(rows) });
  const asked = calls.filter((call) => call.name === "title_list").map((call) => call.args.counts);
  assert.ok(asked.length > 0);
  assert.ok(asked.every((counts) => counts === false), JSON.stringify(asked));
});
