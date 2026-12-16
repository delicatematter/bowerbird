// Search results to pick from, shared by adding and by matching a Want whose name was ambiguous.
import { KindTag, Poster, Year } from "./common";
import { Link } from "./router";
import type { Found, TitleMetadata } from "./types";
import { REMOVED_LABEL, withoutYear } from "./words";

export function Candidates(props: { found: Found[]; onPick: (title: TitleMetadata) => void; ownTitleId?: string }) {
  const { found, onPick, ownTitleId } = props;
  return (
    <ul className="results">
      {found.map(({ title, known }) => (
        <li key={`${title.kind}:${title.ids.tmdb_id ?? title.name}`} className="candidate">
          <button type="button" className="result" onClick={() => onPick(title)}>
            <Poster url={title.poster} small />
            <span className="result-words">
              <span>
                <span className="card-name">{withoutYear(title.name, title.year)}</span>
                {title.year != null && <span className="muted"> (<Year year={title.year} />)</span>} <KindTag kind={title.kind} />
              </span>
              {title.original_name && <span className="muted">Originally “{title.original_name}”</span>}
              {title.overview && <span className="overview">{title.overview}</span>}
            </span>
          </button>
          {known && known.title_id !== ownTitleId && (
            <span className="known">
              {known.removed ? (
                <Link to={`/titles/${known.title_id}`}>{REMOVED_LABEL}</Link>
              ) : known.want_id ? (
                <Link to={`/wants/${known.want_id}`}>Already wanted</Link>
              ) : (
                <Link to={`/titles/${known.title_id}`}>Already in the library</Link>
              )}
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}
