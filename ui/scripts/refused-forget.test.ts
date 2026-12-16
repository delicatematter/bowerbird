// node --test scripts/
// BEHAVIORS.md 7.12: one row of a Want's Refused list is forgotten alone.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";

after(done);

type Props = { titleId: string; parts: unknown[]; want: unknown; onChanged: (notice?: string) => void };
const { Refused } = await load<{ Refused: ComponentType<Props> }>("pages/WantPage.tsx");

const TITLE_ID = "title_quillmere0000000";
const part = { id: "part_film", season: null, number: null, state: "missing" };
const refusal = (id: string, release_name: string) => ({
  id, job_id: "job_1", part_id: part.id, reason: "stalled for 7 days", refused_at: "2026-12-01T10:00:00Z",
  release_id: `release_${id}`, release_name, client_download_id: null,
});
const refusal_list = {
  refusals: [refusal("refusal_1", "Quillmere.2019.2160p.WEB-DL-X"), refusal("refusal_2", "Quillmere.2019.1080p.WEB-DL-X")],
  seeding: [],
};

test("Forget on a row clears that Refusal alone, then searches", async () => {
  const page = await mount(
    () => createElement(Refused, { titleId: TITLE_ID, parts: [part], want: { id: "want_1" }, onChanged: () => {} }),
    `/wants/want_1`,
    {
      refusal_list,
      refusal_clear: { cleared: 1, part, change: "1 refusal forgotten" },
      want_search: { jobs: [], not_searched: null, part_ids: [] },
    },
  );
  const forgets = page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Forget");
  assert.equal(forgets.length, 2, "one Forget per row");
  await page.click(forgets[0]);
  const clears = calls.filter((call) => call.name === "refusal_clear").map((call) => call.args);
  assert.deepEqual(clears, [{ part_id: part.id, refusal_id: "refusal_1" }]);
  assert.ok(calls.some((call) => call.name === "want_search"), "searched");
});

// #1902. Mutation: `searchedNotice` reading only `jobs`: both say Already running.
test("Forget and search says why it searched nothing, and Already running only when no cause holds", async () => {
  const said: (string | undefined)[] = [];
  for (const not_searched of ["canceled", null]) {
    const page = await mount(
      () => createElement(Refused, { titleId: TITLE_ID, parts: [part], want: { id: "want_1" }, onChanged: (notice?: string) => said.push(notice) }),
      `/wants/want_1`,
      {
        refusal_list,
        refusal_clear: { cleared: 1, part, change: "1 refusal forgotten" },
        want_search: { jobs: [], not_searched, part_ids: [] },
      },
    );
    await page.click(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Forget")[0]);
  }
  assert.deepEqual(said, ["Canceled", "Already running"]);
});
