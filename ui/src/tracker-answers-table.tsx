// The one place that says what a search came to at each Tracker (docs/components.md, Tracker answers).
import { AskedMark } from "./button";
import { TableRow } from "./table-row";
import { trackerAnswers } from "./tracker-answers";
import { TrackerName } from "./tracker-names";
import type { SearchTerms } from "./types";
import { SEARCH_FAILURE_WORDS, countOf } from "./words";

const cameTo = ({ failed, releases }: Pick<SearchTerms, "failed" | "releases">) => (failed ? SEARCH_FAILURE_WORDS[failed] : countOf(releases, "Release"));

/** A row per Tracker: a check and its Releases, or a cross and why it failed; then what it was asked. */
export function TrackerAnswers({ terms, unsearched }: { terms: SearchTerms[]; unsearched?: string[] }) {
  const answers = trackerAnswers(terms, unsearched);
  if (answers.length === 0) return null;
  return (
    <table className="tracker-answers">
      <tbody>
        {answers.map((answer) => (
          <TableRow key={answer.tracker} rowStyle="plain">
            <th scope="row">
              <TrackerName id={answer.tracker} />
            </th>
            <td>
              <span className="tracker-answer">
                <AskedMark asked={{ ok: !answer.failed }} done="Answered" />
                <span className={answer.failed ? "tone-error" : undefined}>{cameTo(answer)}</span>
              </span>
            </td>
            <td className="tone-info">
              {answer.searches
                .filter((one) => one.terms !== null)
                .map((one, index, all) => (
                  <span key={index} className="tracker-search">
                    <code>{one.terms}</code>
                    {answer.searches.length > 1 && ` · ${cameTo(one)}`}
                    {index < all.length - 1 && ","}
                  </span>
                ))}
            </td>
          </TableRow>
        ))}
      </tbody>
    </table>
  );
}
