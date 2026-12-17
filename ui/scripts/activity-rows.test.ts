// pnpm test
// #2460: a Job's story lists each Release it saw once, its reason in the row. #2459: a Feed's state reads on one
// line at 1440, and a folded Event's text starts where every other Event's does.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = {
  id: "title_quietorchard00000", ids: {}, kind: "film", name: "Quiet Orchard", needs_pick: false, never_upgrade: false,
  profile_id: "hd", removed: false, tags: [], year: 2021,
};
const TRACKER = { id: "juniperbay", name: "Juniper Bay" };
const SEEN = [
  ["Quiet.Orchard.2021.1080p.WEB-DL-DEAD", "too few seeders"],
  ["Quiet.Orchard.2021.720p.BluRay-LOW", "no Level for 720p"],
  ["Quiet.Orchard.2021.1080p.HDTV.HUN-GRP", "in other languages"],
] as const;

const judged = ([name, why]: readonly [string, string]) => ({
  stage: "decide", step: "judge", outcome: "rejected", reason: why, release_name: name, happened_at: AT,
  detail: {
    name: "judged", indexer_id: TRACKER.id, level: null, level_name: null, on_target: false, parts: 1, per_hour: null,
    revision: 1, ruled_out: { kind: "rule" }, ruled_out_words: why, rules: [], running_assumed: false, seeders: 0,
    size: 4_000_000_000,
  },
});
const missed = {
  stage: "decide", step: "choose", outcome: "failed", reason: "3 ruled out", happened_at: AT,
  detail: {
    name: "missed",
    missed: {
      job_id: "job_ended", part_ids: [], profile_id: "hd", releases: 3, asked: 1, causes: [], best: null, unsearched: [],
      unsure: [], lead: "3 ruled out", terms: [],
    },
  },
};
const STEPS = [
  { stage: "search", step: "search", outcome: "ok", reason: "", happened_at: AT, detail: { name: "searched", feed: false, indexer_ids: [TRACKER.id], releases: 3 } },
  ...SEEN.map(judged),
  missed,
];
const ENDED = {
  choose_at: null, client_download_id: null, download: null, id: "job_ended", indexer_id: null, last_step: missed,
  needs_help: false, part_ids: [], part_numbers: [], picked: false, placed: null, refusals: [], release_id: null,
  release_name: null, release_quality: null, release_size: null, replaced: [], stage: "decide", state: "failed",
  title: TITLE, title_id: TITLE.id, updated_at: AT, want_id: null,
};
const FEED = {
  dropped: {}, error: null, failing: null, gap_open: false, gap_opened_at: null, has_feed: true, indexer_id: TRACKER.id,
  matched: 0, polled_at: AT, seen: 0, unanswered_since: null, worked_at: AT,
};
const changed = (id: string, change: string) => ({
  id, happened_at: AT, name: "title_changed", by: null, change, title: { ...TITLE, id: `title_${id}` },
});
const added = (id: string) => ({ id, happened_at: AT, name: "want_added", by: null, want: { id: `want_${id}`, title: TITLE } });
const EVENTS = [added("e0"), ...["e1", "e2", "e3"].map((id) => changed(id, "metadata")), added("e4")];

const activity = () =>
  mount(Activity, "/activity", {
    feed_list: { feeds: [FEED] },
    adapter_list: { adapters: [] },
    tracker_list: { trackers: [TRACKER] },
    job_list: (args: Record<string, unknown>) =>
      args.state === "running" ? { items: [], next_offset: null, total: 0 } : { items: [ENDED], next_offset: null, total: 1 },
    job_get: { steps: STEPS },
    event_list: { callers: {}, items: EVENTS, next_offset: null, oldest_at: null, total: EVENTS.length },
  });

// Mutation: the Ruled out table back under Seen: each name is listed twice.
test("a Job that ruled out three Releases lists three rows, each with its reason", async () => {
  const page = await activity();
  await page.click(page.findAll((element) => element.classList.contains("job-head"))[0]!);
  const rows = [...document.querySelectorAll(".story tr")].filter((row) => row.querySelector("code.release"));
  assert.deepEqual(
    rows.map((row) => [words(row.querySelector("code.release")!), words(row.querySelector('[data-label="Why"]')!)]),
    SEEN,
  );
  assert.ok(rows.every((row) => row.classList.contains("off")), "a ruled-out row is dimmed");
});

type Seen = { width: number; feedLines: number; lefts: number[] };

/** The Feed state's lines, its notes left out, and the left edge of each Event's first character. */
const MEASURE = `(() => {
  const chars = (element, skip) => {
    const found = [];
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (skip && node.parentElement.closest(skip)) continue;
      for (let at = 0; at < node.length; at++) {
        if (!node.data[at].trim()) continue;
        const range = document.createRange();
        range.setStart(node, at);
        range.setEnd(node, at + 1);
        const rect = range.getClientRects()[0];
        if (rect) found.push(rect);
      }
    }
    return found;
  };
  const state = document.querySelector(".feeds td:last-child");
  const tops = chars(state, ".cell-note").map((rect) => rect.top).sort((a, b) => a - b);
  const feedLines = tops.filter((top, at) => at === 0 || top > tops[at - 1] + 4).length;
  const lefts = [...document.querySelectorAll(".events tr > td:last-child")].map((cell) => Math.round(chars(cell)[0].left));
  return { width: innerWidth, feedLines, lefts };
})()`;

const WIDTHS = [390, 1024, 1440];

// Mutations: Feeds' widths back to ["12rem", "22rem", null]: the state wraps at 1024 and 1440. The caret's
// negative margin gone: the folded Event's text sits 11 px right of the rest.
test("a Feed's state reads on one line, and every Event's text starts at one left edge", { skip: noChrome }, async () => {
  await activity();
  const body = document.body.innerHTML;
  const seen = await measureAll<Seen[]>(WIDTHS.map((width) => ({ body, width, expression: MEASURE })));
  for (const one of seen) {
    if (one.width >= 1024) assert.equal(one.feedLines, 1, `the Feed's state at ${one.width}`);
    assert.equal(new Set(one.lefts).size, 1, `Event text edges at ${one.width}: ${one.lefts}`);
    assert.equal(one.lefts.length, 3, `three Event rows at ${one.width}`);
  }
});
