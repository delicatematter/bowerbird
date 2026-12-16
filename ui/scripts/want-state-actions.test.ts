// node --test scripts/
// #1863: a Want's page offers what its state allows (`offers`, ui/src/want-actions.ts), and names a running
// Download's Release.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");

const WANT_ID = "want_marrowby000000000";
const TITLE_ID = "title_marrowby00000000";
const PART_ID = "part_marrowby000000000";
const RELEASE = "Marrowby.2019.1080p.WEB-DL-GROUP";

const title = {
  id: TITLE_ID,
  ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
  kind: "film",
  name: "Marrowby",
  needs_pick: false,
  never_upgrade: false,
  profile_id: "hd",
  removed: false,
  tags: ["film"],
  year: 2019,
};

const download = {
  bytes: 4_000_000_000,
  bytes_done: 1_200_000_000,
  bytes_downloaded: null,
  bytes_per_second: 2_000_000,
  bytes_uploaded: null,
  client_download_id: "hash1",
  leechers: null,
  message: null,
  part_ids: [PART_ID],
  progress: 0.3,
  ratio: null,
  reported_at: "2026-12-14T10:00:00Z",
  reported_state: null,
  seconds_left: 1200,
  seeders: null,
  state: "downloading",
  stopping: false,
  stuck: null,
  upload_bytes_per_second: null,
};

const job = {
  choose_at: null,
  client_download_id: "hash1",
  download,
  id: "job_marrowby0000000000",
  part_ids: [PART_ID],
  picked: false,
  release_id: null,
  release_name: RELEASE,
  searches: 1,
  shadowed_at: null,
  stage: "fetch",
  started_at: "2026-12-14T09:00:00Z",
  state: "running",
  title_id: TITLE_ID,
  updated_at: "2026-12-14T10:00:00Z",
  want_id: WANT_ID,
};

const counts = {
  parts_available: 0,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
};

const part = (state: string) => ({
  absolute: null,
  choosing: false,
  id: PART_ID,
  name: null,
  number: null,
  out: true,
  out_date: "2019-01-01",
  queued: false,
  release_dates: { cinema: null, digital: "2019-01-01", physical: null, air: null },
  season: null,
  shadowed: false,
  state,
  title_id: TITLE_ID,
});

const refusal = {
  client_download_id: null,
  id: "refusal_marrowby00000",
  part_id: PART_ID,
  reason: "Stalled",
  refused_at: "2026-12-13T10:00:00Z",
  release_name: "Marrowby.2019.720p.HDTV-OTHER",
};

type Shape = { state: string; part: string; scope: object; running: boolean; ask_again?: object; searched_at?: string };

const ALL = { selection: "all", specials: false, future: false };
const NOTHING = { selection: { seasons: [], parts: [] }, specials: false, future: false };

const SHAPES: Record<string, Shape> = {
  downloading: { state: "downloading", part: "downloading", scope: ALL, running: true },
  canceled: { state: "canceled", part: "skipped", scope: NOTHING, running: false, ask_again: ALL, searched_at: "2026-12-14T09:30:00Z" },
  done: { state: "available", part: "available", scope: ALL, running: false },
};

const answers = ({ state, part: partState, scope, running, ask_again, searched_at }: Shape): Answers => ({
  want_get: {
    needs_help: [],
    seasons: [{ ...counts, parts: [part(partState)], season: null }],
    want: {
      added_at: "2026-12-14T09:00:00Z",
      ask_again,
      best_seen: [],
      choosing: [],
      id: WANT_ID,
      last_attempt: null,
      matched: true,
      missed: [],
      not_searched: null,
      picked: [],
      progress: { available: state === "available" ? 1 : 0, choosing: 0, downloading: running ? 1 : 0, missing: 0, needs_help: 0, parts: 1, processing: 0 },
      refusals: 1,
      scope,
      searched_at,
      state,
      title,
    },
  },
  title_get: {
    ...counts,
    bytes: 0,
    downloads: running ? [download] : [],
    file_gone: [],
    held: state === "available",
    jobs: running ? [job] : [],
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
  refusal_list: { refusals: [refusal], seeding: [] },
  tag_list: { tags: [{ tag: "film", origin: "classifier" }] },
  want_rescope: { want: { id: WANT_ID }, unskipped: [], skipped: [], fulfilled: false, changed: true },
});

const Page = () => createElement(WantPage, { wantId: WANT_ID });

const buttons = (page: Page) => page.findAll((element) => element.tagName === "BUTTON").map(words);

const ACTIONS = ["Ask again", "Search now", "Pick release", "Cancel Want…", "Cancel…", "Forget", "Forget and search again…"];

const offered = (page: Page) => ACTIONS.filter((action) => buttons(page).includes(action));

// Mutation: `offers` answering the open list for every state: the canceled and Done tests fail.
test("a running Want offers Pick release, Cancel Want, the download's Cancel and Forget", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.downloading));
  assert.deepEqual(offered(page), ["Pick release", "Cancel Want…", "Cancel…", "Forget", "Forget and search again…"]);
});

// Mutation: `RunningDownload` leaving out the Release's name: the text check fails.
test("a running download names its Release", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.downloading));
  const panel = page.find("Downloads", "h2").parentElement;
  assert.ok(panel);
  assert.equal(panel.querySelector("code.release")?.textContent, RELEASE);
});

// Mutation: `canceled` dropped from the table: Pick release and Cancel Want show, and Ask again does not.
test("a canceled Want offers Ask again alone, which asks for the Scope it had", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.canceled));
  assert.deepEqual(offered(page), ["Ask again"]);
  await page.click(page.find("Ask again", "button"));
  const sent = calls.filter((call) => call.name === "want_rescope").map((call) => call.args);
  assert.deepEqual(sent, [{ want_id: WANT_ID, scope: ALL }]);
});

// #1902. Mutation: Last search reading never: no time.
test("a canceled Want reads its last search", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.canceled));
  const last = page.find("Last search", "dt").nextElementSibling;
  assert.ok(last?.querySelector("time"), last ? words(last) : "no Last search");
});

// Mutation: `available` given "cancel" or "forget": the list holds it.
test("a Done Want offers Pick release, with no Cancel Want or Forget", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.done));
  assert.deepEqual(offered(page), ["Pick release"]);
  page.find("Refused", "h2");
});

// Mutation: the Want page drawing `Tags` again: no Add tag.
test("the Want page edits Tags as the Title page does", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, answers(SHAPES.downloading));
  page.find("Add tag", "input");
});
