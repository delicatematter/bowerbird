// Which Trackers setup's Next tests. Kept apart from the page so node --test can import it.
import type { TrackerState } from "./words";

export type TrackerNow = { id: string; name: string; state: TrackerState; /** Read from a Prowlarr. */ prowlarr: boolean };

/**
 * Asks each Tracker that is not Working yet, one after another, and gives those that failed and why. A person's own are
 * all asked. Of a Prowlarr's, which may be dozens, one that works is enough. One turned off is left alone.
 */
export async function trackersFailing(trackers: TrackerNow[], test: (id: string) => Promise<string | undefined>): Promise<{ name: string; why: string }[]> {
  const on = trackers.filter(({ state }) => state !== "off");
  const failing: { name: string; why: string }[] = [];
  const ask = async ({ id, name, state }: TrackerNow) => {
    const why = state === "working" ? undefined : await test(id);
    if (why !== undefined) failing.push({ name, why });
    return why === undefined;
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
