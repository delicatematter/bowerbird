// The only place a miss reads as one line: the server serves its `lead` and facts with Trackers by id.
import { Fragment, type ReactNode } from "react";
import { AskedTerms, TrackerNames, useNames } from "./tracker-names";
import type { Missed } from "./types";
import { closestWords, missedLead } from "./words";

/**
 * The lead, what each Tracker was asked when nothing came back, the closest Release's quality and the Trackers not
 * searched. `leadSaid`: a word beside it already says the lead.
 */
export function MissedWords({ missed, leadSaid = false }: { missed: Missed; leadSaid?: boolean }) {
  const lead = missedLead(missed, useNames().tracker);
  const pieces: ReactNode[] = leadSaid ? [] : [lead];
  if (asked(missed)) {
    pieces.push(
      <>
        {pieces.length > 0 ? "asked " : "Asked "}
        <AskedTerms terms={missed.terms} />
      </>,
    );
  }
  if (missed.best) pieces.push(closestWords(missed.best));
  if (notSearched(missed)) {
    pieces.push(
      <>
        {pieces.length > 0 ? "not searched: " : "Not searched: "}
        <TrackerNames ids={missed.unsearched} />
      </>,
    );
  }
  return pieces.map((piece, index) => (
    <Fragment key={index}>
      {index > 0 && " · "}
      {piece}
    </Fragment>
  ));
}

/** Whether a miss that saw no Release says more than its lead. */
export const missedMore = (missed: Missed) => asked(missed) || notSearched(missed);

const asked = (missed: Missed) => missed.releases === 0 && missed.terms.length > 0;

// Where none answered, the lead names them.
const notSearched = (missed: Missed) => missed.unsearched.length > 0 && (missed.releases > 0 || missed.asked > 0);
