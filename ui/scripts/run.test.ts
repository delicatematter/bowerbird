// pnpm test
// #2357: a test file whose results do not all arrive fails the run, by name.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";

const ui = new URL("..", import.meta.url).pathname;
// Without it a child runner reports to this test process instead of running as a runner.
const { NODE_TEST_CONTEXT: _, ...env } = process.env;
const run = (ends: string) =>
  spawnSync(process.execPath, ["scripts/run.ts", "scripts/unreported.ts"], {
    cwd: ui,
    encoding: "utf8",
    timeout: 15_000,
    env: { ...env, ENDS: ends },
  });
// The counts vary: a process that ends at once can drop everything it had not yet written out.
const named = /✖ scripts\/unreported\.ts: \d+ of \d+ tests reported, no summary/;

// Mutation: the check in `run.ts`'s `report.on("end")` removed: the line naming the file is missing.
test("a test file whose process is killed mid-run fails the run and is named", () => {
  const ran = run("kill");
  assert.notEqual(ran.status, 0);
  assert.match(ran.stdout, named);
});

// Mutation: `process.exitCode = 1` removed from that check: the run exits 0.
test("a test file whose process exits cleanly mid-run fails the run and is named", () => {
  const ran = run("exit");
  assert.notEqual(ran.status, 0, ran.stdout);
  assert.match(ran.stdout, named);
});
