import { call } from "../api";
import { ErrorBox, Loading, useLoad } from "../common";
import { at, useDraft } from "../fields";
import type { LiveMessage } from "../live";
import type {
  ConfigListOutput,
  Feed,
  FeedListOutput,
  Field,
  IndexerListOutput,
  ListedIndexer,
  ListedScript,
  RateLimit,
} from "../types";
import { INDEXER_STATE_WORDS, indexerOn, indexerState, shortTimeLabel, type IndexerState } from "../words";
import { ConfigKind, SettingValues } from "./SettingsBlocks";
import { Tooltip } from "../tooltip";

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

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
  const saved = configured.value.kinds[0]?.items ?? [];
  const items = [
    ...saved.map((item) => ({ id: item.id, item: item.item })),
    ...Object.values(draft.items).filter((d) => d.kind === "indexer"),
  ];
  const taken = new Set(items.flatMap(({ id, item }) => [id, at(item, "script")]));
  const offered = scripts.filter((script) => script.name && !taken.has(script.id));
  const listedOf = (id: string) => indexers.find((indexer) => indexer.id === id);
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  const on = saved.filter((item) => indexerOn(indexerState(listedOf(item.id), feedOf(item.id)))).length;
  const inForce = (id: string, item: unknown, field: Field) => {
    if (field.key !== "rate_limit") return undefined;
    const limit = listedOf(id)?.rate_limit ?? scripts.find((script) => script.id === at(item, "script"))?.rate_limit;
    return limit && rateLimitWords(limit);
  };
  return (
    <section>
      <div className="page-head">
        <h1>Indexers</h1>
        {saved.length > 0 && (
          <span className="count">
            {on} of {saved.length} on
          </span>
        )}
      </div>
      <ConfigKind
        kind="indexer"
        state={(id) => <StateWords listed={listedOf(id)} feed={feedOf(id)} />}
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

/** A named script as a new Indexer: its address, and each Access name's Secret to fill in. */
function newIndexer(script: ListedScript): unknown {
  return {
    script: script.id,
    url: script.url,
    access: Object.fromEntries(script.access.map((name) => [name, ""])),
  };
}

function rateLimitWords(limit: RateLimit): string {
  const words = [`${limit.per_minute} per minute`, `burst ${limit.burst}`];
  if (limit.per_day != null) words.push(`${limit.per_day} per day`);
  return words.join(" · ");
}

const PILL: Record<IndexerState, string> = {
  off: "pill-off",
  sign_in_refused: "pill-trouble",
  paused: "pill-wait",
  failing: "pill-trouble",
  down: "pill-wait",
  signed_in: "pill-done",
  ready: "pill-done",
};

/** The state word, until when a pause lasts, and what is left of today's quota. */
function StateWords({ listed, feed }: { listed: ListedIndexer | undefined; feed: Feed | undefined }) {
  const state = indexerState(listed, feed);
  const why = state === "sign_in_refused" ? listed?.sign_in_refused : state === "failing" ? feed?.failing : state === "down" ? feed?.error : null;
  const pill = <span className={`pill ${PILL[state]}`}>{INDEXER_STATE_WORDS[state]}</span>;
  return (
    <>
      {why ? (
        <Tooltip text={why} focusable>
          {pill}
        </Tooltip>
      ) : (
        pill
      )}
      {state === "paused" && listed?.refused_until && <span>until {shortTimeLabel(listed.refused_until, Date.now())}</span>}
      {listed?.quota && (
        <span>
          {listed.quota.left} of {listed.quota.per_day} left today
        </span>
      )}
    </>
  );
}
