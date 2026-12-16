// pnpm test
// #2101: a UI test process that runs away ends within seconds, naming its test.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { COMMAND, LIMITS } from "./limits.ts";

const ui = new URL("..", import.meta.url).pathname;
// Without it a child runner reports to this test process instead of running as a runner.
const { NODE_TEST_CONTEXT: _, ...env } = process.env;
const node = (args: string[], runaway: string) =>
  spawnSync(process.execPath, args, { cwd: ui, encoding: "utf8", timeout: 15_000, env: { ...env, RUNAWAY: runaway } });

const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
  } catch {
    return false;
  }
  // In a container whose init never reaps, an ended orphan stays a zombie, which `kill` still finds.
  try {
    return readFileSync(`/proc/${pid}/stat`, "utf8").split(") ")[1]?.[0] !== "Z";
  } catch {
    return true;
  }
};

// Mutation: the watchdog's resident check removed: the fixture runs on to spawnSync's 15 s timeout.
test("a test that allocates without end is ended at the resident cap, by name", () => {
  const started = Date.now();
  const ran = node(["scripts/run.ts", "scripts/runaway.ts"], "memory");
  assert.notEqual(ran.status, 0);
  assert.match(ran.stdout + ran.stderr, new RegExp(`"allocates without end" passed ${LIMITS.residentMb} MB resident`));
  assert.ok(Date.now() - started < 10_000, "within seconds");
});

// Mutation: the heap-flag check removed from `watchdog.ts`: the bare run passes.
test("a bare node --test of a test that uses the limits fails at once with the command to use", () => {
  const ran = node(["--test", "scripts/runaway.ts"], "none");
  assert.notEqual(ran.status, 0);
  assert.ok((ran.stdout + ran.stderr).includes(COMMAND));
});

// Mutation: the watchdog's parent check removed: the test process outlives the runner.
test("a test process whose runner is gone ends itself", async () => {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-2101-"));
  const pidFile = join(dir, "pid");
  const runner = spawn(process.execPath, ["scripts/run.ts", "scripts/runaway.ts"], {
    cwd: ui,
    stdio: "ignore",
    env: { ...env, RUNAWAY: "hang", PID_FILE: pidFile },
  });
  let pid = 0;
  try {
    for (let round = 0; round < 100 && !existsSync(pidFile); round++) await wait(50);
    assert.ok(existsSync(pidFile), "runner started");
    pid = Number(readFileSync(pidFile, "utf8"));
    // 0 would signal this test's own process group.
    assert.ok(pid > 0, "a pid");
    runner.kill("SIGKILL");
    for (let round = 0; round < 40 && alive(pid); round++) await wait(50);
    assert.ok(!alive(pid), "ended within 2 s");
  } finally {
    runner.kill("SIGKILL");
    if (pid && alive(pid)) process.kill(pid, "SIGKILL");
    rmSync(dir, { recursive: true, force: true });
  }
});
