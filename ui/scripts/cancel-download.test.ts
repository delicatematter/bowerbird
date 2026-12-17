// pnpm test
// #1517: Cancel on a Download Bowerbird added. The confirm names the Tracker and what came
// down so far; a seeding Download and one Bowerbird did not add have no Cancel. #1899: it offers
// Cancel this one.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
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

// Mutation: Select different Release stays on the page: the address check fails.
test("Select different Release cancels, then opens Pick Release on the Want", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  await page.click(page.find("Cancel…", "button"));
  await page.click(page.find("Select different Release", "button"));
  assert.deepEqual(sent("download_cancel"), [{ job_id: "job_running0000000000" }]);
  assert.equal(page.address(), "/wants/want_larkspur00000000?pick=1");
});

// Mutation: the opener not given back its ref: focus stays on the body.
test("Keep backs out without canceling, focus back on Cancel…", async () => {
  const page = await mount(Downloads, "/downloads", answers);
  await page.click(page.find("Cancel…", "button"));
  await page.click(page.find("Keep", "button"));
  assert.deepEqual(sent("download_cancel"), []);
  assert.equal(document.activeElement, page.find("Cancel…", "button"));
});

/**
 * For each table, closed then asking: each row's height, the Title column's width, and how far it scrolls sideways.
 * Both in one frame, so both are laid out in the same fonts: the web fonts may still be loading.
 */
const LAYOUT = `[...document.querySelectorAll(".table-scroll")].map((scroll) => ({
  rows: [...scroll.querySelectorAll("tbody tr:not(.confirm-row)")].map((row) => Math.round(row.getBoundingClientRect().height)),
  title: Math.round(scroll.querySelector("thead th").getBoundingClientRect().width),
  scrolls: scroll.scrollWidth - scroll.clientWidth,
}))`;
type Layout = { rows: number[]; title: number; scrolls: number };

const running = (id: string, name: string) => download(id, { job_id: `job_${id}`, title, name });
const three: Answers = {
  ...answers,
  download_list: {
    client: "ready",
    error: null,
    items: [
      running("a", "Release.Short.1080p-GRP"),
      running("b", "Release.A.Much.Longer.Name.2020.2160p.UHD.BluRay.REMUX.HDR.HEVC.Atmos-GROUP"),
      running("c", "Release.Mid.720p.WEB-DL-GRP"),
    ],
    total: 3,
    next_offset: null,
  },
  job_list: { items: [{ id: "job_a", indexer_id: "nightjar", want_id: "want_larkspur00000000" }], total: 1, next_offset: null },
};

// #2209. Mutations: the confirm back inside the State cell (`asking ?? opener` there, no confirm row): the Title
// column narrows and the long name wraps. `.confirm-choices` not wrapping at 40rem: at 390 the table scrolls.
for (const width of [390, 1024, 1440]) {
  test(`at ${width} px Cancel's confirm moves no column and no row`, { skip: noChrome }, async () => {
    const page = await mount(Downloads, "/downloads", three);
    const table = () => page.findAll((element) => element.classList.contains("table-scroll"))[0]!.outerHTML;
    const closed = table();
    await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Cancel…")[0]!);
    page.find("Cancel and remove", "button");
    const [before, asking] = await measure<Layout[]>(closed + table(), width, LAYOUT);
    assert.equal(before!.scrolls, 0);
    assert.deepEqual(asking, before);
  });
}
