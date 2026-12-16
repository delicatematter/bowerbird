// Ends a test process that passes its resident cap, outlives its test's time, or loses its parent.
// `run.ts` preloads it; `page.ts` imports it so a bare `node --test` of a page test fails at once.
// A worker thread: the test's own thread can be stuck in a synchronous loop (#2101).
import { writeSync } from "node:fs";
import { afterEach, beforeEach } from "node:test";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";
import { COMMAND, HEAP_FLAG, LIMITS } from "./limits.ts";

type Given = { file: string; parent: number };

/** The test under way, by its full name. */
export let currentTest = "loading the file";

if (isMainThread) {
  if (!process.execArgv.includes(HEAP_FLAG)) {
    throw new Error(`UI tests run under their memory and time limits: \`${COMMAND}\` (AGENTS.md)`);
  }
  const given: Given = { file: process.argv[1] ?? "test", parent: process.ppid };
  const watchdog = new Worker(new URL(import.meta.url), { workerData: given });
  watchdog.unref();
  // Only the name: a test may mock this thread's `Date`, so the worker keeps the time.
  beforeEach((context) => watchdog.postMessage((currentTest = context.fullName)));
  // Restarts the clock, so a slow `after` hook is not charged to the last test.
  afterEach((context) => watchdog.postMessage((currentTest = `after "${context.fullName}"`)));
} else {
  const { file, parent } = workerData as Given;
  let current = { name: currentTest, at: Date.now() };
  parentPort?.on("message", (name: string) => (current = { name, at: Date.now() }));
  // `writeSync` and SIGKILL: the test's thread may never run again to print or exit. The write
  // fails once the parent that reads it is gone.
  const end = (why: string) => {
    try {
      writeSync(2, `\n${file}: "${current.name}" ${why}\n`);
    } finally {
      process.kill(process.pid, "SIGKILL");
    }
  };
  setInterval(() => {
    if (process.memoryUsage.rss() > LIMITS.residentMb * 2 ** 20) end(`passed ${LIMITS.residentMb} MB resident`);
    else if (Date.now() - current.at > LIMITS.testMs + LIMITS.graceMs) end(`ran past ${(LIMITS.testMs + LIMITS.graceMs) / 1000} s`);
    else if (process.ppid !== parent) end("lost its parent");
  }, 100);
}
