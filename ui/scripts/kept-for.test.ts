// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { keepFor } from "../src/kept-for.ts";

test("what a tab keeps is dropped for another user, as after a new install, and stays for the same one", () => {
  const held = new Map<string, string>();
  const session = { getItem: (key: string) => held.get(key) ?? null, setItem: (key: string, value: string) => void held.set(key, value), clear: () => held.clear() };
  let forgotten = 0;
  const signIn = (user?: string) => {
    const before = forgotten;
    keepFor(user, session, () => forgotten++);
    return { forgot: forgotten > before, kept: held.has("offers") };
  };
  signIn("user_1");
  held.set("offers", "[]");
  assert.deepEqual(signIn("user_1"), { forgot: false, kept: true }, "the same user");
  assert.deepEqual(signIn(), { forgot: true, kept: true }, "signed out");
  assert.deepEqual(signIn("user_1"), { forgot: false, kept: true }, "back");
  assert.deepEqual(signIn("user_2"), { forgot: true, kept: false }, "a new install's first user");
  held.set("offers", "[]");
  assert.deepEqual(signIn("user_2"), { forgot: false, kept: true });
});
