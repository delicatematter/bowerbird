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

/** A source by name, linked to whom the credit goes. */
function Source({ sources, which }: { sources: Sources; which: "films" | "shows" }) {
  if (sources[which] === "tmdb") return <Link href={TMDB}>TMDB</Link>;
  return which === "films" ? (
    <>
      <Link href={RADARR}>Radarr</Link> metadata
    </>
  ) : (
    <>
      <Link href={TVDB}>TheTVDB</Link> via <Link href={SONARR}>Sonarr</Link> Skyhook
    </>
  );
}

/** Each source as a labelled value, and TMDB's notice: the Metadata subpage's credit. */
export function MetadataNotice() {
  const sources = useSources();
  return (
    <div className="panel attribution">
      <dl className="fields">
        <dt>Films</dt>
        <dd>
          <Source sources={sources} which="films" />
        </dd>
        <dt>Shows</dt>
        <dd>
          <Source sources={sources} which="shows" />
        </dd>
      </dl>
      {usesTmdb(sources) && <p className="muted">{NOTICE}</p>}
    </div>
  );
}

/** One quiet line under metadata results: each source as a labelled value, and TMDB's notice. */
export function MetadataLine() {
  const sources = useSources();
  return (
    <p className="attribution-line muted">
      Films: <Source sources={sources} which="films" /> · Shows: <Source sources={sources} which="shows" />
      {usesTmdb(sources) && <span className="attribution-notice">{NOTICE}</span>}
    </p>
  );
}
