// pnpm check
// BEHAVIORS.md 8.39: waiting Tasks are grouped by the day they start, on this computer's clock.
import assert from "node:assert/strict";
import { test } from "node:test";
import { byDay } from "../src/task-days.ts";
import type { TaskWait } from "../src/types.ts";

const now = new Date(2026, 11, 30, 22, 0).getTime();
const at = (day: number, hour: number) => new Date(2026, 11, day, hour).toISOString();
const task = (not_before: string | null, waits: TaskWait | null = null) => ({ not_before, waits });

test("a waiting Task is under the day it starts, and one that may start is under today", () => {
  const due = task(null);
  const passed = task(at(29, 12));
  const held = task(at(29, 12), { why: "rate_limited", until: at(30, 23) });
  const pastMidnight = task(at(31, 0));
  const newYear = task(at(32, 5));
  const days = byDay([due, passed, held, pastMidnight, newYear], now);
  assert.deepEqual(days.map((day) => day.tasks), [[due, passed, held], [pastMidnight], [newYear]]);
  assert.equal(new Set(days.map((day) => day.day)).size, 3);
});
