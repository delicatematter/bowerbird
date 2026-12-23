// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { storedOn, turned } from "../src/lets-encrypt.ts";

const EMAIL = "you@example.com";

test("an email stored with no switch is on, and a stored switch wins over it", () => {
  assert.equal(storedOn(null, EMAIL), true);
  assert.equal(storedOn(null, null), false);
  assert.equal(storedOn(false, EMAIL), false);
});

test("turning the switch there and back leaves nothing pending, and off is never undone by an email", () => {
  const older = { enabled: null, email: EMAIL };
  const fresh = { enabled: null, email: null };
  for (const [name, on, stored, email, drafts] of [
    ["an older install, off", false, older, EMAIL, false],
    ["and on again", true, older, EMAIL, null],
    ["a fresh install, on", true, fresh, null, true],
    ["and off again", false, fresh, null, null],
    ["off after an email was typed and cleared", false, fresh, "", null],
    ["off after an email was typed", false, fresh, EMAIL, false],
  ] as const) {
    assert.equal(turned(on, stored, email), drafts, name);
  }
});
