// Credit for the metadata sources in use. TMDB's API terms ask for their attribution and a
// notice that TMDB does not endorse us (#330); Skyhook and Radarr's metadata service publish
// no terms for other apps, so they get a plain credit (#363). Plain text, no logo:
// docs/architecture/ui.md says why.
import { call } from "./api";
import { useLoad } from "./common";
import type { SettingsEffectiveOutput } from "./types";

const TMDB = "https://www.themoviedb.org/";
const TVDB = "https://thetvdb.com/";
const SONARR = "https://sonarr.tv/";
const RADARR = "https://radarr.video/";
const NOTICE = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

type Sources = { films: "tmdb" | "radarr_metadata"; shows: "tmdb" | "skyhook" };

/** `metadata.films` and `metadata.shows`; TMDB for both until the settings are read. */
export function useSources(): Sources {
  const loaded = useLoad("settings_effective", () => call<SettingsEffectiveOutput>("settings_effective", {}), false);
  const metadata = loaded.status === "ready" ? (loaded.value.settings.metadata as Partial<Sources> | undefined) : undefined;
  return { films: metadata?.films ?? "tmdb", shows: metadata?.shows ?? "tmdb" };
}

const usesTmdb = (sources: Sources) => sources.films === "tmdb" || sources.shows === "tmdb";

function Link({ href, children }: { href: string; children: string }) {
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

function Credits({ sources }: { sources: Sources }) {
  const tmdb = usesTmdb(sources);
  return (
    <>
      {tmdb && (
        <>
          {sources.films === "tmdb" && sources.shows === "tmdb" ? "Film and show" : sources.films === "tmdb" ? "Film" : "Show"}{" "}
          data from <Link href={TMDB}>The Movie Database (TMDB)</Link>.{" "}
        </>
      )}
      {sources.shows === "skyhook" && (
        <>
          Show data from <Link href={TVDB}>TheTVDB</Link> by way of <Link href={SONARR}>Sonarr</Link>'s Skyhook.{" "}
        </>
      )}
      {sources.films === "radarr_metadata" && (
        <>
          Film data by way of <Link href={RADARR}>Radarr</Link>'s metadata service.{" "}
        </>
      )}
    </>
  );
}

/** The full credit, for the Metadata subpage of Settings. */
export function MetadataNotice() {
  const sources = useSources();
  return (
    <div className="panel attribution">
      <p>
        Names, episodes, posters and Tags: <Credits sources={sources} />
      </p>
      <p className="muted">
        Films from {sources.films === "tmdb" ? "TMDB" : "Radarr's metadata service"} (<code>metadata.films</code>), shows from{" "}
        {sources.shows === "tmdb" ? "TMDB" : "Skyhook"} (<code>metadata.shows</code>).
      </p>
      {usesTmdb(sources) && <p className="muted">{NOTICE}</p>}
    </div>
  );
}

/** One quiet line under metadata results: each source as a labelled value, and TMDB's notice. */
export function MetadataLine() {
  const sources = useSources();
  const source = (which: "films" | "shows") =>
    sources[which] === "tmdb" ? (
      <Link href={TMDB}>TMDB</Link>
    ) : which === "films" ? (
      <>
        <Link href={RADARR}>Radarr</Link> metadata
      </>
    ) : (
      <>
        <Link href={TVDB}>TheTVDB</Link> via <Link href={SONARR}>Sonarr</Link> Skyhook
      </>
    );
  return (
    <p className="attribution-line muted">
      Films: {source("films")} · Shows: {source("shows")}
      {usesTmdb(sources) && <span className="attribution-notice">{NOTICE}</span>}
    </p>
  );
}
