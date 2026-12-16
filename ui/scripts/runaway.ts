// Test processes that run away, for `limits.test.ts`; `RUNAWAY` picks which.
import { writeFileSync } from "node:fs";
import { test } from "node:test";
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
  writeFileSync(process.env.PID_FILE!, String(process.pid));
  await new Promise(() => {});
});
