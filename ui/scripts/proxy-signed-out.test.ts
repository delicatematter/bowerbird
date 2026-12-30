// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiError, PROXY_SIGNED_OUT, ask, fromProxySignIn, signedInBy } from "../src/api.ts";

const json = { "content-type": "application/json" };
const redirected = { type: "opaqueredirect", status: 0, headers: new Headers(), ok: false } as Response;

test("a redirect or a 401 without JSON is the proxy's, any other answer Bowerbird's", () => {
  assert.equal(fromProxySignIn(redirected), true);
  assert.equal(fromProxySignIn(new Response("", { status: 401 })), true);
  assert.equal(fromProxySignIn(new Response("{}", { status: 401, headers: json })), false);
  assert.equal(fromProxySignIn(new Response("", { status: 502 })), false);
});

test("a proxy's ended sign-in is told once per call, by its name, and only where a proxy signs in", async () => {
  const told: string[] = [];
  const page = new EventTarget();
  page.addEventListener(PROXY_SIGNED_OUT, (event) => told.push((event as CustomEvent<string>).detail));
  const sent: RequestInit[] = [];
  const real = { fetch: globalThis.fetch, window: globalThis.window };
  Object.assign(globalThis, {
    window: page,
    fetch: (_: string, init: RequestInit) => {
      sent.push(init);
      return Promise.resolve(redirected);
    },
  });
  try {
    assert.equal(await ask("/auth/session"), redirected);
    signedInBy("Google IAP");
    await assert.rejects(ask("/auth/session", { headers: json }), (error) => error instanceof ApiError && error.error.kind === "unauthenticated");
  } finally {
    signedInBy(null);
    Object.assign(globalThis, real);
  }
  assert.deepEqual(told, ["Google IAP"]);
  assert.equal(sent[0].redirect, undefined);
  assert.equal(sent[1].redirect, "manual");
  assert.deepEqual(sent[1].headers, { ...json, "x-requested-with": "XMLHttpRequest" });
});
