// Choose's Trackers on one line: a spinner while one is asked, then a check or a cross.
import { AskedMark } from "./button";
import { Spinner } from "./common";
import { trackerLine } from "./tracker-answers";
import { TrackerName } from "./tracker-names";
import type { TitleListReleasesOutput } from "./types";

export function TrackerLine({ list }: { list: Pick<TitleListReleasesOutput, "asking" | "terms" | "unsearched"> }) {
  const trackers = trackerLine(list.asking, list.terms, list.unsearched);
  if (trackers.length === 0) return null;
  return (
    <ul className="tracker-line" aria-label="Trackers">
      {trackers.map(({ tracker, mark }) => (
        <li key={tracker}>
          {mark === "asking" ? <Spinner label="Searching" /> : <AskedMark asked={{ ok: mark === "answered" }} done="Answered" />}
          <TrackerName id={tracker} />
        </li>
      ))}
    </ul>
  );
}
