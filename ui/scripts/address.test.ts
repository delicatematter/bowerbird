// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressedId } from "../src/nav.ts";

test("an item's address gives its id, and one that does not decode names nothing", () => {
  const id = (path: string) => addressedId(path, "/settings/trackers");
  assert.equal(id("/settings/trackers/my-site"), "my-site");
  assert.equal(id("/settings/trackers/my%20site"), "my site");
  assert.equal(id("/settings/trackers/%E0%A4%A"), undefined);
  assert.equal(id("/settings/trackers/"), undefined);
  assert.equal(id("/settings/trackers/a/b"), undefined);
  assert.equal(id("/settings/adapters/my-site"), undefined);
});
