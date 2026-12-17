// pnpm test
// #1899: after Cancel and remove a Want reads Stopped and offers Search now. Select different
// release lands on the Want with `?pick=1`, which opens Pick Release, the canceled Release Blocked.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Answers } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const WANT_ID = "want_larkspur000000000";
const TITLE_ID = "title_larkspur00000000";
const PART_ID = "part_larkspur000000000";
const CANCELED = "Larkspur.2020.1080p.WEB-DL-GROUP";
const NEXT = "Larkspur.2020.720p.WEB-DL-GROUP";

const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
  kind: "film",
  name: "Larkspur",
  needs_pick: false,
  never_upgrade: false,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2020,
};

const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };

const part = {
  absolute: null,
  choosing: false,
  id: PART_ID,
  name: null,
  number: null,
  out: true,
  out_date: "2020-01-01",
  queued: false,
  release_dates: { cinema: null, digital: "2020-01-01", physical: null, air: null },
  season: null,
  shadowed: false,
  state: "missing",
  stopped: true,
  title_id: TITLE_ID,
};

const row = (name: string, blocked: boolean) => ({
  best: !blocked,
  held: false,
  indexer_id: "nightjar",
  name,
  pickable: true,
  quality: { resolution: blocked ? "1080p" : "720p", source: "web_dl", modifier: null },
  ruled_out: blocked ? "Blocked" : null,
  seeders: 5,
  size: "4GB",
});

const answers: Answers = {
  want_get: {
    needs_help: [],
    seasons: [{ ...counts, parts: [part], season: null }],
    want: {
      added_at: "2026-12-14T09:00:00Z",
      ask_again: null,
      best_seen: [],
      choosing: [],
      id: WANT_ID,
      last_attempt: null,
      matched: true,
      missed: [],
      not_searched: null,
      picked: [],
      progress: { available: 0, choosing: 0, downloading: 0, missing: 0, stopped: 1, needs_help: 0, parts: 1, processing: 0 },
      refusals: 1,
      scope: { selection: "all", specials: false, future: false },
      state: "stopped",
      title,
    },
  },
  title_get: {
    ...counts,
    bytes: 0,
    downloads: [],
    file_gone: [],
    held: false,
    jobs: [],
    media_files: [],
    not_found: 0,
    resolution: null,
    seasons: [],
    title,
    unchecked: null,
    upgrades: [],
    upgrading: false,
    want: null,
  },
  warning_list: { items: [], total: 0, next_offset: null },
  refusal_list: { refusals: [], seeding: [] },
  tag_list: { tags: [] },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  release_list: { out: true, releases: [row(NEXT, false), row(CANCELED, true)], unsearched: [], terms: [], running_release: null },
};

const Page = () => createElement(WantPage, { wantId: WANT_ID });

// Mutation: `stopped` dropped from WANT_STATE_LABEL: the page reads no Stopped.
test("a stopped Want reads Stopped and offers Search now", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers);
  page.find("Stopped");
  page.find("Search now", "button");
  assert.equal(page.findAll((element) => element.tagName === "H2" && words(element) === "Pick Release").length, 0);
});

// Mutation: WantPage ignoring `?pick`: no Pick Release panel.
test("?pick=1 opens Pick Release, the canceled Release marked Blocked", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}?pick=1`, answers);
  page.find("Pick Release", "h2");
  const blocked = page.findAll((element) => element.tagName === "TR" && words(element).includes(CANCELED));
  assert.equal(blocked.length, 1, page.text());
  assert.match(words(blocked[0]), /Blocked/);
  assert.equal(page.address(), `/wants/${WANT_ID}`, "a reload does not open it again");
});
