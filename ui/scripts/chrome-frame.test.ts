// pnpm test
// #2341: a test process killed mid-measure takes its Chrome down with it.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { setTimeout as wait } from "node:timers/promises";
import { BROWSER_ENV, STARTS_ENV } from "./chrome.ts";
import { CHROME, noChrome } from "./chrome-frame.ts";
import { HEAP_FLAG, LIMITS } from "./limits.ts";
import { CHROME_ARGS } from "./overflow.mjs";

const ui = new URL("..", import.meta.url).pathname;
// Without it a child runner reports to this test process instead of running as a runner.
// Without the run's Chrome a child starts its own, which is what these tests watch.
const { NODE_TEST_CONTEXT: _, [BROWSER_ENV]: __, ...env } = process.env;

/** Pids of the processes whose command line names `folder`. */
const running = (folder: string) =>
  spawnSync("ps", ["-Ao", "pid=,command="], { encoding: "utf8" })
    .stdout.split("\n")
    .filter((line) => line.includes(folder))
    .map((line) => Number.parseInt(line, 10));

// Mutation: `startChrome` spawns Chrome directly, as before #2341: its Chrome outlives the killed test.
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
      const frame = readdirSync(dir).find((name) => name.startsWith("bowerbird-chrome-"));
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

// Mutation: `run.ts` starts no Chrome: each file starts its own.
test("a test run starts one Chrome and leaves nothing of it", { skip: noChrome }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-2805-"));
  const starts = join(dir, "starts");
  try {
    const run = spawn(process.execPath, ["scripts/run.ts", "scripts/skip-link.test.ts", "scripts/page-width.test.ts"], {
      cwd: ui,
      stdio: "ignore",
      env: { ...env, TMPDIR: dir, [STARTS_ENV]: starts },
    });
    const code = await new Promise((done) => run.on("close", done));
    assert.equal(code, 0, "the run passed");
    assert.equal(readFileSync(starts, "utf8").trim().split("\n").length, 1, "Chrome starts");
    assert.deepEqual(running(dir), [], "no Chrome process of the run is left");
    assert.deepEqual(readdirSync(dir).filter((name) => name.startsWith("bowerbird-")), [], "no temp folder is left");
  } finally {
    for (const pid of running(dir)) spawnSync("kill", ["-KILL", String(pid)]);
    rmSync(dir, { recursive: true, force: true });
  }
});

/** Where macOS Chrome copies its app bundle at each start (#2804); none off macOS. */
const clones =
  process.platform === "darwin"
    ? join(dirname(execFileSync("getconf", ["DARWIN_USER_TEMP_DIR"], { encoding: "utf8" }).trim()), "X", "com.google.Chrome.code_sign_clone")
    : "";

/** How many clone folders were created from `from` to `to`, in ms. */
const bornBetween = (from: number, to: number) =>
  readdirSync(clones).filter((name) => {
    try {
      const born = statSync(join(clones, name)).birthtimeMs;
      return born >= from && born <= to;
    } catch {
      return false; // Removed while listed.
    }
  }).length;

/** Starts Chrome as every launch does; resolves with when it started and when it was up. */
async function start(profile: string): Promise<{ from: number; to: number }> {
  const from = Date.now();
  const chrome = spawn(CHROME, [...CHROME_ARGS, "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], {
    detached: true,
    stdio: ["ignore", "ignore", "pipe"],
  });
  try {
    let said = "";
    await new Promise<void>((up, failed) => {
      chrome.stderr.setEncoding("utf8").on("data", (chunk: string) => (said += chunk).includes("DevTools listening") && up());
      chrome.on("close", () => failed(new Error(`Chrome ended before it was up: ${said}`)));
    });
    return { from, to: Date.now() };
  } finally {
    process.kill(-chrome.pid!, "SIGKILL");
  }
}

// Mutation: drop `--disable-features=MacAppCodeSignClone` from `CHROME_ARGS`: every start makes a copy.
// Chrome copies before it is up, so the window ends there. Other test runs start Chrome too and
// a copy in one window may be theirs: one clean start of five passes.
test("a Chrome start makes no copy of Chrome", { skip: noChrome || (!existsSync(clones) && "no clone folder") }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-2804-"));
  try {
    const copies: number[] = [];
    for (let attempt = 0; attempt < 5; attempt++) {
      const { from, to } = await start(join(dir, String(attempt)));
      copies.push(bornBetween(from, to));
      if (copies.at(-1) === 0) return;
    }
    assert.fail(`every start made a copy: ${copies.join(" ")}`);
  } finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
  }
});
