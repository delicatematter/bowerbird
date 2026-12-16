// node --test scripts/
// #1517: Cancel on a Download Bowerbird added. The confirm names the Tracker and what came
// down so far; a seeding Download and one Bowerbird did not add have no Cancel. #1899: it offers
// Cancel this one.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

const GB = 1_000_000_000;

const title = { id: "title_larkspur0000000000", name: "Larkspur", year: 2020, kind: "film" };

const download = (id: string, more: object) => ({
  bytes: 4 * GB,
  bytes_done: 1.2 * GB,
  bytes_downloaded: null,
  bytes_per_second: null,
  bytes_uploaded: null,
  client_download_id: id,
  job_id: null,
  leechers: null,
  message: null,
  name: `Release.${id}`,
  needs_help: false,
  progress: 0.3,
  ratio: null,
  reported_state: null,
  seconds_left: null,
  seeders: null,
  seeding: null,
  seeding_since: null,
  state: "downloading",
  title: null,
  upload_bytes_per_second: null,
  ...more,
});

const answers: Answers = {
  download_list: {
    client: "ready",
    error: null,
    items: [
      download("a", { job_id: "job_running0000000000", title }),
      download("b", { job_id: "job_seeding0000000000", title, state: "completed", seeding_since: "2026-12-14T10:00:00Z" }),
      download("c", {}),
    ],
    total: 3,
    next_offset: null,
  },
  job_list: { items: [{ id: "job_running0000000000", indexer_id: "nightjar", want_id: "want_larkspur00000000" }], total: 1, next_offset: null },
  download_cancel: { job: {}, change: "cancel asked" },
};

const sent = (name: string) => calls.filter((call) => call.name === name).map((call) => call.args);

test("only a running Download Bowerbird added has Cancel", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  const buttons = page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Cancel…");
  assert.equal(buttons.length, 1);
});

// Mutation: the question leaves out the Tracker: the text check fails.
test("the confirm names the Tracker and what came down, then Cancel and remove cancels that Job", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  await page.click(page.find("Cancel…", "button"));
  assert.deepEqual(sent("job_list"), [{ title_id: title.id, state: "running" }]);
  assert.match(page.text(), /Cancel and delete it\? 1\.2GB of 4GB came from nightjar\./);
  const inConfirm = (element: HTMLElement) => element.tagName === "BUTTON" && element.closest(".confirm") !== null;
  const choices = page.findAll(inConfirm).map((button) => button.textContent);
  assert.deepEqual(choices, ["Cancel this one", "Keep"]);
  assert.deepEqual(sent("download_cancel"), [], "nothing before the confirm");
  await page.click(page.find("Cancel and remove", "button"));
  assert.deepEqual(sent("download_cancel"), [{ job_id: "job_running0000000000" }]);
  assert.equal(page.address(), "/downloads", "nothing to pick");
});

// Mutation: Select different release stays on the page: the address check fails.
test("Select different release cancels, then opens Pick release on the Want", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  await page.click(page.find("Cancel…", "button"));
  await page.click(page.find("Select different release", "button"));
  assert.deepEqual(sent("download_cancel"), [{ job_id: "job_running0000000000" }]);
  assert.equal(page.address(), "/wants/want_larkspur00000000?pick=1");
});

test("Keep backs out without canceling", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  await page.click(page.find("Cancel…", "button"));
  await page.click(page.find("Keep", "button"));
  assert.deepEqual(sent("download_cancel"), []);
  page.find("Cancel…", "button");
});
