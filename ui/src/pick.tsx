// Search results to pick from, shared by adding and by matching a Want whose name was ambiguous.
import { Joined, KindTag, Poster, Year } from "./common";
import { lengthAgainst } from "./rematch";
import { Link } from "./router";
import type { Found, TitleMetadata } from "./types";
import { CURRENT_MATCH_LABEL, LENGTH_LABEL, REMOVED_LABEL, durationLabel, withoutYear } from "./words";

/**
 * `ownTitleId`: the unmatched Title being matched, whose own entry gets no mark. `matchedTitleId`: a matched
 * Title whose match changes; its own entry reads Current match and cannot be picked. `heldSeconds`: that
 * film's running time by its headers, shown beside each entry's listed one (#2226).
 */
export function Candidates(props: {
  found: Found[];
  onPick: (title: TitleMetadata) => void;
  ownTitleId?: string;
  matchedTitleId?: string;
  heldSeconds?: number;
}) {
  const { found, onPick, ownTitleId, matchedTitleId, heldSeconds } = props;
  return (
    <ul className="results">
      {found.map(({ title, known }) => {
        const current = known != null && known.title_id === matchedTitleId;
        // #2339: a film found through `tmdb` or `relay` lists no running time here.
        const listed = heldSeconds ? title.parts[0]?.running_minutes : undefined;
        return (
          <li key={`${title.kind}:${title.ids.tmdb_id ?? title.name}`} className="candidate">
            <button type="button" className="result" disabled={current} onClick={() => onPick(title)}>
              <Poster url={title.poster} small />
              <span className="result-words">
                <span>
                  <span className="card-name">{withoutYear(title.name, title.year)}</span>
                  {title.year != null && <span className="muted"> (<Year year={title.year} />)</span>} <KindTag kind={title.kind} />
                </span>
                {heldSeconds && listed ? <Lengths held={heldSeconds} listed={listed} /> : null}
                {title.original_name && <span className="muted">Originally “{title.original_name}”</span>}
                {title.overview && <span className="overview">{title.overview}</span>}
              </span>
            </button>
            {current ? (
              <span className="known">{CURRENT_MATCH_LABEL}</span>
            ) : (
              known &&
              known.title_id !== ownTitleId && (
                <span className="known">
                  {known.removed ? (
                    <Link to={`/titles/${known.title_id}`}>{REMOVED_LABEL}</Link>
                  ) : known.want_id ? (
                    <Link to={`/wants/${known.want_id}`}>Already wanted</Link>
                  ) : (
                    <Link to={`/titles/${known.title_id}`}>Already in the Library</Link>
                  )}
                </span>
              )
            )}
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
