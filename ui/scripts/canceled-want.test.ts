// node --test scripts/
// #1905: canceling a Want says what happens to its download and to the Library's files, and
// the download reads Stopping until the worker removes it from the client.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

const { WantPage } = await load<{ WantPage: ComponentType<{ wantId: string }> }>("pages/WantPage.tsx");
const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

const WANT_ID = "want_larkspur000000000";
const TITLE_ID = "title_larkspur00000000";
const PART_ID = "part_larkspur000000000";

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

const figures = {
  bytes: 4_000_000_000,
  bytes_done: 1_200_000_000,
  bytes_downloaded: null,
  bytes_per_second: 2_000_000,
  bytes_uploaded: null,
  leechers: null,
  message: null,
  progress: 0.3,
  ratio: null,
  reported_state: null,
  seconds_left: 1200,
  seeders: null,
  state: "downloading",
  upload_bytes_per_second: null,
};

const progress = (stopping: boolean) => ({
  ...figures,
  client_download_id: "hash1",
  part_ids: [PART_ID],
  reported_at: "2026-12-14T10:00:00Z",
  stopping,
  stuck: null,
});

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
  out_date: "2020-01-01",
  queued: false,
  release_dates: { cinema: null, digital: "2020-01-01", physical: null, air: null },
  season: null,
  shadowed: false,
  state,
  title_id: TITLE_ID,
});

/** The Want page's reads, `stopping` once canceled. */
const wantPage = (stopping: boolean): Answers => ({
  want_get: {
    needs_help: [],
    seasons: [{ ...counts, parts: [part(stopping ? "skipped" : "downloading")], season: null }],
    want: {
      added_at: "2026-12-14T09:00:00Z",
      choosing: [],
      id: WANT_ID,
      matched: true,
      missed: [],
      not_searched: null,
      picked: [],
      progress: { available: 0, choosing: 0, downloading: 1, missing: 0, needs_help: 0, parts: 1, processing: 0 },
      refusals: 0,
      scope: { selection: stopping ? "none" : "all", specials: false, future: false },
      state: stopping ? "canceled" : "downloading",
      title,
    },
  },
  title_get: {
    ...counts,
    bytes: 0,
    downloads: [progress(stopping)],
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
  want_cancel: { id: WANT_ID },
});

const Page = () => createElement(WantPage, { wantId: WANT_ID });

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

// Mutation: `cancelWantQuestion` answers nothing: the text check fails.
test("the confirm says the download is deleted and the Library's files stay", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, wantPage(false));
  await page.click(page.find("Cancel Want…", "button"));
  assert.match(page.text(), /Cancel the Want\? Its download is deleted\. Library files stay\. Cancel Want Keep Want/);
  assert.deepEqual(sent("want_cancel"), [], "nothing before the confirm");
  await page.click(page.find("Cancel Want", "button"));
  assert.deepEqual(sent("want_cancel"), [{ want_id: WANT_ID }]);
});

// Mutation: count a `completed` Download: the confirm says it is deleted, yet it seeds on.
test("a finished download is not said to be deleted", async () => {
  const answers = wantPage(false);
  const titleGet = answers.title_get as { downloads: object[] };
  answers.title_get = { ...titleGet, downloads: [{ ...progress(false), state: "completed", progress: 1 }] };
  const page = await mount(Page, `/wants/${WANT_ID}`, answers);
  await page.click(page.find("Cancel Want…", "button"));
  assert.match(page.text(), /Cancel the Want\? Library files stay\. Cancel Want Keep Want/);
});

// Mutation: `downloadWords` ignores `stopping`: the bar reads its percent and speed instead.
test("a canceled Want's download reads Stopping until it leaves the client", async () => {
  const page = await mount(Page, `/wants/${WANT_ID}`, wantPage(true));
  const panel = page.find("Downloads", "h2").parentElement;
  assert.ok(panel);
  assert.match(panel.textContent ?? "", /^Downloads\s*Stopping/);
  assert.doesNotMatch(panel.textContent ?? "", /30%/);
});

const listed = (stopping: boolean) => ({
  ...figures,
  client_download_id: "hash1",
  job_id: "job_larkspur0000000000",
  name: "Larkspur.2020.1080p.WEB-DL-GROUP",
  needs_help: false,
  seeding: null,
  seeding_since: null,
  stopping,
  title,
});

// Mutation: the Row's word ignores `stopping`: it reads Downloading, with Cancel….
test("Downloads reads Stopping, with no Cancel, until the client drops it", async () => {
  const answers = { download_list: { client: "ready", error: null, items: [listed(true)], total: 1, next_offset: null } };
  const page = await mount(Downloads, "/downloads", answers);
  page.find("Stopping", "span");
  const cancels = page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Cancel…");
  assert.equal(cancels.length, 0);
});
