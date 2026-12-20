// pnpm test
// #2999: every row of Pick Release follows one rule for Take; with the download client down nothing can be taken.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { TitlePick } = await load<{ TitlePick: ComponentType<{ title: unknown; parts: unknown[]; at: unknown; onClose: () => void }> }>(
  "title-pick.tsx",
);

const TITLE = { id: "title_quillmere0000000", ids: {}, kind: "film", name: "Quillmere", needs_pick: false, locked: false, year: 2019 };
const BEST = "Quillmere.2019.1080p.BluRay.x264-GRP";
const OUT = "Quillmere.2019.1080p.BluRay.Remux-GRP";
const row = (name: string, best: boolean, ruled_out: string | null) => ({
  best, held: false, indexer_id: "juniperbay", name, pickable: true, quality: { resolution: "1080p", source: "blu_ray", modifier: null },
  ruled_out, reason: null, seeders: 9, size: "8GB",
});
const release_list = { out: true, releases: [row(BEST, true, null), row(OUT, false, "Too big for its Level")], unsearched: [], terms: [], running_release: null };
const info = (hard_errors: unknown[]) => ({ mode: "active", hard_errors });
const CLIENT_DOWN = { kind: "download_client", client: "off", missing: [], warning_ids: ["warning_client"] };

const picking = (hard_errors: unknown[]) =>
  mount(() => createElement(TitlePick, { title: TITLE, parts: [], at: {}, onClose: () => {} }), `/titles/${TITLE.id}`, {
    release_list,
    system_info: info(hard_errors),
    want_search: { not_searched: null, searching: true, jobs: [] },
    tracker_list: { trackers: [] },
    adapter_list: { adapters: [] },
  });

const takeButtons = (page: Awaited<ReturnType<typeof picking>>) =>
  page.findAll((element) => element.tagName === "BUTTON" && /^Take( anyway)?$/.test(element.textContent ?? "")) as HTMLButtonElement[];

// Mutation: `blocked` not passed to the rows: Take anyway stays enabled with the client off.
test("with the download client off no row can be taken and the cause shows once above the list", async () => {
  const page = await picking([CLIENT_DOWN]);
  const buttons = takeButtons(page);
  assert.equal(buttons.length, 2);
  assert.ok(buttons.every((button) => button.disabled));
  assert.equal(page.text().match(/Download client not set up/g)?.length, 1);
  assert.ok(page.text().indexOf("Download client") < page.text().indexOf(BEST));
});

// Mutation: the rows disabled whatever the client: the best row's Take cannot be clicked.
test("with the download client up the best row's Take is enabled and takes it", async () => {
  const page = await picking([]);
  const [take] = takeButtons(page);
  assert.equal(take.disabled, false);
  assert.doesNotMatch(page.text(), /Download client/);
  await page.click(take);
  assert.deepEqual(calls.find((call) => call.name === "want_search")?.args, { title_id: TITLE.id, release_name: BEST });
});
