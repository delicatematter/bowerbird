// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { foundFor, probeOf, withFilesystems } from "../src/filesystem-probe.ts";

const ZFS = { folder: true, filesystem: { kind: "zfs" as const, unsure: false } };
const UNSURE = { folder: true, filesystem: { kind: "plain" as const, unsure: true } };

test("a folder with no filesystem is probed by itself, and what is found is filled in", () => {
  assert.deepEqual(probeOf("/tv", undefined, undefined), { state: "running" });
  assert.equal(foundFor("/tv", undefined, undefined), undefined);
  assert.equal(foundFor("/tv", ZFS, undefined), "zfs");
  assert.deepEqual(probeOf("/tv", ZFS, { folder: "/tv", probed: true }), { state: "found" });
  assert.deepEqual(probeOf("/tv", UNSURE, undefined), { state: "unsure" });
});

test("a saved or picked filesystem stands until the folder changes", () => {
  const settled = { folder: "/tv", probed: false };
  assert.equal(foundFor("/tv", ZFS, settled), undefined);
  assert.equal(probeOf("/tv", ZFS, settled), undefined);
  assert.equal(foundFor("/shows", ZFS, settled), "zfs");
});

test("nothing is probed with no folder typed, or one its path refuses", () => {
  assert.equal(probeOf("", undefined, undefined), undefined);
  assert.equal(probeOf("/gone", { folder: false, error: "no folder there" }, undefined), undefined);
  assert.equal(probeOf("/in", { folder: true, overlaps: "inside another" }, undefined), undefined);
  assert.equal(probeOf("/tv", { folder: false, failed: true, error: "no answer" }, undefined), undefined);
});

test("setup fills in each filesystem found but never over one that is there", () => {
  const item = { media_paths: [{ id: "a", path: "/a" }, { id: "b", path: "/b", storage: { filesystem: "plain" } }, { id: "c", path: "/c" }, { id: "d", path: "/d" }] };
  const filled = withFilesystems(item, { "/a": ZFS, "/b": ZFS, "/c": UNSURE });
  assert.deepEqual(filled.media_paths, [{ ...item.media_paths[0], storage: { filesystem: "zfs" } }, ...item.media_paths.slice(1)]);
});
