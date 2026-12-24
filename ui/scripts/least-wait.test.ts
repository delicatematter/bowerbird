// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { LEAST_WAIT_MS, leastWait } from "../src/least-wait.ts";

/** How `wait` stands after each of `at` milliseconds. */
async function standsAt(clock: { tick: (ms: number) => void }, wait: Promise<string>, at: number[]) {
  let now = "waits";
  wait.then(
    (answer) => (now = answer),
    (error: Error) => (now = error.message),
  );
  const seen: string[] = [];
  let passed = 0;
  for (const ms of at) {
    clock.tick(ms - passed);
    passed = ms;
    await new Promise(setImmediate);
    seen.push(now);
  }
  return seen;
}

test("an answer or an error ready at once stands only after the least wait", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const at = [0, LEAST_WAIT_MS - 1, LEAST_WAIT_MS];
  assert.deepEqual(await standsAt(t.mock.timers, leastWait(Promise.resolve("ready")), at), ["waits", "waits", "ready"]);
  assert.deepEqual(await standsAt(t.mock.timers, leastWait(Promise.reject(new Error("refused"))), at), ["waits", "waits", "refused"]);
});

test("an answer later than the least wait stands as soon as it comes", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const late = new Promise<string>((done) => setTimeout(() => done("ready"), LEAST_WAIT_MS * 3));
  assert.deepEqual(await standsAt(t.mock.timers, leastWait(late), [LEAST_WAIT_MS, LEAST_WAIT_MS * 3 - 1, LEAST_WAIT_MS * 3]), ["waits", "waits", "ready"]);
});
