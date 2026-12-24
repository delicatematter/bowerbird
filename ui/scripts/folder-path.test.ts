import assert from "node:assert/strict";
import { test } from "node:test";
import { folderAbove, folderIn } from "../src/folder-path.ts";

test("a folder opened and left again is where it was, at the top too", () => {
  for (const [path, name, inside] of [
    ["/", "media", "/media"],
    ["/media", "films", "/media/films"],
  ]) {
    assert.equal(folderIn(path, name), inside);
    assert.equal(folderAbove(inside), path);
  }
  assert.equal(folderAbove("/"), undefined);
});
