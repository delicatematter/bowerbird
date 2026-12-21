import assert from "node:assert/strict";
import { test } from "node:test";
import { byPlace, invalidItemLine } from "../src/banner-lines.ts";

const line = (key: string, to: string) => ({ key, text: key, to, fix: "Fix" });

test("#3177: a Config file's line names the file, its first reason and how many more", () => {
  const field = { field: "media_paths", message: "a list" };
  const library = invalidItemLine({ kind: "library", file: "library/library.yaml", errors: [field] });
  assert.equal(library.text, "library/library.yaml does not load, so it is not used: check media_paths (a list)");
  assert.equal(library.to, "/settings/storage");
  const whole = invalidItemLine({ kind: "tracker", file: "trackers/harbor.yaml", errors: [{ field: "", message: "not valid YAML" }, field] });
  assert.equal(whole.text, "trackers/harbor.yaml does not load, so it is not used: not valid YAML, and 1 more");
});

test("#3177: a Config file's line stands beside another line to the same page, and hides none", () => {
  const files = ["harbor", "lantern"].map((id) =>
    invalidItemLine({ kind: "tracker", file: `trackers/${id}.yaml`, errors: [{ field: "", message: "not valid YAML" }] }),
  );
  const lines = [...files, line("trackers", "/settings/trackers"), line("media_paths", "/settings/storage"), line("defaults", "/settings/storage")];
  assert.deepEqual(byPlace(lines).map((l) => l.key), ["trackers/harbor.yaml", "trackers/lantern.yaml", "trackers", "media_paths"]);
});
