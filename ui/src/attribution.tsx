// Credit for the metadata sources in use. TMDB's API terms ask for their attribution and a
// notice that TMDB does not endorse us (#330); TheTVDB's ask for a credit with a link (#1720);
// Radarr's metadata service publishes no terms for other apps, so it gets a plain credit (#363).
// Skyhook serves TheTVDB's data, so it is credited and named as TheTVDB. Plain text, no logo:
// docs/architecture/ui.md says why.
import { call } from "./api";
import { useLoad } from "./common";
import type { MetadataSettings, SettingsGetOutput } from "./types";
import { METADATA_SOURCE_LABEL } from "./words";

const TMDB = "https://www.themoviedb.org/";
const TVDB = "https://thetvdb.com/";
const RADARR = "https://radarr.video/";
const NOTICE = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

/** `metadata.films` and `metadata.shows` once the settings are read: no credit is better than a wrong one. */
function useSources(): MetadataSettings | undefined {
  const loaded = useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), false);
  if (loaded.status !== "ready") return undefined;
  return (loaded.value.values as { metadata: MetadataSettings }).metadata;
}

const usesTmdb = (sources: MetadataSettings) => sources.films === "tmdb" || sources.shows === "tmdb";

function Link({ href, children }: { href: string; children: string }) {
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

/** A source by the one name Settings gives it, linked to whom the credit goes. */
function Source({ sources, which }: { sources: MetadataSettings; which: "films" | "shows" }) {
  const source = sources[which];
  const href = source === "tmdb" ? TMDB : source === "radarr_metadata" ? RADARR : TVDB;
  return <Link href={href}>{METADATA_SOURCE_LABEL[source]}</Link>;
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
