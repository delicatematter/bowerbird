// Settings > Trackers: rows only (#1218). A Tracker is added and edited on its own page (TrackerPage.tsx), and
// `ui/scripts/tracker-list.test.ts` fails on an input drawn here.
import { Th } from "../columns";
import type { ReactNode } from "react";
import { call } from "../api";
import { ListHead, PageHead } from "../page-head";
import { When, Empty, ErrorBox, ItemTrouble, Loading, SeedingWords, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { ButtonPrimary } from "../button";
import { Help } from "../help";
import type { LiveMessage } from "../live";
import { Link, navigate } from "../router";
import { at, withAt } from "../tree";
import { Named, namesOf, useAdapterList, useTrackerList, type Names } from "../tracker-names";
import type { ConfigListOutput, Feed, FeedListOutput, Item, ListedAdapter, ListedTracker } from "../types";
import {
  ADAPTER_ORIGIN_WORDS,
  holdWords,
  NOT_READ_LABEL,
  TRACKER_STATE_WORDS,
  pillClass,
  trackersOnWords,
  trackerState,
  itemTroubleWord,
  type TrackerState,
  type Tone,
  shownError,
} from "../words";
import { SavedCheckbox } from "../saved-checkbox";
import { saveSettings } from "../settings-save";
import { TableRow } from "../table-row";

export const TRACKERS = "/settings/trackers";
/** The add page's address. */
export const NEW_TRACKER = "new";

/** The Adapters headline on the Trackers page; the old Adapters list address lands here. */
export const ADAPTERS_LIST = "/settings/trackers#adapters";

export const trackerPage = (id?: string) => `${TRACKERS}/${encodeURIComponent(id ?? NEW_TRACKER)}`;

/** A Tracker item's `on`: absent is on. */
export const switchedOn = (item: unknown) => at(item, "on") !== false;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export const useConfigList = (kind: "tracker" | "adapter") =>
  useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
export const useFeeds = () =>
  useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) => (change.kind === "nudge" && change.nudge.name === "feed") || configApplied(change),
  );

