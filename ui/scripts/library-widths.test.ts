// pnpm test
// The Library's tabs and cards laid out in headless Chrome: a long Media path's tab keeps its count
// inside the bar at 390 (#2452), and a short genre stays whole beside a rating and year at 768 (#2464).
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const LONG = "archive-of-older-documentary-films-and-television-specials-x";

const card = (id: string, name: string, genre: string) => ({
  title: { id, kind: "film", name, year: 2002, ids: {}, profile_id: null, never_upgrade: false, removed: false, needs_pick: false, tags: [], genre, rating: 6.2 },
  bytes: 2_000_000_000,
  downloads: [],
  held: true,
  not_found: 0,
  parts_available: 1,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: "1080p",
  unchecked: null,
  upgrading: false,
  want_state: null,
});

const items = [card("title_paperlanterns0000", "Paper Lanterns", "Adventure"), card("title_quietorchard00000", "Quiet Orchard", "Comedy")];

const answers = {
  title_list: { items, total: 2, all: 2, next_offset: null, media_paths: [{ media_path_id: "films", titles: 2 }, { media_path_id: LONG, titles: 0 }] },
  onboarding_get: { media_paths: 2, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
};

type Seen = { past: string[]; counts: string[]; cut: string[] };

/** Tabs past the bar's right edge, tabs whose count is not drawn inside the tab, and genres cut short. */
const SEEN = `(() => {
  const bar = document.querySelector(".head-tabs .segmented").getBoundingClientRect();
  const tabs = [...document.querySelectorAll(".head-tabs .segmented button")];
  const past = tabs.filter((tab) => tab.getBoundingClientRect().right > bar.right + 0.5).map((tab) => tab.textContent);
  const counts = tabs
    .filter((tab) => {
      const count = tab.querySelector(".tab-count").getBoundingClientRect();
      return count.width === 0 || count.right > tab.getBoundingClientRect().right + 0.5;
    })
    .map((tab) => tab.textContent);
  const cut = [...document.querySelectorAll(".card-meta .genre")].filter((genre) => genre.scrollWidth > genre.clientWidth).map((genre) => genre.textContent);
  return { past, counts, cut };
})()`;

// Mutations: `.head-tabs > .segmented > button` without `min-width: 0`: the long tab runs past the bar at 390. `.tab-name`
// without `overflow: hidden`: its count is pushed out of the tab. `.card .card-meta` back to an 8 px gap: Adventure is cut at 768.
test("a long Media path's tab keeps its count in the bar at 390, and Adventure is whole on a card at 768", { skip: noChrome }, async () => {
  const page = await mount(Library, "/", answers);
  const name = page.findAll((element) => element.classList.contains("tab-name") && element.textContent === LONG)[0];
  assert.equal(name?.getAttribute("title"), LONG, "the whole name is the tab's title");
  const body = page.findAll((element) => element.tagName === "SECTION")[0]!.outerHTML;
  const seen = await measureAll<Seen[]>([390, 768, 1440].map((width) => ({ body, width, expression: SEEN })));
  assert.deepEqual(seen, [390, 768, 1440].map(() => ({ past: [], counts: [], cut: [] })));
});
