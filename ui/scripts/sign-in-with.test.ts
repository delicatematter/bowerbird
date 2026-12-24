import assert from "node:assert/strict";
import { test } from "node:test";
import { API_KEY, PASSWORD, USERNAME, signInWith, signInWrites } from "../src/sign-in-with.ts";

const from = (values: Record<string, unknown>) => (key: string) => values[key];

test("a value given decides, then the one picked, then the one asked for", () => {
  assert.equal(signInWith(from({ [API_KEY]: API_KEY }), "password", false), "api_key");
  assert.equal(signInWith(from({ [USERNAME]: "admin" }), "api_key", true), "password");
  assert.equal(signInWith(from({ [PASSWORD]: PASSWORD }), "api_key", true), "password");
  const none = from({ [USERNAME]: "", [PASSWORD]: null });
  assert.equal(signInWith(none, "password", true), "password");
  assert.equal(signInWith(none, undefined, true), "api_key");
  assert.equal(signInWith(none, undefined, false), "password");
});

test("a change of sign-in never leaves both, and back again is what was saved", () => {
  const saved = from({ [USERNAME]: "admin", [PASSWORD]: PASSWORD });
  const toKey = Object.fromEntries(signInWrites("api_key", saved, "typed"));
  assert.deepEqual(toKey, { [USERNAME]: null, [PASSWORD]: null, [API_KEY]: undefined });
  const back = Object.fromEntries(signInWrites("password", saved, "typed"));
  assert.deepEqual(back, { [API_KEY]: null, [USERNAME]: "admin", [PASSWORD]: PASSWORD });
  const filledIn = Object.fromEntries(signInWrites("password", from({}), "someone"));
  assert.equal(filledIn[USERNAME], "someone");
});
