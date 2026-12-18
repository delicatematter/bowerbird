// pnpm test
// #2682: a Job's steps stored before the points ranking hold reason and decided-by words this
// build no longer produces. Each draws raw, in code, where a live one shows.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_saltmeridian00000", ids: {}, kind: "film", name: "Salt Meridian", needs_pick: false, never_upgrade: false, year: 2021 };
const CHOSEN = "Salt.Meridian.2021.1080p.WEB-DL-GRP";
const side = (hdr: string) => ({
  level: 1,
  resolution: "1080p",
  source: "web_dl",
  hdr,
  bytes_per_hour: 2000000000,
  language: "original",
  beside_another: false,
  tracker: null,
});

const job = {
  canceled: null,
  choose_at: null,
  client_download_id: null,
  download: null,
  id: "job_retired",
  indexer_id: "example",
  last_step: null,
  needs_help: false,
  outcome: null,
  part_ids: [],
  part_numbers: [],
  picked: false,
  placed: null,
  refusals: [],
  release_id: "release_1",
  release_name: CHOSEN,
  release_quality: null,
  release_size: null,
  replaced: [],
  stage: "fetch",
  state: "running",
  title: TITLE,
  title_id: TITLE.id,
  updated_at: AT,
  want_id: null,
};

const judged = (name: string, outcome: string, reason: string) => ({
  stage: "decide",
  step: "rule chain",
  outcome,
  reason: "made up",
  release_name: name,
  detail: {
    name: "judged",
    indexer_id: "example",
    level: 1,
    level_name: "level 1, 1080p",
    on_target: true,
    per_hour: "2.0 GB/h",
    running_assumed: false,
    parts: 1,
    revision: 1,
    seeders: 40,
    size: 4000000000,
    ruled_out: null,
    ruled_out_words: null,
    rules: [],
    compared: [{ reason, better: false, decided: "hdr", held: side("hdr10"), release: side("sdr"), target: null, parts: null }],
  },
  happened_at: AT,
});

const answers = {
  feed_list: { feeds: [] },
  job_list: { items: [job], next_offset: null, total: 1 },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  job_get: {
    job,
    steps: [
      judged(CHOSEN, "accepted", "nearer_target"),
      judged("Salt.Meridian.2021.720p.HDTV-GRP", "rejected", "hdr_loss"),
      {
        stage: "decide",
        step: "choose",
        outcome: "ok",
        reason: "made up",
        release_name: CHOSEN,
        detail: { name: "chosen", found: 2, distinct: 2, acceptable: 1, level: 1, level_name: "level 1, 1080p", levels: 2, on_target: true, largest: false, decided_by: "distance" },
        happened_at: AT,
      },
    ],
  },
};

// Mutation: `wonWords` reads the word only through `DECIDED_BY_WORDS`: Won on reads "undefined of 1 Release".
test("a Job's retired reason and decided-by words draw raw", async () => {
  const page = await mount(Activity, "/activity", answers);
  const [head] = page.findAll((element) => element.classList.contains("job-head"));
  await page.click(head);
  const [won] = page.findAll((element) => element.dataset.label === "Won on");
  assert.ok(won);
  assert.equal(won.querySelector("code")?.textContent, "distance");
  assert.equal(words(won), "distance of 1 Release");
  const lines = page
    .findAll((element) => element.tagName === "CODE" && element.parentElement?.tagName === "SUMMARY")
    .map((code) => code.textContent);
  assert.deepEqual(lines, ["hdr_loss · HDR10 → SDR", "nearer_target · HDR10 → SDR"]);
});
