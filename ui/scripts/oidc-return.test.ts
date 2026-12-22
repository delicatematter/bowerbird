// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { oidcReturn } from "../src/oidc-return.ts";

const read = (query: string, started: string | null = "ours") => oidcReturn(new URLSearchParams(query), started);

test("a link's error is not shown: only the sign-in this tab started can say why it failed", () => {
  assert.equal(read("error=Your account is locked"), undefined);
  assert.equal(read("error=Your account is locked&state=guess"), undefined);
  assert.equal(read("error=Your account is locked&state=", ""), undefined);
  assert.equal(read("error=Your account is locked&state=ours", null), undefined);
});

test("the provider's own refusal is read, its description first", () => {
  assert.deepEqual(read("error=access_denied&state=ours"), { refused: "access_denied" });
  assert.deepEqual(read("error=access_denied&error_description=Not in the group&state=ours"), { refused: "Not in the group" });
});

// The server checks a code's state, and its error is Bowerbird's own.
test("a code goes to the server whatever its state", () => {
  assert.deepEqual(read("code=c&state=other"), { code: "c", state: "other" });
  assert.equal(read("code=c"), undefined);
});
