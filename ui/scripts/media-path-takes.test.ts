// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_TAKES, rulesOf } from "../src/media-path-takes.ts";

test("a Media path added with the defaults takes films and shows", () => {
  assert.deepEqual(rulesOf(DEFAULT_TAKES), [{ kind: "film" }, { kind: "show" }]);
});

test("None takes nothing", () => {
  assert.deepEqual(rulesOf("none"), []);
});
