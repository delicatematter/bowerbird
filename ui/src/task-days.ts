// The waiting Tasks by the day each starts, as Activity's Tasks tab lists them.
import type { Task } from "./types";
import { dayLabel } from "./words.ts";

/** When a queued Task starts: once its Trackers take a search, or at its own time; undefined once it may start. */
export function startsAt(task: Pick<Task, "waits" | "not_before">, now: number): string | undefined {
  const at = task.waits?.until ?? task.not_before;
  return at != null && Date.parse(at) > now ? at : undefined;
}

/** "Today", "Tomorrow", else "27 Dec", local time. */
function startDay(at: string | undefined, now: number): string {
  const today = new Date(now);
  const day = at === undefined ? today : new Date(at);
  if (day.toDateString() === today.toDateString()) return "Today";
  const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1);
  return day.toDateString() === tomorrow.toDateString() ? "Tomorrow" : dayLabel(day.toISOString());
}

/** `tasks`, first to start first, split where the day changes. */
export function byDay<T extends Pick<Task, "waits" | "not_before">>(tasks: T[], now: number): { day: string; tasks: T[] }[] {
  const days = new Map<string, T[]>();
  for (const task of tasks) {
    const day = startDay(startsAt(task, now), now);
    days.set(day, [...(days.get(day) ?? []), task]);
  }
  return [...days].map(([day, tasks]) => ({ day, tasks }));
}
