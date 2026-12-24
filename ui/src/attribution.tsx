// Credit for the metadata sources in use. TMDB's API terms ask for their attribution and a
// notice that TMDB does not endorse us; TheTVDB's ask for a credit with a link.
// Through a relay, each source it passes through gets the credit the relay's `/about` names.
// In Settings each has its source's own logo file, unaltered: docs/architecture/ui.md.
import type { ReactNode } from "react";
import { call } from "./api";
import { useLoad } from "./common";
import { PlainRow } from "./fields";
import type { LiveMessage } from "./live";
import { SettingsGroup } from "./page-head";
import type { MetadataSourceName, RelayAboutOutput, SystemInfoOutput } from "./types";
import { METADATA_SOURCE_LABEL, RELAYED, type SourceKind, sourceWords, upstreamOf } from "./words";

const NOTICE = "This product uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.";

const TVDB_CREDIT = "Metadata provided by TheTVDB.";

const HOME: Partial<Record<MetadataSourceName, string>> = {
  tmdb: "https://www.themoviedb.org/",
  tvdb: "https://thetvdb.com/",
};

const LOGO: Partial<Record<MetadataSourceName, string>> = {
  tmdb: "/tmdb-logo.svg",
  tvdb: "/tvdb-logo.png",
};

type Sources = Record<SourceKind, MetadataSourceName>;

/** The kinds a page shows. */
type Shows = Partial<Sources>;

// A save of `metadata` or of `tvdb.api_key` changes which source is asked.
const saved = (change: LiveMessage) => change.kind === "event" && change.event.name === "settings_saved";

/** The source each kind is asked now, as the server routes it: no credit is better than a wrong one. */
function useSources(): Sources | undefined {
  const loaded = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), saved);
  if (loaded.status !== "ready") return undefined;
  return { films: loaded.value.films_source, shows: loaded.value.shows_source };
}

const usesTmdb = (sources: Shows) => sources.films === "tmdb" || sources.shows === "tmdb";

type Credit = { source: MetadataSourceName; text: string; href?: string };

const relayedKinds = (sources: Shows): SourceKind[] =>
  (["films", "shows"] as const).filter((kind) => sources[kind] === "relay");

function Link({ href, children }: { href: string; children: string }) {
  return (
    <a href={href} className="tone-info" target="_blank" rel="noreferrer">
      {children}
    </a>
  );
}

function Named({ source }: { source: MetadataSourceName }) {
  const href = HOME[source];
  return href ? <Link href={href}>{METADATA_SOURCE_LABEL[source]}</Link> : <>{METADATA_SOURCE_LABEL[source]}</>;
}

/** A source as `sourceWords` names it, the one whose data it is linked; the relay's credits are its notices. */
function Source({ source, kind }: { source: MetadataSourceName; kind: SourceKind }) {
  if (source === "relay") return <>{sourceWords(source, kind)}</>;
  const upstream = upstreamOf(source, kind);
  if (!upstream) return <Named source={source} />;
  return (
    <>
      {METADATA_SOURCE_LABEL[source]} (<Named source={upstream} />)
    </>
  );
}

type Shown = (key: string, text: ReactNode, source: MetadataSourceName) => ReactNode;

const credited = (credit: Credit) => (credit.href ? <Link href={credit.href}>{credit.text}</Link> : credit.text);

/** A source's own credit: asked directly, or relayed while the relay's `/about` does not answer. */
function fallback(upstream: MetadataSourceName): Credit {
  if (upstream === "tmdb") return { source: upstream, text: NOTICE, href: HOME.tmdb };
  if (upstream === "tvdb") return { source: upstream, text: TVDB_CREDIT, href: HOME.tvdb };
  return { source: upstream, text: METADATA_SOURCE_LABEL[upstream], href: HOME[upstream] };
}

function RelayNotices({ sources, relayed, shown }: { sources: Shows; relayed: SourceKind[]; shown: Shown }) {
  const loaded = useLoad("relay_about", () => call<RelayAboutOutput>("relay_about", {}), false);
  const about = loaded.status === "ready" ? loaded.value.upstreams : [];
  const credits = new Map<string, Credit>();
  if (usesTmdb(sources)) credits.set(NOTICE, { source: "tmdb", text: NOTICE });
  for (const kind of relayed) {
    const name = RELAYED[kind];
    const upstream = about.find((listed) => listed.name === name);
    // The link comes from a remote server: only http(s) becomes an href.
    const href = upstream && /^https?:\/\//i.test(upstream.link) ? upstream.link : undefined;
    const credit = upstream ? { source: name, text: upstream.attribution, href } : fallback(name);
    credits.set(credit.text, credit);
  }
  return <>{[...credits.values()].map((credit) => shown(credit.text, credited(credit), credit.source))}</>;
}

/** TMDB's notice when TMDB is asked, and each relayed source's credit, linked. */
function Notices({ sources, shown }: { sources: Shows; shown: Shown }) {
  const relayed = relayedKinds(sources);
  if (relayed.length > 0) return <RelayNotices sources={sources} relayed={relayed} shown={shown} />;
  return usesTmdb(sources) ? shown(NOTICE, NOTICE, "tmdb") : null;
}

/** Which source each kind is asked now, as rows. */
export function MetadataInUse() {
  const sources = useSources();
  if (!sources) return null;
  return (
    <SettingsGroup title="Sources">
      <PlainRow name="Films">{sourceWords(sources.films, "films")}</PlainRow>
      <PlainRow name="Shows">{sourceWords(sources.shows, "shows")}</PlainRow>
    </SettingsGroup>
  );
}

/** The Metadata subpage's last lines: a logo and a linked credit per source whose data is served. */
export function MetadataCredits() {
  const sources = useSources();
  if (!sources) return null;
  const line: Shown = (key, text, source) => (
    <p key={key} className="credit type-small muted">
      {LOGO[source] && <img src={LOGO[source]} alt={METADATA_SOURCE_LABEL[source]} />}
      <span>{text}</span>
    </p>
  );
  const relayed = relayedKinds(sources);
  // Through a relay for one kind only, TMDB's notice is among the relay's and TheTVDB's credit is not.
  const direct = relayed.length > 0 ? (["tvdb"] as const).filter((source) => sources.shows === source) : [...new Set([sources.films, sources.shows])];
  return (
    <>
      {relayed.length > 0 && <RelayNotices sources={sources} relayed={relayed} shown={line} />}
      {direct.map(fallback).map((credit) => line(credit.text, credited(credit), credit.source))}
    </>
  );
}

/** The last thing on a page that shows Titles, and under metadata results: each source, and its notice. `kind`: the one a Title's page shows. */
export function MetadataLine({ kind }: { kind?: SourceKind }) {
  const all = useSources();
  if (!all) return null;
  const sources: Shows = kind ? { [kind]: all[kind] } : all;
  return (
    <p className="attribution-line muted">
      <span className="attribution-notice">
        {sources.films && (
          <>
            Films: <Source source={sources.films} kind="films" />
          </>
        )}
        {sources.films && sources.shows && " · "}
        {sources.shows && (
          <>
            Shows: <Source source={sources.shows} kind="shows" />
          </>
        )}
      </span>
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
