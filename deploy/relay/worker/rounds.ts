import type { Answers, Purge } from "./answers.ts";

export const RUN_MS = 60 * 60_000;
/** A run's longest. Cloudflare ends an alarm after 15 minutes. */
export const RUN_LIMIT_MS = 12 * 60_000;
/** The purge limit's own minute. Also longer than an answer read from a row before it went can
 * be on its way to the edge, so a purge a round later catches that copy too. */
export const PURGE_MS = 60_000;
/** Where the Durable Object keeps when the next feed run is due, in Unix milliseconds. */
const NEXT_RUN = "next_run";

type Kv = { get(key: string): unknown; put(key: string, value: number): void };

/** One alarm: purges what earlier rounds left, then the feed run if it is due. The next alarm is
 * set before any of it, so a round Cloudflare cuts short is not the last one. */
export async function round(answers: Answers, kv: Kv, purge: Purge, run: () => Promise<void>, setAlarm: (at: number) => Promise<void>, clock: () => number): Promise<void> {
  await setAlarm(clock() + RUN_MS);
  try {
    await answers.purge(purge);
  } catch (error) {
    console.error("purging the edge", error);
  }
  if (clock() >= Number(kv.get(NEXT_RUN) ?? 0)) {
    kv.put(NEXT_RUN, clock() + RUN_MS);
    try {
      await run();
    } catch (error) {
      console.error("the feed run", error);
    }
  }
  const next = Number(kv.get(NEXT_RUN));
  await setAlarm(answers.pending() ? Math.min(clock() + PURGE_MS, next) : next);
}
