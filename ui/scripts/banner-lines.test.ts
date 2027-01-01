import assert from "node:assert/strict";
import { test } from "node:test";
import { byPlace } from "../src/banner-lines.ts";

const line = (key: string, to: string) => ({ key, text: key, to, fix: "Fix" });

test("of lines to the same page the first stays", () => {
  const lines = [line("trackers", "/settings/trackers"), line("media_paths", "/settings/storage"), line("defaults", "/settings/storage")];
  assert.deepEqual(byPlace(lines).map((l) => l.key), ["trackers", "media_paths"]);
});
