// Which Trackers setup's Next tests. Kept apart from the page so node --test can import it.
import type { TrackerState } from "./words";

export type TrackerNow = { id: string; state: TrackerState; /** Read from a Prowlarr. */ prowlarr: boolean };

/**
 * Asks each Tracker that is not Connected yet, one after another, and gives those that failed. A person's own are
 * all asked. Of a Prowlarr's, which may be dozens, one that works is enough. One turned off is left alone.
 */
export async function trackersFailing(trackers: TrackerNow[], works: (id: string) => Promise<boolean>): Promise<string[]> {
  const on = trackers.filter(({ state }) => state !== "off");
  const failing: string[] = [];
  const ask = async ({ id, state }: TrackerNow) => {
    const ok = state === "working" || (await works(id));
    if (!ok) failing.push(id);
    return ok;
  };
  for (const own of on.filter(({ prowlarr }) => !prowlarr)) await ask(own);
  const theirs = on.filter(({ prowlarr }) => prowlarr).sort((a, b) => Number(b.state === "working") - Number(a.state === "working"));
  const before = failing.length;
  for (const one of theirs) {
    if (await ask(one)) {
      failing.length = before;
      break;
    }
  }
  return failing;
}
