// Credit for the metadata sources in use. TMDB's API terms ask for their attribution and a
// notice that TMDB does not endorse us (#330); TheTVDB's ask for a credit with a link (#1720);
// Radarr's metadata service publishes no terms for other apps, so it gets a plain credit (#363).
// Skyhook serves TheTVDB's data, so it is credited and named as TheTVDB. Through a relay, each
// source it passes through gets the credit the relay's `/about` names (#2133). Plain text, no
// logo: docs/architecture/ui.md says why.
import type { ReactNode } from "react";
import { call } from "./api";
import { useLoad } from "./common";
import type { MetadataSettings, RelayAboutOutput, SettingsGetOutput } from "./types";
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

type Which = "films" | "shows";

type Credit = { text: string; href?: string };

/** What the relay passes through for each, by its name there, and the credit while its `/about` does not answer. */
const RELAYED: Record<Which, { name: string; credit: Credit }> = {
  films: { name: "tmdb", credit: { text: NOTICE, href: TMDB } },
  shows: { name: "tvdb", credit: { text: "TheTVDB", href: TVDB } },
};

const relayedKinds = (sources: MetadataSettings): Which[] =>
  (["films", "shows"] as const).filter((which) => sources[which] === "relay");

function Link({ href, children }: { href: string; children: string }) {
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

/** A source by the one name Settings gives it, linked to whom the credit goes; the relay's credits are its notices. */
function Source({ sources, which }: { sources: MetadataSettings; which: Which }) {
  const source = sources[which];
  if (source === "relay") return <>{METADATA_SOURCE_LABEL.relay}</>;
  const href = source === "tmdb" ? TMDB : source === "radarr_metadata" ? RADARR : TVDB;
  return <Link href={href}>{METADATA_SOURCE_LABEL[source]}</Link>;
}

type Shown = (key: string, text: ReactNode) => ReactNode;

const credited = (credit: Credit) => (credit.href ? <Link href={credit.href}>{credit.text}</Link> : credit.text);

function RelayNotices({ sources, relayed, shown }: { sources: MetadataSettings; relayed: Which[]; shown: Shown }) {
  const loaded = useLoad("relay_about", () => call<RelayAboutOutput>("relay_about", {}), false);
  const about = loaded.status === "ready" ? loaded.value.upstreams : [];
  const credits = new Map<string, Credit>();
  if (usesTmdb(sources)) credits.set(NOTICE, { text: NOTICE });
  for (const which of relayed) {
    const upstream = about.find((listed) => listed.name === RELAYED[which].name);
    // The link comes from a remote server: only http(s) becomes an href.
    const href = upstream && /^https?:\/\//i.test(upstream.link) ? upstream.link : undefined;
    const credit = upstream ? { text: upstream.attribution, href } : RELAYED[which].credit;
    credits.set(credit.text, credit);
  }
  return <>{[...credits.values()].map((credit) => shown(credit.text, credited(credit)))}</>;
}

/** TMDB's notice when TMDB is asked, and each relayed source's credit, linked. */
function Notices({ sources, shown }: { sources: MetadataSettings; shown: Shown }) {
  const relayed = relayedKinds(sources);
  if (relayed.length > 0) return <RelayNotices sources={sources} relayed={relayed} shown={shown} />;
  return usesTmdb(sources) ? shown(NOTICE, NOTICE) : null;
}

/** Each source as a labeled value, and their notices: the Metadata subpage's credit. */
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
      <Notices
        sources={sources}
        shown={(key, text) => (
          <p key={key} className="muted">
            {text}
          </p>
        )}
      />
    </div>
  );
}

/** One quiet line under metadata results: each source as a labeled value, and their notices. */
export function MetadataLine() {
  const sources = useSources();
  if (!sources) return null;
  return (
    <p className="attribution-line muted">
      Films: <Source sources={sources} which="films" /> · Shows: <Source sources={sources} which="shows" />
      <Notices
        sources={sources}
        shown={(key, text) => (
          <span key={key} className="attribution-notice">
            {text}
          </span>
        )}
      />
    </p>
  );
}
