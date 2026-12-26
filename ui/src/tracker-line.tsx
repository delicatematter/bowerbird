// Choose's Trackers on one line: a spinner while one is asked, then a check or a cross. The mark's tip has the words.
import { AskedMark } from "./button";
import { Spinner } from "./common";
import { Help } from "./help";
import { trackerLine } from "./tracker-answers";
import { TrackerName } from "./tracker-names";
import type { TitleListReleasesOutput } from "./types";
import { ATTEMPT_OUTCOME_LABEL, cameTo } from "./words";

export function TrackerLine({ list }: { list: Pick<TitleListReleasesOutput, "asking" | "terms" | "unsearched"> }) {
  const trackers = trackerLine(list.asking, list.terms, list.unsearched);
  if (trackers.length === 0) return null;
  return (
    <ul className="tracker-line" aria-label="Trackers">
      {trackers.map(({ tracker, answer }) => (
        <li key={tracker}>
          <Help
            about=""
            text={answer ? cameTo(answer) : ATTEMPT_OUTCOME_LABEL.searching}
            head={answer ? <AskedMark asked={{ ok: !answer.failed }} done="Answered" /> : <Spinner label={ATTEMPT_OUTCOME_LABEL.searching} />}
          />
          <TrackerName id={tracker} />
        </li>
      ))}
    </ul>
  );
}
