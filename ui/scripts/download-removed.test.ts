// pnpm test
// #2782: a Download held for a removed Title still links to it and reads Removed beside its name (BEHAVIORS 5.8).
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Answers } from "./page.ts";

after(done);

const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

const title = (removed: boolean) => ({
  id: "title_wrenfield00000000",
  ids: { imdb_id: null, tmdb_id: 1, tvdb_id: null },
  kind: "show",
  name: "Wrenfield",
  needs_pick: false,
  locked: false,
  poster: null,
  profile_id: "hd",
  removed,
  tags: [],
  year: 2020,
});

const answers = (removed: boolean): Answers => ({
  warning_list: { items: [], total: 0, next_offset: null },
  refusal_list: { refusals: [], seeding: [] },
  download_list: {
    client: "ready",
    error: null,
    items: [
      {
        bytes: 4_000_000_000,
        bytes_done: 4_000_000_000,
        bytes_downloaded: null,
        bytes_per_second: 0,
        bytes_uploaded: null,
        client_download_id: "hash1",
        indexer_id: null,
        job_id: null,
        leechers: 0,
        message: null,
        name: "Wrenfield.S01.1080p.WEB-DL-GRP",
        needs_help: false,
        progress: 1,
        ratio: null,
        release_name: null,
        reported_state: "seeding",
        seconds_left: null,
        seeders: 3,
        seeding: null,
        seeding_since: "2026-12-14T10:00:00Z",
        state: "completed",
        stopping: false,
        stuck: null,
        title: title(removed),
        upload_bytes_per_second: null,
      },
    ],
    total: 1,
    next_offset: null,
  },
});

const cell = async (removed: boolean) => {
  const page = await mount(() => createElement(Downloads), "/downloads", answers(removed));
  return words(page.findAll((element) => element.matches("td[data-label='Title']"))[0]);
};

// Mutation: the row never reading `title.removed` fails the first test; the word drawn for every row fails the second.
test("a Download held for a removed Title reads Removed beside its name", async () => {
  assert.match(await cell(true), /Wrenfield \(2020\)\s*Removed/);
});

test("a Download held for a live Title reads no Removed", async () => {
  assert.doesNotMatch(await cell(false), /Removed/);
});
