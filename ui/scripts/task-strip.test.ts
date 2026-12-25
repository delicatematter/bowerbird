import assert from "node:assert/strict";
import { test } from "node:test";
import { stripOf } from "../src/task-strip.ts";
import type { ScanProgress, Task } from "../src/types.ts";

const task = (name: string, kind: string) => ({ id: name, name, change: { kind } }) as unknown as Task;
const series = task("animated-series", "media_path.scan");
const shows = task("latenight-shows", "media_path.scan");
const search = task("films", "title.search");

test("the strip shows the first running Task, and a scan's files once it listed its folders", () => {
  const scans = new Map<string, ScanProgress>([["animated-series", { files: 1615, done: 184 }], ["latenight-shows", { files: 40 }], ["films", { files: 10, done: 5 }]]);
  const cases: [string, Task[], string | undefined, [number, number] | undefined][] = [
    ["none runs", [], undefined, undefined],
    ["two scans", [series, shows], "animated-series", [184, 1615]],
    ["the first says nothing yet, the second does", [shows, series], "latenight-shows", undefined],
    ["a search named as a Media path", [search], "films", undefined],
    ["a scan not heard of", [task("anime", "media_path.scan")], "anime", undefined],
  ];
  for (const [what, running, name, far] of cases) {
    const shown = stripOf(running, scans);
    assert.equal(shown?.task.name, name, what);
    assert.deepEqual(shown?.far && [shown.far.value, shown.far.total], far, what);
  }
});
