// pnpm test
// #1476: a downloading Want's card fits a 390 px window. happy-dom draws the page; headless Chrome
// lays it out with style.css and measures it as narrow.mjs does.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { OVERFLOW } from "./overflow.mjs";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const NARROW = 390;

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();

const title = {
  id: "title_harbourlights0000",
  ids: {},
  kind: "show",
  name: "Harbour Lights",
  needs_pick: false,
  locked: false,
  profile_id: "any",
  removed: false,
  tags: [],
  year: 2021,
  genre: "Science Fiction",
  rating: 7.4,
};

const want = {
  added_at: ago(600),
  best_seen: [],
  choosing: [],
  last_attempt: null,
  id: "want_harbourlights000",
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 8, missing: 0, needs_help: 0, parts: 8, processing: 0, queued: 0, unreleased: 0 },
  refusals: 0,
  scope: { kind: "all" },
  state: "downloading",
  title,
};

// The figures #1476 saw: "3% · ↓ 468KB/s · 9 min left · reported 1 min ago".
const download = {
  bytes: 3_000_000_000,
  bytes_done: 90_000_000,
  bytes_downloaded: 90_000_000,
  bytes_per_second: 468_000,
  bytes_uploaded: 0,
  client_download_id: "harbour",
  leechers: 3,
  message: null,
  part_ids: ["part_1"],
  progress: 0.03,
  ratio: 0,
  reported_at: ago(70),
  reported_state: "downloading",
  seconds_left: 540,
  seeders: 12,
  state: "downloading",
  stuck: null,
  upload_bytes_per_second: 0,
};

const summary = {
  bytes: 0,
  downloads: [{ ...download, part_ids: Array.from({ length: 8 }, (_, n) => `part_${n + 1}`) }],
  held: false,
  not_found: 0,
  parts_available: 0,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 8,
  parts_out_all: 8,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: null,
  title,
  unchecked: null,
  upgrading: false,
  want_state: "downloading",
};

const answers: Answers = {
  want_list: { items: [{ ...want, summary }], total: 1, next_offset: null, by_state: [{ state: "downloading", wants: 1 }], open: 1 },
};

// Mutation: `.card-meta .genre` without `overflow: hidden`: the genre spills out of its line.
test("a downloading Want's card fits 390 px", { skip: noChrome }, async () => {
  const page = await mount(Wants, "/wants", answers);
  assert.match(page.text(), /Downloading0 of 83% · /);
  const section = page.findAll((element) => element.tagName === "SECTION")[0];
  const seen = await measure<{ width: number; culprits: string[] }>(section.outerHTML, NARROW, OVERFLOW(NARROW));
  assert.ok(seen.width <= NARROW, `${seen.width} px wide: ${seen.culprits.join("; ")}`);
  assert.deepEqual(seen.culprits, []);
});
