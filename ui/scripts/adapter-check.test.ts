// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { fixturePasses } from "../src/adapter-check.ts";
import type { AdapterProblem } from "../src/types.ts";

test("a fixture passes only when the check ran it and lists every problem", () => {
  const about = (fixture: string | null) => ({ at: "x", message: "y", fixture }) as AdapterProblem;
  assert.equal(fixturePasses({ passes: false, total: 1, problems: [about("page")] }, "page"), false);
  assert.equal(fixturePasses({ passes: false, total: 1, problems: [about("page")] }, "feed"), true);
  assert.equal(fixturePasses({ passes: false, total: 2, problems: [about("page")] }, "feed"), undefined, "a problem that is not listed");
  assert.equal(fixturePasses({ passes: false, total: 1, problems: [about(null)] }, "feed"), undefined, "the source kept it from running");
});
