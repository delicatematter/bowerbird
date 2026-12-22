// Search results to pick from, shared by adding and by matching.
import { ButtonSecondary } from "./button";
import { Joined, TitleResult } from "./common";
import { lengthAgainst } from "./rematch";
import { Link } from "./router";
import type { Found, TitleMetadata } from "./types";
import { LENGTH_LABEL, MATCH_LABEL, REMOVED_LABEL, durationLabel } from "./words";

/** `heldSeconds`: the held film's running time by its headers, shown beside each entry's listed one (#2226). */
export function Candidates(props: {
  found: Found[];
  onPick: (title: TitleMetadata) => void;
  heldSeconds?: number;
}) {
  const { found, onPick, heldSeconds } = props;
  return (
    <ul className="results">
      {found.map(({ title, known }) => {
        const listed = heldSeconds ? title.parts[0]?.running_minutes : undefined;
        return (
          <li key={`${title.kind}:${title.ids.tmdb_id ?? title.name}`} className="candidate">
            <span className="result">
              <TitleResult title={title}>{heldSeconds && listed ? <Lengths held={heldSeconds} listed={listed} /> : null}</TitleResult>
            </span>
            {known && (
                <span className="known">
                  <Link to={`/titles/${known.title_id}`}>{known.removed ? REMOVED_LABEL : known.want_id ? "Already wanted" : "Already in the Library"}</Link>
                </span>
            )}
            <ButtonSecondary onClick={() => onPick(title)}>{MATCH_LABEL}</ButtonSecondary>
          </li>
        );
      })}
    </ul>
  );
}

function Lengths({ held, listed }: { held: number; listed: number }) {
  const length = lengthAgainst(held, listed);
  return (
    <span>
      <Joined
        parts={[
          <span className="figure">{durationLabel(listed * 60)}</span>,
          <>
            File <span className="figure">{durationLabel(held)}</span>
          </>,
        ]}
      />
      {length && (
        <>
          {" "}
          <span className="pill">{LENGTH_LABEL[length]}</span>
        </>
      )}
    </span>
  );
}
