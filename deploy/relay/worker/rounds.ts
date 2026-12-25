import type { Answers, Purge } from "./answers.ts";

export const RUN_MS = 60 * 60_000;
/** The purge limit's own minute. Also longer than an answer read from a row before it went can
 * be on its way to the edge, so a purge a round later catches that copy too. */
export const PURGE_MS = 60_000;
/** Where the Durable Object keeps when the next feed run is due, in Unix milliseconds. */
const NEXT_RUN = "next_run";

type Kv = { get(key: string): unknown; put(key: string, value: number): void };

/** One alarm: purges what earlier rounds left, then the feed run if it is due. Returns when the
 * next alarm is. Never throws: Cloudflare gives up on an alarm that keeps failing. */
export async function round(answers: Answers, kv: Kv, purge: Purge, run: () => Promise<void>, clock: () => number): Promise<number> {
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
  return answers.pending() ? Math.min(clock() + PURGE_MS, next) : next;
}
