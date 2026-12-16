// The only place a miss reads as one line: the server serves its `lead` and facts with Trackers by id.
import { AskedTerms, TrackerNames, useNames } from "./tracker-names";
import type { Missed } from "./types";
import { closestWords, missedLead } from "./words";

/** The lead, what each Tracker was asked when nothing came back, the closest Release's quality and the Trackers not searched. */
export function MissedWords({ missed }: { missed: Missed }) {
  const lead = missedLead(missed, useNames().tracker);
  return (
    <>
      {lead}
      {missed.releases === 0 && missed.terms.length > 0 && (
        <>
          {" · asked "}
          <AskedTerms terms={missed.terms} />
        </>
      )}
      {missed.best && ` · ${closestWords(missed.best)}`}
      {/* Where none answered, the lead names them. */}
      {missed.unsearched.length > 0 && (missed.releases > 0 || missed.asked > 0) && (
        <>
          {" · not searched: "}
          <TrackerNames ids={missed.unsearched} />
        </>
      )}
    </>
  );
}
