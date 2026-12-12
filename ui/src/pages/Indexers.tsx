import { call } from "../api";
import { ErrorBox, Loading, useLoad } from "../common";
import type { LiveMessage } from "../live";
import type { ConfigListOutput, Feed, FeedListOutput, IndexerListOutput, ListedScript } from "../types";
import { INDEXER_STATE_WORDS, type IndexerState } from "../words";
import { ConfigKind, SettingValues, type Seed } from "./SettingsBlocks";

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/** Each Indexer with its state, each named script not yet used offered as a new one, then the scripts and settings. */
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
      (change.kind === "event" && ["indexer_failing", "config_applied"].includes(change.event.name)),
  );
  if (listed.status === "loading" || configured.status === "loading") return <Loading />;
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  const items = configured.value.kinds[0]?.items ?? [];
  const used = new Set(items.map((item) => (item.item as { script?: string } | null)?.script));
  const ids = new Set(items.map((item) => item.id));
  const seeds = listed.value.scripts
    .filter((script) => script.name && !used.has(script.id) && !ids.has(script.id))
    .map(seed);
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  return (
    <section>
      <div className="page-head">
        <h1>Indexers</h1>
      </div>
      <ConfigKind kind="indexer" seeds={seeds} state={(id) => <StatePill feed={feedOf(id)} />} />
      <ConfigKind kind="indexer_script" />
      <SettingValues page="indexers" />
    </section>
  );
}

/** A named script as a new Indexer: its address, and each Access name as a file to fill in. */
function seed(script: ListedScript): Seed {
  return {
    id: script.id,
    label: script.name ?? script.id,
    item: {
      protocol: "script",
      script: script.id,
      url: script.url,
      access: Object.fromEntries(script.access.map((name) => [name, { file: "" }])),
    },
  };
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
