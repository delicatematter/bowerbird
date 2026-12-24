import assert from "node:assert/strict";
import { test } from "node:test";
import { scansReached } from "../src/scan-progress.ts";

test("a scan's count stands from its end until the next one starts", () => {
  const media_path_id = "films";
  const at = (files: number, done?: number) => ({ name: "scan_progress" as const, media_path_id, files, done });
  const steps: [string, Parameters<typeof scansReached>[1], { files: number; done?: number } | undefined][] = [
    ["listing", at(120), { files: 120, done: undefined }],
    ["reading", at(380, 379), { files: 380, done: 379 }],
    ["another one starts", { name: "scan", media_path_id: "shows", running: true }, { files: 380, done: 379 }],
    ["it ends", { name: "scan", media_path_id, running: false }, { files: 380, done: 379 }],
    ["it starts again", { name: "scan", media_path_id, running: true }, undefined],
  ];
  let live: ReturnType<typeof scansReached> = new Map();
  for (const [name, nudge, reached] of steps) {
    live = scansReached(live, nudge);
    assert.deepEqual(live.get(media_path_id), reached, name);
  }
});
