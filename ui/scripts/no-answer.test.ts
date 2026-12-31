// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiError, call } from "../src/api.ts";

const withFetch = async (fetch: typeof globalThis.fetch, work: () => Promise<void>) => {
  const real = { fetch: globalThis.fetch, localStorage: globalThis.localStorage };
  Object.assign(globalThis, { fetch, localStorage: { getItem: () => null } });
  try {
    await work();
  } finally {
    Object.assign(globalThis, real);
  }
};

test("a write that no answer came to fails at once as Bowerbird's own error, and a dropped call as itself", async () => {
  let sent = 0;
  await withFetch(
    () => (sent++, Promise.reject(new TypeError("no answer"))),
    async () => {
      await assert.rejects(call("title_create"), (error) => error instanceof ApiError && error.error.kind === "unavailable");
      await assert.rejects(call("title_list", {}, AbortSignal.abort()), TypeError);
    },
  );
  assert.equal(sent, 2);
});

test("a read that no answer came to is tried again", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let sent = 0;
  await withFetch(
    () => (sent++ === 0 ? Promise.reject(new TypeError("no answer")) : Promise.resolve(Response.json({ titles: [] }))),
    async () => {
      const read = call("title_list");
      while (sent < 1) await Promise.resolve();
      await new Promise(setImmediate);
      t.mock.timers.tick(2_000);
      assert.deepEqual(await read, { titles: [] });
    },
  );
  assert.equal(sent, 2);
});
