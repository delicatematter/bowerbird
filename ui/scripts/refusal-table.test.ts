// pnpm test
// #2923: a video refused after download opens to the held file against it, the deciding row marked.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { FileComparison, FileFacts, StepResult } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { FileCompared } = await load<{ FileCompared: ComponentType<{ compared: FileComparison; line: string }> }>("comparison.tsx");
const { JobStory } = await load<{ JobStory: ComponentType<{ steps: StepResult[] }> }>("job-story.tsx");

const english = { codec: "eac3" as const, channels: 6, language: "en" };

/** A made-up film held at 57 min 720p; a 91-minute film under its name. */
const held: FileFacts = { running_seconds: 3_453, audio: null, resolution: "720p", bytes_per_hour: 2_084_564_147 };
const wrong: FileFacts = { running_seconds: 5_434, audio: [english], resolution: "2160p", bytes_per_hour: 13_249_907_986 };

async function table(compared: FileComparison) {
  const line = "Nora.Quill.Paper.Harbor.2018.2160p.WEB-DL.H.265-WRONG.mkv: other_length · held 57m 33s · new 1h 30m · listed 57m 0s";
  await mount(() => createElement(FileCompared, { compared, line }), "/wants", {});
  const head = [...document.querySelectorAll(".comparison-table thead th")].map(words);
  const rows = [...document.querySelectorAll(".comparison-table tbody tr")].map((tr) => ({
    cells: [...tr.querySelectorAll("th, td")].map(words),
    decided: tr.classList.contains("decided"),
  }));
  return { summary: words(document.querySelector(".comparison summary")!), head, rows };
}

// Mutation: a row marked by anything but `compared.decided`: no row or the wrong one is marked.
test("Paper Harbor refused for its length reads the held file beside the downloaded one", async () => {
  const { summary, head, rows } = await table({ decided: "running", held, new: wrong });
  assert.match(summary, /other_length · held 57m 33s/);
  assert.deepEqual(head, ["", "Held", "Downloaded", ""]);
  assert.deepEqual(rows, [
    { cells: ["Running time", "58 min", "1 h 31 min", "decided"], decided: true },
    { cells: ["Audio", "unread", "E-AC-3 5.1 · English", ""], decided: false },
    { cells: ["Resolution", "720p", "2160p", ""], decided: false },
    { cells: ["GB/h", "2.08GB/h", "13.2GB/h", ""], decided: false },
  ]);
});

// Mutation: the held column kept with nothing held: the head reads Held too.
test("with nothing held the downloaded video stands alone", async () => {
  const silent: FileFacts = { ...wrong, audio: [] };
  const { head, rows } = await table({ decided: "audio", held: null, new: silent });
  assert.deepEqual(head, ["", "Downloaded", ""]);
  assert.deepEqual(rows[1], { cells: ["Audio", "none", "decided"], decided: true });
});

// The verify step says it once; the refuse step after it carries the table.
// Mutation: `file_compared` left out of the steps a story lists: no table.
test("the Job's refuse step opens to the same table", async () => {
  const reason = "Nora.Quill.Paper.Harbor.2018.2160p.WEB-DL.H.265-WRONG.mkv: other_length · held 57m 33s · new 1h 30m · listed 57m 0s";
  const at = "2026-12-20T15:01:00Z";
  const compared: FileComparison = { decided: "running", held, new: wrong };
  const steps: StepResult[] = [
    { stage: "place", step: "verify", outcome: "rejected", reason, happened_at: at },
    { stage: "place", step: "refuse", outcome: "failed", reason, release_name: "Nora.Quill.Paper.Harbor.2018.2160p.WEB-DL.H.265-WRONG", detail: { name: "file_compared", compared }, happened_at: at },
  ];
  await mount(() => createElement(JobStory, { steps }), "/activity", {});
  const shown = [...document.querySelectorAll(".story-steps .step-word")].map(words);
  assert.deepEqual(shown, ["Refused"]);
  const decided = document.querySelector(".story-steps .comparison-table tr.decided");
  assert.equal(decided && words(decided.querySelector("th")!), "Running time");
});
