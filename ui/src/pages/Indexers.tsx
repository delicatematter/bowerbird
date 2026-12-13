import { call } from "../api";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { useDraft } from "../fields";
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
  SignInHold,
} from "../types";
import {
  HOLD_WHY_WORDS,
  INDEXER_STATE_WORDS,
  indexerOn,
  indexerState,
  SCRIPT_ORIGIN_WORDS,
  scriptSavedWords,
  shortTimeLabel,
  type IndexerState,
} from "../words";
import { ConfigKind, SettingValues } from "./SettingsBlocks";
import { Tooltip } from "../tooltip";
import { at } from "../tree";

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";
const indexerChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "sign_in_hold_cleared"].includes(change.event.name);

/** Each Indexer in Config with its state, then the named scripts no Indexer uses yet, then the scripts and settings. */
export function Indexers() {
  const listed = useLoad("indexer_list", () => call<IndexerListOutput>("indexer_list"), indexerChanged);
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
      <ConfigKind
        kind="indexer"
        page
        count={
          saved.length > 0 && (
            <span className="count">
              {on} of {saved.length} on
            </span>
          )
        }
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
                {script.origin !== "builtin" && <Origin script={script} />}
                <button type="button" aria-label={`Add ${script.name}`} onClick={() => draft.setItem("indexer", script.id, newIndexer(script), undefined)}>
                  Add
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      <ConfigKind
        kind="indexer_script"
        state={(id) => {
          // Undefined for a file Config refused, so ConfigItem still shows it ignored.
          const script = scripts.find((s) => s.id === id && s.origin !== "builtin");
          return script && <Saved script={script} />;
        }}
      />
      <SettingValues page="indexers" />
    </section>
  );
}

function Origin({ script }: { script: ListedScript }) {
  return <span className="pill pill-done">{SCRIPT_ORIGIN_WORDS[script.origin]}</span>;
}

/** A Config script's origin, and who saved it when. */
function Saved({ script }: { script: ListedScript }) {
  const saved = scriptSavedWords(script, Date.now());
  return (
    <>
      <Origin script={script} />
      {saved && <span>{saved}</span>}
    </>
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
  sign_in_held: "pill-trouble",
  paused: "pill-wait",
  failing: "pill-trouble",
  down: "pill-wait",
  signed_in: "pill-done",
  ready: "pill-done",
};

/** The state word, why and since when a sign-in is held, until when a pause lasts, and today's quota. */
function StateWords({ listed, feed }: { listed: ListedIndexer | undefined; feed: Feed | undefined }) {
  const state = indexerState(listed, feed);
  const why = state === "sign_in_held" ? listed?.sign_in_hold?.message : state === "failing" ? feed?.failing : state === "down" ? feed?.error : null;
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
      {state === "sign_in_held" && listed?.sign_in_hold && <Held id={listed.id} hold={listed.sign_in_hold} />}
      {state === "paused" && listed?.refused_until && <span>until {shortTimeLabel(listed.refused_until, Date.now())}</span>}
      {listed?.quota && (
        <span>
          {listed.quota.used} used{listed.quota.reserved > 0 && `, ${listed.quota.reserved} reserved`}, {listed.quota.left} of {listed.quota.per_day} left today
        </span>
      )}
    </>
  );
}

/** Clearing a Sign-in hold: the next poll or search signs in once. */
function Held({ id, hold }: { id: string; hold: SignInHold }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <>
      <span>
        {HOLD_WHY_WORDS[hold.why]} since {shortTimeLabel(hold.since, Date.now())}
      </span>
      {confirm.asking ? (
        <Confirm as="span" back="Keep held" busy={action.pending} onBack={confirm.back}>
          Clear hold?{" "}
          <button
            type="button"
            className="danger"
            disabled={action.pending}
            onClick={() => action.run(() => call("sign_in_hold_clear", { indexer_id: id }), confirm.done)}
          >
            Clear hold
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" aria-label={`Clear ${id}'s hold`} onClick={() => confirm.ask(true)}>
          Clear hold…
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
