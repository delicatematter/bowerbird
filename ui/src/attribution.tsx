// TMDB's API terms ask for their attribution and a notice that TMDB does not endorse us
// (#330). Plain text, no logo: docs/architecture/ui.md says why.

const TMDB = "https://www.themoviedb.org/";
const NOTICE = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

/** The full notice, for the Metadata subpage of Settings. */
export function TmdbNotice() {
  return (
    <div className="panel attribution">
      <p>
        Names, episodes, posters and the facts Tags are made from come from{" "}
        <a href={TMDB} target="_blank" rel="noreferrer">
          The Movie Database (TMDB)
        </a>
        .
      </p>
      <p className="muted">{NOTICE}</p>
    </div>
  );
}

/** One quiet line under metadata results. */
export function TmdbLine() {
  return (
    <p className="attribution-line muted">
      From{" "}
      <a href={TMDB} target="_blank" rel="noreferrer">
        TMDB
      </a>
      . {NOTICE}
    </p>
  );
}
