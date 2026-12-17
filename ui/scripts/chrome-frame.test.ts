// pnpm test
// #2341: a test process killed mid-measure takes its Chrome down with it.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { noChrome } from "./chrome-frame.ts";
import { HEAP_FLAG, LIMITS } from "./limits.ts";

const ui = new URL("..", import.meta.url).pathname;
// Without it a child runner reports to this test process instead of running as a runner.
const { NODE_TEST_CONTEXT: _, ...env } = process.env;

/** Pids of the processes whose command line names `folder`. */
const running = (folder: string) =>
  spawnSync("ps", ["-Ao", "pid=,command="], { encoding: "utf8" })
    .stdout.split("\n")
    .filter((line) => line.includes(folder))
    .map((line) => Number.parseInt(line, 10));

// Mutation: `dump` spawns Chrome directly, as before #2341: its Chrome outlives the killed test.
test("a test process killed mid-measure leaves no Chrome running", { skip: noChrome }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-2341-"));
  const measuring = spawn(process.execPath, [HEAP_FLAG, "scripts/runaway.ts"], {
    cwd: ui,
    stdio: "ignore",
    env: { ...env, RUNAWAY: "chrome", TMPDIR: dir },
  });
  let profile = "";
  try {
    // Past the two sh and Chrome itself: a helper has started, so the check proves helpers die.
    const started = () => profile && running(profile).length > 3;
    for (let round = 0; round < LIMITS.testMs / 50 && !started(); round++) {
      await wait(50);
      const frame = readdirSync(dir).find((name) => name.startsWith("bowerbird-frame-"));
      if (frame) profile = join(dir, frame, "profile");
    }
    assert.ok(started(), "Chrome and a helper started");
    measuring.kill("SIGKILL");
    for (let round = 0; round < 60 && running(profile).length; round++) await wait(50);
    assert.deepEqual(running(profile), [], "every Chrome process ended within 3 s");
  } finally {
    measuring.kill("SIGKILL");
    if (profile) for (const pid of running(profile)) spawnSync("kill", ["-KILL", String(pid)]);
    rmSync(dir, { recursive: true, force: true });
  }
});
