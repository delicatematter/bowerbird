// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { sameMisses } from "../src/missed-groups.ts";
import type { Missed, SearchFailure } from "../src/types.ts";

const miss = (job_id: string, lead: string, releases: number, failed: SearchFailure | null = null, lacked?: string): Missed => ({
  asked: failed ? 0 : 1,
  best: lacked ? { release_name: job_id, quality: { resolution: "1080p", source: "web_dl", size: null }, ruled_out: "no_level", rule: null, reason: "", lacked } as Missed["best"] : null,
  causes: [],
  job_id,
  lead,
  outcome: null,
  part_ids: [job_id],
  profile_id: "hd",
  releases,
  terms: [{ tracker_id: "nova", releases, terms: `show ${job_id}`, failed }],
  unsearched: failed ? ["nova"] : [],
  unsure: [],
});

test("misses that came to the same share a group whatever was asked, and any other stands alone", () => {
  const groups = sameMisses([
    miss("e7", "Not searched: nova", 0, "unanswered"),
    miss("e6", "Nothing found", 0),
    miss("e5", "Not searched: nova", 0, "unanswered"),
    miss("e4", "Not searched: nova", 0, "refused"),
    miss("e3", "1 found, outside the profile", 1, null, "no level for 1080p"),
    miss("e2", "1 found, outside the profile", 1, null, "no level for 1080p"),
    miss("e1", "1 found, outside the profile", 1, null, "40GB/h, max 28GB/h"),
    miss("e0", "Nothing found", 0),
  ]);
  assert.deepEqual(
    groups.map((group) => group.map((one) => one.job_id)),
    [["e7", "e5"], ["e6", "e0"], ["e4"], ["e3", "e2"], ["e1"]],
  );
});
