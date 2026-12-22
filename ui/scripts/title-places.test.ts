// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { placesOf } from "../src/title-places.ts";

const at = (path: string, media_path_id = "tv") => ({ media_path_id, path });

test("a film lists its files whole, a show each folder once", () => {
  assert.deepEqual(placesOf([at("Heat (1995)/cd1.mkv", "movies"), at("Heat (1995)/cd2.mkv", "movies")], false).map((one) => one.path), ["Heat (1995)/cd1.mkv", "Heat (1995)/cd2.mkv"]);
  assert.deepEqual(placesOf([at("Dark/Season 1/a.mkv"), at("Dark/Season 2/b.mkv"), at("Dark/a.mkv", "old"), at("loose.mkv")], true), [
    at("Dark"),
    at("Dark", "old"),
    at("loose.mkv"),
  ]);
});
