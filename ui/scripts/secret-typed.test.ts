// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { secretTyped } from "../src/secret-typed.ts";

test("typing into an empty field names a new Secret; emptying it puts the field back", () => {
  const typed = secretTyped({ value: null }, "qbittorrent.main.password", "hunter2");
  assert.equal(typed.name, "qbittorrent.main.password");
  assert.equal(typed.pending, "hunter2");
  assert.equal(typed.field.value, "qbittorrent.main.password");

  const fewer = secretTyped(typed.field, "qbittorrent.main.password", "h");
  assert.equal(fewer.field.value, "qbittorrent.main.password");

  const cleared = secretTyped(fewer.field, "qbittorrent.main.password", "");
  assert.equal(cleared.pending, undefined);
  assert.deepEqual(cleared.field, { value: null });
});

test("a key left out comes back left out", () => {
  const typed = secretTyped({ value: undefined }, "tmdb-key", "abc");
  assert.deepEqual(secretTyped(typed.field, "tmdb-key", "").field, { value: undefined });
});

test("a field naming a Secret keeps its name when the new value is emptied", () => {
  const typed = secretTyped({ value: "shared-key" }, "tmdb-key", "abc");
  assert.equal(typed.name, "shared-key");
  assert.equal(typed.field.value, "shared-key");
  const cleared = secretTyped(typed.field, "tmdb-key", "");
  assert.equal(cleared.pending, undefined);
  assert.deepEqual(cleared.field, { value: "shared-key" });
});

test("a field saved after typing keeps its name when a new value is emptied", () => {
  const typed = secretTyped({ value: "tmdb-key" }, "tmdb-key", "x");
  assert.deepEqual(typed.field, { value: "tmdb-key" });
  assert.deepEqual(secretTyped(typed.field, "tmdb-key", "").field, { value: "tmdb-key" });
});
