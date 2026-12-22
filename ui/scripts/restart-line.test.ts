// pnpm check
import assert from "node:assert/strict";
import { afterEach, beforeEach, mock, test } from "node:test";
import { RESTART_WORDS, RestartWatch } from "../src/restart-line.ts";
import { numbersIn } from "./numbers-in.ts";

/** Stands in for the server: down, or up as the process that started at `startedAt`. */
class Server {
  up = true;
  startedAt = "2026-12-14T10:00:00Z";
  asked = 0;
  ask = async () => {
    this.asked++;
    if (!this.up) throw new Error("connection refused");
    return this.startedAt;
  };
}

let server: Server;
let line: string | undefined;
let seen: (string | undefined)[];
let backs: number;
let watch: RestartWatch;

/** Moves the clock, then lets the stand-in's answers land. */
async function wait(ms: number) {
  for (let left = ms; left > 0; left -= 100) {
    mock.timers.tick(Math.min(100, left));
    await new Promise((resolve) => setImmediate(resolve));
  }
}

beforeEach(async () => {
  mock.timers.enable({ apis: ["setInterval", "setTimeout", "Date"], now: Date.parse("2026-12-14T12:00:00Z") });
  server = new Server();
  line = undefined;
  seen = [];
  backs = 0;
  watch = new RestartWatch(
    server.ask,
    (words) => {
      line = words;
      seen.push(words);
    },
    () => backs++,
  );
  watch.start();
  await wait(0);
});

afterEach(() => {
  watch.stop();
  mock.timers.reset();
});

/** The server's Nudges, one a second, then it stops. */
async function countDown() {
  for (const seconds of [3, 2, 1]) {
    watch.restarting(seconds);
    assert.deepEqual(numbersIn(line), [`${seconds}`]);
    await wait(1000);
  }
  server.up = false;
  watch.down(Date.now());
}

test("a restart counts down, connects, says Back online from the new process, and goes 1 sec later", async () => {
  const done = watch.restarted(3);
  await countDown();
  assert.equal(line, RESTART_WORDS.connecting);
  await wait(2000);
  assert.equal(line, RESTART_WORDS.connecting);
  server.up = true;
  server.startedAt = "2026-12-14T12:00:04Z";
  await wait(1000);
  assert.equal(line, RESTART_WORDS.back);
  assert.equal(backs, 1);
  await done;
  watch.down(null);
  await wait(999);
  assert.equal(line, RESTART_WORDS.back);
  await wait(1);
  assert.equal(line, undefined);
  assert.deepEqual(seen.slice(0, 3).map(numbersIn), [["3"], ["2"], ["1"]]);
  assert.deepEqual(seen.slice(3), [RESTART_WORDS.connecting, RESTART_WORDS.back, undefined]);
});

test("after a countdown the old process answering is not Back online; 60 secs on it says Offline and keeps trying", async () => {
  const done = watch.restarted(3);
  const failed = assert.rejects(done, /Restart failed/);
  await countDown();
  server.up = true;
  await wait(59_000);
  assert.equal(line, RESTART_WORDS.connecting);
  assert.equal(backs, 0);
  await wait(1000);
  assert.equal(line, RESTART_WORDS.offline);
  await failed;
  const asked = server.asked;
  server.startedAt = "2026-12-14T12:01:30Z";
  await wait(1000);
  assert.ok(server.asked > asked);
  assert.equal(line, RESTART_WORDS.back);
});

test("the countdown's end is the loss even before the stream says so", async () => {
  watch.restarting(1);
  await wait(1000);
  assert.equal(line, RESTART_WORDS.connecting);
});

test("the save's restart_in starts the countdown before the first Nudge", () => {
  void watch.restarted(3);
  assert.deepEqual(numbersIn(line), ["3"]);
});

test("an unplanned loss is quiet for 15 secs, then Connecting…, then Offline at 60 secs", async () => {
  server.up = false;
  watch.down(Date.now());
  await wait(14_000);
  assert.equal(line, undefined);
  assert.equal(server.asked, 1);
  await wait(1000);
  assert.equal(line, RESTART_WORDS.connecting);
  await wait(45_000);
  assert.equal(line, RESTART_WORDS.offline);
  server.up = true;
  await wait(1000);
  assert.equal(line, RESTART_WORDS.back);
  assert.equal(backs, 1);
  await wait(1000);
  assert.equal(line, undefined);
});

test("a blip shorter than 15 secs shows nothing and re-reads nothing", async () => {
  server.up = false;
  watch.down(Date.now());
  await wait(5000);
  server.up = true;
  watch.down(null);
  await wait(20_000);
  assert.deepEqual(seen, []);
  assert.equal(backs, 0);
});

test("a tab that joins while the server is down still shows the line at 15 secs", async () => {
  watch.stop();
  watch = new RestartWatch(server.ask, (words) => (line = words), () => backs++);
  watch.start();
  watch.down(Date.now());
  await wait(0);
  server.up = false;
  await wait(15_000);
  assert.equal(line, RESTART_WORDS.connecting);
});
