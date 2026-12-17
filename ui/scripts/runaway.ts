// Test processes that run away, for `limits.test.ts` and `chrome-frame.test.ts`; `RUNAWAY` picks which.
import { renameSync, writeFileSync } from "node:fs";
import { test } from "node:test";
import { measure } from "./chrome-frame.ts";
import { LIMITS } from "./limits.ts";
import "./watchdog.ts";

const runaway = process.env.RUNAWAY;

test("allocates without end", { skip: runaway !== "memory" }, () => {
  const kept: Buffer[] = [];
  // Paced, so the 100 ms between the watchdog's looks overshoots by little; and stopped at twice the
  // cap, so a broken watchdog fails the test instead of taking the machine.
  const pause = new Int32Array(new SharedArrayBuffer(4));
  for (;;) {
    if (kept.length < (2 * LIMITS.residentMb) / 16) kept.push(Buffer.alloc(16 * 2 ** 20, 1));
    Atomics.wait(pause, 0, 0, 10);
  }
});

test("never settles", { skip: runaway !== "hang" }, async () => {
  // Renamed into place: the test polls for the file, and an empty one read as pid 0 is its own
  // process group, which never ends (#2132).
  const pidFile = process.env.PID_FILE!;
  writeFileSync(`${pidFile}.part`, String(process.pid));
  renameSync(`${pidFile}.part`, pidFile);
  await new Promise(() => {});
});

test("measures a page that never finishes", { skip: runaway !== "chrome" }, async () => {
  await measure("", 400, "for (;;) {}");
});
