import assert from "node:assert/strict";
import { test } from "node:test";
import { OneContainer, type Container, type Keys, type Kv } from "./container.ts";

const IMAGE = "registry.example/bowerbird-relay@sha256:made-up";
const OLD: Keys = { TMDB_TOKEN: "made-up-tmdb-old", TVDB_KEY: "made-up-tvdb" };
const NEW: Keys = { TMDB_TOKEN: "made-up-tmdb-new", TVDB_KEY: "made-up-tvdb" };

/** One container as Cloudflare runs it: it exits soon after a SIGTERM and answers /health at once. */
function cloudflare() {
  const starts: Record<string, string>[] = [];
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
      starts.push(options.env);
    },
    inspect: async () => (running ? { image: IMAGE } : null),
    monitor: () => (running ? new Promise((done) => (stopped = done)) : Promise.resolve()),
    async destroy() {
      running = false;
    },
    signal(signo) {
      signals.push(signo);
      // The relay exits after the signal, not during it.
      queueMicrotask(() => {
        running = false;
        stopped();
      });
    },
    getTcpPort: () => ({ fetch: async () => new Response("ok") }),
    setInactivityTimeout: async () => {},
  };
  const stored = new Map<string, unknown>();
  const kv: Kv = { get: (key) => stored.get(key), put: (key, value) => stored.set(key, value) };
  return { container, kv, stored, starts, signals };
}

test("the same keys start nothing new after the Durable Object restarts", async () => {
  const { container, kv, starts, signals } = cloudflare();
  await new OneContainer(container, kv, OLD).running();

  // A deploy that changes no key restarts the Durable Object, not the container.
  const after = new OneContainer(container, kv, OLD);
  await after.running();
  await after.running();

  assert.deepEqual(starts, [{ ...OLD }]);
  assert.deepEqual(signals, []);
});

test("a changed key replaces the container once, and nothing logs or stores a key or its hash", async () => {
  const { container, kv, stored, starts, signals } = cloudflare();
  const logged: unknown[][] = [];
  const kept = { ...console };
  for (const level of ["log", "info", "warn", "error", "debug"] as const) console[level] = (...args) => logged.push(args);
  try {
    await new OneContainer(container, kv, OLD).running();

    const after = new OneContainer(container, kv, NEW);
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
  const { container, kv, starts, signals } = cloudflare();
  await new OneContainer(container, kv, OLD).running();

  const after = new OneContainer(container, kv, NEW);
  await Promise.all([after.running(), after.running()]);

  assert.deepEqual(starts, [{ ...OLD }, { ...NEW }]);
  assert.deepEqual(signals, [15]);
  assert.equal(container.running, true);
});
