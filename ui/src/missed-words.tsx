// The only place a miss reads as one line: the server serves its `lead` and facts with Trackers by id.
import { useNames } from "./tracker-names";
import type { Missed } from "./types";
import { closestWords, dotJoined, missedLead } from "./words";

/** The lead and the closest Release's quality. `leadSaid`: what stands beside it already says the lead. */
export function MissedWords({ missed, leadSaid = false }: { missed: Missed; leadSaid?: boolean }) {
  const lead = missedLead(missed, useNames().tracker);
  return dotJoined([!leadSaid && lead, missed.best && closestWords(missed.best)]);
}
