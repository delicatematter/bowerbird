// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { movingPlaces, placesOf } from "../src/title-places.ts";

const at = (path: string, media_path_id = "tv") => ({ media_path_id, path });

test("a film lists its files whole, a show each folder once", () => {
  assert.deepEqual(placesOf([at("Heat (1995)/cd1.mkv", "movies"), at("Heat (1995)/cd2.mkv", "movies")], false).map((one) => one.path), ["Heat (1995)/cd1.mkv", "Heat (1995)/cd2.mkv"]);
  assert.deepEqual(placesOf([at("Dark/Season 1/a.mkv"), at("Dark/Season 2/b.mkv"), at("Dark/a.mkv", "old"), at("loose.mkv")], true), [
    at("Dark"),
    at("Dark", "old"),
    at("loose.mkv"),
  ]);
});

test("a move lists what is left in the old place, and the new place once all has moved", () => {
  const move = { from: "tv", to: "old" };
  const paths = (files: ReturnType<typeof at>[]) => movingPlaces(files, false, move).map((one) => one.path);
  assert.deepEqual(paths([at("Heat (1995)/cd1.mkv"), at("Heat (1995)/cd2.mkv", "old")]), ["Heat (1995)/cd1.mkv"]);
  assert.deepEqual(paths([at("Heat (1995)/cd1.mkv", "old"), at("Heat (1995)/cd2.mkv", "old")]), ["Heat (1995)/cd1.mkv", "Heat (1995)/cd2.mkv"]);
});
