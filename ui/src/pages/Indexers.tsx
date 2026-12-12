import { call } from "../api";
import { ErrorBox, Loading, useLoad } from "../common";
import { at, useDraft } from "../fields";
import type { LiveMessage } from "../live";
import type { ConfigListOutput, Feed, FeedListOutput, Field, IndexerListOutput, ListedScript, RateLimit } from "../types";
import { INDEXER_STATE_WORDS, type IndexerState } from "../words";
import { ConfigKind, SettingValues } from "./SettingsBlocks";

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/** Keys only one protocol reads. */
const ONLY: Record<string, string[]> = { torznab: ["script", "access"], script: ["api_key", "categories"] };

/** Each Indexer in Config with its state, then the named scripts no Indexer uses yet, then the scripts and settings. */
export function Indexers() {
  const listed = useLoad("indexer_list", () => call<IndexerListOutput>("indexer_list"), configApplied);
  const configured = useLoad(
    "config_list:indexer",
    () => call<ConfigListOutput>("config_list", { kind: "indexer" }),
    configApplied,
  );
  const feeds = useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "feed") ||
      (change.kind === "event" && change.event.name === "config_applied"),
  );
  const draft = useDraft();
  if (listed.status === "loading" || configured.status === "loading") return <Loading />;
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  const { indexers, scripts } = listed.value;
  const items = [
    ...(configured.value.kinds[0]?.items ?? []).map((item) => ({ id: item.id, item: item.item })),
    ...Object.values(draft.items).filter((d) => d.kind === "indexer"),
  ];
  const taken = new Set(items.flatMap(({ id, item }) => [id, at(item, "script")]));
  const offered = scripts.filter((script) => script.name && !taken.has(script.id));
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  const protocolOf = (item: unknown) => (at(item, "protocol") as string | undefined) ?? "torznab";
  const inForce = (id: string, item: unknown, field: Field) => {
    if (field.key !== "rate_limit") return undefined;
    const limit =
      indexers.find((indexer) => indexer.id === id)?.rate_limit ??
      scripts.find((script) => script.id === at(item, "script"))?.rate_limit;
    return limit && rateLimitWords(limit);
  };
  return (
    <section>
      <div className="page-head">
        <h1>Indexers</h1>
      </div>
      <ConfigKind
        kind="indexer"
        state={(id) => <StatePill feed={feedOf(id)} />}
        shows={(item, field) => !ONLY[protocolOf(item)]?.includes(field.key)}
        inForce={inForce}
      />
      {offered.length > 0 && (
        <>
          <h2 className="section-title">Trackers</h2>
          <ul className="toolbar trackers">
            {offered.map((script) => (
              <li key={script.id}>
                {script.name}
                <button type="button" aria-label={`Add ${script.name}`} onClick={() => draft.setItem("indexer", script.id, newIndexer(script), undefined)}>
                  Add
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      <ConfigKind kind="indexer_script" />
      <SettingValues page="indexers" />
    </section>
  );
}

/** A named script as a new Indexer: its address, and each Access name as a file to fill in. */
function newIndexer(script: ListedScript): unknown {
  return {
    protocol: "script",
    script: script.id,
    url: script.url,
    access: Object.fromEntries(script.access.map((name) => [name, { file: "" }])),
  };
}

function rateLimitWords(limit: RateLimit): string {
  const words = [`${limit.per_minute} per minute`, `burst ${limit.burst}`];
  if (limit.per_day != null) words.push(`${limit.per_day} per day`);
  return words.join(" · ");
}

function stateOf(feed: Feed | undefined): IndexerState | undefined {
  if (feed?.failing) return "failing";
  if (!feed?.polled_at) return undefined;
  return feed.error ? "down" : "ready";
}

const PILL: Record<IndexerState, string> = { ready: "pill-done", down: "pill-wait", failing: "pill-trouble" };

function StatePill({ feed }: { feed: Feed | undefined }) {
  const state = stateOf(feed);
  if (state === undefined) return null;
  return (
    <span className={`pill ${PILL[state]}`} title={feed?.failing ?? feed?.error ?? undefined}>
      {INDEXER_STATE_WORDS[state]}
    </span>
  );
}
