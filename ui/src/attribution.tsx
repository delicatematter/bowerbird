// Credit for the metadata sources in use. TMDB's API terms ask for their attribution and a
// notice that TMDB does not endorse us (#330); TheTVDB's ask for a credit with a link (#1720);
// Skyhook and Radarr's metadata service publish no terms for other apps, so they get a plain
// credit (#363). Plain text, no logo: docs/architecture/ui.md says why.
import { call } from "./api";
import { useLoad } from "./common";
import type { MetadataSettings, SettingsGetOutput, TvdbSettings } from "./types";

const TMDB = "https://www.themoviedb.org/";
const TVDB = "https://thetvdb.com/";
const SONARR = "https://sonarr.tv/";
const RADARR = "https://radarr.video/";
const NOTICE = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

/** `metadata.films` and `metadata.shows`, and whether `tvdb.api_key` is set, once the settings are read: no credit is better than a wrong one. */
type Sources = MetadataSettings & { tvdbKeyed: boolean };

function useSources(): Sources | undefined {
  const loaded = useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), false);
  if (loaded.status !== "ready") return undefined;
  const { metadata, tvdb } = loaded.value.values as { metadata: MetadataSettings; tvdb?: TvdbSettings };
  return { ...metadata, tvdbKeyed: tvdb?.api_key != null };
}

const usesTmdb = (sources: MetadataSettings) => sources.films === "tmdb" || sources.shows === "tmdb";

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
  if (which === "films")
    return (
      <>
        <Link href={RADARR}>Radarr</Link> metadata
      </>
    );
  if (sources.tvdbKeyed) return <Link href={TVDB}>TheTVDB</Link>;
  return (
    <>
      <Link href={TVDB}>TheTVDB</Link> through <Link href={SONARR}>Sonarr</Link> Skyhook
    </>
  );
}

/** Each source as a labeled value, and TMDB's notice: the Metadata subpage's credit. */
export function MetadataNotice() {
  const sources = useSources();
  if (!sources) return null;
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

/** One quiet line under metadata results: each source as a labeled value, and TMDB's notice. */
export function MetadataLine() {
  const sources = useSources();
  if (!sources) return null;
  return (
    <p className="attribution-line muted">
      Films: <Source sources={sources} which="films" /> · Shows: <Source sources={sources} which="shows" />
      {usesTmdb(sources) && <span className="attribution-notice">{NOTICE}</span>}
    </p>
  );
}
