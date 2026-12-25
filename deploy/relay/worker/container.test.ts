import assert from "node:assert/strict";
import { test } from "node:test";
import { OneContainer, type Container, type Keys, type Kv } from "./container.ts";

const IMAGE = "registry.example/bowerbird-relay@sha256:made-up";
const OLD: Keys = { TMDB_TOKEN: "made-up-tmdb-old", TVDB_KEY: "made-up-tvdb" };
const NEW: Keys = { TMDB_TOKEN: "made-up-tmdb-new", TVDB_KEY: "made-up-tvdb" };

/** One container as Cloudflare runs it: it exits soon after a SIGTERM and answers /health at once. */
function cloudflare() {
  const starts: Record<string, string>[] = [];
  let storeReached = false;
  const signals: number[] = [];
  let running = false;
  let stopped = () => {};
  const container: Container = {
    get running() {
      return running;
    },
    images: { relay: IMAGE },
    start(options) {
      running = true;
      assert.ok(storeReached, "the store is set up before each start");
      starts.push(options.env);
    },
    inspect: async () => (running ? { image: IMAGE } : null),
    monitor: () => (running ? new Promise((done) => (stopped = done)) : Promise.resolve()),
    async destroy() {
      running = storeReached = false;
    },
    signal(signo) {
      signals.push(signo);
      // The relay exits after the signal, not during it.
      queueMicrotask(() => {
        running = storeReached = false;
        stopped();
      });
    },
    getTcpPort: () => ({ fetch: async () => new Response("ok") }),
    setInactivityTimeout: async () => {},
  };
  const stored = new Map<string, unknown>();
  const kv: Kv = { get: (key) => stored.get(key), put: (key, value) => stored.set(key, value) };
  const reachStore = async () => {
    storeReached = true;
  };
  const one = (keys: Keys) => new OneContainer(container, kv, keys, reachStore);
  return { container, one, stored, starts, signals };
}

test("the same keys start nothing new after the Durable Object restarts", async () => {
  const { container, one, starts, signals } = cloudflare();
  await one(OLD).running();

  // A deploy that changes no key restarts the Durable Object, not the container.
  const after = one(OLD);
  await after.running();
  await after.running();

  assert.deepEqual(starts, [{ ...OLD }]);
  assert.deepEqual(signals, []);
});

test("a changed key replaces the container once, and nothing logs or stores a key or its hash", async () => {
  const { one, stored, starts, signals } = cloudflare();
  const logged: unknown[][] = [];
  const kept = { ...console };
  for (const level of ["log", "info", "warn", "error", "debug"] as const) console[level] = (...args) => logged.push(args);
  try {
    await one(OLD).running();

    const after = one(NEW);
    await after.running();
    await after.running();
  } finally {
    Object.assign(console, kept);
  }

  assert.deepEqual(starts, [{ ...OLD }, { ...NEW }]);
  assert.deepEqual(signals, [15], "stopped once, before the new start");
  assert.deepEqual(logged, []);
  const all = JSON.stringify([...stored]);
  for (const key of [...Object.values(OLD), ...Object.values(NEW)]) assert.ok(!all.includes(key), all);
});

test("two requests arriving together after a change start one container", async () => {
  const { container, one, starts, signals } = cloudflare();
  await one(OLD).running();

  const after = one(NEW);
  await Promise.all([after.running(), after.running()]);

  assert.deepEqual(starts, [{ ...OLD }, { ...NEW }]);
  assert.deepEqual(signals, [15]);
  assert.equal(container.running, true);
});