/** Each Tracker in Config as a row. */
export function Trackers() {
  const listed = useTrackerList();
  const adapterList = useAdapterList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const head = (count?: ReactNode) => (
    <>
      <PageHead title="Trackers" summary={count} />
      <ListHead title="Trackers" add={<ButtonPrimary label="Add Tracker" onClick={() => navigate(trackerPage())}>Add</ButtonPrimary>} />
    </>
  );
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (adapterList.status === "failed") return <ErrorBox error={adapterList.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (listed.status !== "ready" || adapterList.status !== "ready" || configured.status !== "ready") {
    return (
      <section>
        {head()}
        <Loading />
      </section>
    );
  }
  const { trackers } = listed.value;
  const { adapters } = adapterList.value;
  const names = namesOf(listed.value, adapterList.value);
  const saved = configured.value.kinds[0]?.items ?? [];
  const listedOf = (id: string) => trackers.find((tracker) => tracker.id === id);
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  const states = saved.map((file) => {
    const on = switchedOn(file.item);
    return { on, state: trackerState(listedOf(file.id), feedOf(file.id), on, itemTroubleWord(file) !== null) };
  });
  return (
    <section>
      {head(
        saved.length > 0 && trackersOnWords(states),
      )}
      {saved.length === 0 ? (
        <Empty title="No Trackers" />
      ) : (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>State</th>
              <th>Adapter</th>
              <Th tip="column.seeding">Seeding</Th>
              <Th tip="column.feed">Feed</Th>
              <th>On</th>
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => (
              <TrackerRow key={file.id} file={file} listed={listedOf(file.id)} feed={feedOf(file.id)} adapters={adapters} names={names} />
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function TrackerRow(props: { file: Item; listed?: ListedTracker; feed?: Feed; adapters: ListedAdapter[]; names: Names }) {
  const { file, listed, feed, adapters, names } = props;
  const to = trackerPage(file.id);
  const adapterId = at(file.item, "adapter");
  const adapter = adapters.find((a) => a.id === adapterId);
  const feedOn = at(file.item, "check_new_releases") !== false;
  const trouble = itemTroubleWord(file) !== null;
  // Not running, its switch is faded: on in its file, but nothing to call (#2192).
  const runs = listed !== undefined && !trouble;
  return (
    <TableRow rowStyle="plain" data-item={`tracker/${file.id}`}>
      <td className="row-name">
        <Link to={to}>
          <Named id={file.id} name={names.tracker(file.id)} />
        </Link>
      </td>
      <td data-label="State">
        {/* Left out by Config, Invalid is its one state word (BEHAVIORS 9.31). */}
        {trouble ? <ItemTrouble file={file} /> : <StateWord listed={listed} feed={feed} on={switchedOn(file.item)} held />}
      </td>
      <td data-label="Adapter">
        {typeof adapterId === "string" && <Named id={adapterId} name={names.adapter(adapterId)} />}{" "}
        {adapter && adapter.origin !== "builtin" && <span className="pill">{ADAPTER_ORIGIN_WORDS[adapter.origin]}</span>}
      </td>
      <td data-label="Seeding">{listed && <SeedingWords rule={listed.seeding} />}</td>
      {/* Its last poll, not on or off: beside the On tick, a plain "on" read as a second one. */}
      <td data-label="Feed">
        {!feedOn ? <span className={pillClass("off")}>Off</span> : feed?.polled_at ? <When at={feed.polled_at} /> : <span className="muted">{NOT_READ_LABEL}</span>}
      </td>
      <td data-label="On">
        <OnTick file={file} name={names.tracker(file.id)} disabled={!runs} />
      </td>
    </TableRow>
  );
}

/** Saves the item at once with `on` switched. */
function OnTick({ file, name, disabled }: { file: Item; name: string; disabled: boolean }) {
  const item = file.item;
  if (item === null || typeof item !== "object") return null;
  return (
    <SavedCheckbox
      on={switchedOn(item)}
      disabled={disabled}
      label={`${name} on`}
      onSet={(on) => saveSettings({ config: [{ kind: "tracker", id: file.id, item: withAt(item, "on", on), was: item }] })}
    />
  );
}

const TONE: Partial<Record<TrackerState, Tone>> = { unset: "off", ignored: "trouble", off: "off", sign_in_held: "trouble", refused: "trouble", failing: "trouble" };

/** The state word, and why behind a question mark; with `held`, a Sign-in hold's why and since when as text, and Retry sign-in. */
export function StateWord({ listed, feed, on, held }: { listed: ListedTracker | undefined; feed: Feed | undefined; on: boolean; held?: boolean }) {
  const state = trackerState(listed, feed, on);
  const hold = state === "sign_in_held" ? listed?.sign_in_hold : null;
  const why = hold ? hold.message : state === "failing" ? feed?.failing : state === "down" || state === "refused" ? feed?.error : null;
  return (
    <>
      <span className={pillClass(TONE[state])}>{TRACKER_STATE_WORDS[state]}</span>
      {held && hold && listed ? (
        <>
          <span className="cell-note">
            {holdWords(hold)} · <When at={hold.since} />
          </span>
          <ClearHold id={listed.id} name={listed.name} />
        </>
      ) : state === "unset" ? (
        <Help tip="tracker.unset" about={TRACKER_STATE_WORDS[state]} />
      ) : (
        <Help text={shownError(why)} about={TRACKER_STATE_WORDS[state]} />
      )}
    </>
  );
}

/** Clears a Sign-in hold: the next poll or search signs in once. */
export function ClearHold({ id, name }: { id: string; name: string }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <>
      {confirm.asking ? (
        <Confirm
          as="span"
          action="Retry sign-in"
          busy={action.pending}
          onConfirm={() => action.run(() => call("sign_in_hold_clear", { indexer_id: id }), confirm.done)}
          onBack={confirm.back}
        >
          Retry sign-in?
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" aria-label={`Retry ${name}'s sign-in`} onClick={() => confirm.ask(true)}>
          Retry sign-in…
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
