import assert from "node:assert/strict";
import { test } from "node:test";
import { folderAbove, folderIn, foldersTo, nearestFolder } from "../src/folder-path.ts";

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

test("a folder's way down starts at the top, however its path is written", () => {
  assert.deepEqual(foldersTo("/"), ["/"]);
  assert.deepEqual(foldersTo("/media//films/"), ["/", "/media", "/media/films"]);
});

test("the picker opens at the folder in the field, else at the nearest one above it", async () => {
  const there = (path: string) => Promise.resolve(["/media", "/media/films"].includes(path));
  for (const [from, path, missing] of [
    ["", "/", false],
    ["/", "/", false],
    ["/media/films/", "/media/films", false],
    ["/media/shows/kids", "/media", true],
    ["/gone", "/", true],
    ["media", "/", true],
  ] as const) {
    assert.deepEqual(await nearestFolder(from, there), { path, missing }, from);
  }
});
