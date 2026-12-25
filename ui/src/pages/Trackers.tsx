// Settings > Trackers: rows only. A Tracker is added and edited on its own page (TrackerPage.tsx), and
// `ui/scripts/tracker-list.test.ts` fails on an input drawn here.
import { Th } from "../columns";
import type { ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { When, Empty, ErrorBox, ItemTrouble, Loading, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { ButtonPrimary, type Asked } from "../button";
import { Help } from "../help";
import { HINTS } from "../hints";
import { configApplied } from "../live";
import { Link, navigate } from "../router";
import { at, withAt } from "../tree";
import { Named, namesOf, useAdapterList, useTrackerList, type Names } from "../tracker-names";
import { type Tone } from "../states";
import type { ConfigListOutput, Feed, FeedListOutput, Item, ListedTracker } from "../types";
import {
  holdWords,
  seedingWords,
  TRACKER_STATE_WORDS,
  pillClass,
  trackerState,
  trackerTroubleWord,
  UNAUTHORIZED,
  type TrackerState,
  shownError,
} from "../words";
import { PROWLARR, throughProwlarr } from "../prowlarr";
import { SavedCheckbox } from "../saved-checkbox";
import { saveSettings } from "../settings-save";
import { TableRow } from "../table-row";

export const TRACKERS = "/settings/trackers";
/** The add page's address. */
export const NEW_TRACKER = "new";

/** The Adapters headline on the Trackers page; the old Adapters list address lands here. */
export const ADAPTERS_LIST = "/settings/trackers#adapters";

export const trackerPage = (id?: string) => `${TRACKERS}/${encodeURIComponent(id ?? NEW_TRACKER)}`;

/** A Tracker item's `enabled`: absent is on. */
export const switchedOn = (item: unknown) => at(item, "enabled") !== false;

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
      <PageHead title="Trackers" summary={count} actions={<ButtonPrimary label="Add Tracker" onClick={() => navigate(trackerPage())}>Add</ButtonPrimary>} />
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
  const names = namesOf(listed.value, adapterList.value);
  const saved = configured.value.kinds[0]?.items ?? [];
  const listedOf = (id: string) => trackers.find((tracker) => tracker.id === id);
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  const stated = saved.some((file) => statedOf(file, listedOf(file.id), feedOf(file.id)));
  return (
    <section>
      {head()}
      {saved.length === 0 ? (
        <Empty title="No Trackers" />
      ) : (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              {stated && <th>State</th>}
              <th>Adapter</th>
              <Th tip="column.seeding">Seeding</Th>
              <Th tip="column.feed">Feed</Th>
              <th>Enabled</th>
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => (
              <TrackerRow key={file.id} file={file} listed={listedOf(file.id)} feed={feedOf(file.id)} stated={stated} names={names} />
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/** `stated`: some row has a state to show, so each keeps the column. */
function TrackerRow(props: { file: Item; listed?: ListedTracker; feed?: Feed; stated: boolean; names: Names }) {
  const { file, listed, feed, stated, names } = props;
  const to = trackerPage(file.id);
  const feedOn = at(file.item, "check_new_releases") !== false;
  // Not running, its switch is faded: on in its file, but nothing to call.
  const runs = listed !== undefined && trackerTroubleWord(file) === null;
  return (
    <TableRow rowStyle="plain" data-item={`tracker/${file.id}`} opens>
      <td className="row-name">
        <Link to={to}>
          <Named id={file.id} name={names.tracker(file.id)} />
        </Link>
      </td>
      {stated && <td data-label="State">{statedOf(file, listed, feed) && <StateWord file={file} listed={listed} feed={feed} held />}</td>}
      <td data-label="Adapter">
        <AdapterOf item={file.item} names={names} />
      </td>
      <td data-label="Seeding">{listed && seedingWords(listed.seeding)}</td>
      {/* Its last poll, not on or off: beside the Enabled tick, a plain "on" read as a second one. */}
      <td data-label="Feed">
        {!feedOn ? <span className={pillClass("off")}>Off</span> : feed?.polled_at && <When at={feed.polled_at} />}
      </td>
      <td data-label="Enabled">
        <OnTick file={file} name={names.tracker(file.id)} disabled={!runs} />
      </td>
    </TableRow>
  );
}

/** What a Tracker is added with: its Adapter, or the Prowlarr it comes through. */
export function AdapterOf({ item, names }: { item: unknown; names: Names }) {
  const id = at(item, "adapter");
  return throughProwlarr(item) ? PROWLARR : typeof id === "string" && <Named id={id} name={names.adapter(id)} />;
}

/** Saves the item at once with `enabled` switched. */
function OnTick({ file, name, disabled }: { file: Item; name: string; disabled: boolean }) {
  const item = file.item;
  if (item === null || typeof item !== "object") return null;
  return (
    <SavedCheckbox
      on={switchedOn(item)}
      disabled={disabled}
      label={`${name} enabled`}
      onSet={(on) => saveSettings({ config: [{ kind: "tracker", id: file.id, item: withAt(item, "enabled", on), was: item }] })}
    />
  );
}

const TONE: Partial<Record<TrackerState, Tone>> = { unset: "off", ignored: "trouble", off: "off", sign_in_held: "trouble", refused: "trouble", failing: "trouble" };

/** A state its Connect's mark can say; undefined for one only a word says, such as Off, and for one never asked. */
export function stateAsked(state: TrackerState, feed: Feed | undefined): Asked | undefined {
  if (state === "working") return { ok: true };
  if (state === "unset") return { ok: false, reason: HINTS["tracker.unset"] };
  if (state === "refused") return { ok: false, reason: UNAUTHORIZED };
  if (state !== "failing" && state !== "down") return undefined;
  return { ok: false, reason: (state === "failing" ? feed?.failing : feed?.error) ?? TRACKER_STATE_WORDS[state] };
}

/** Whether a Tracker's state is one to show beside its switch: Off repeats the switch, and one that works or was never called has nothing to say. */
export const statedOf = (file: Pick<Item, "item" | "errors">, listed: ListedTracker | undefined, feed: Feed | undefined): boolean =>
  trackerTroubleWord(file) !== null || !["working", "not_read", "off"].includes(trackerState(listed, feed, switchedOn(file.item)));

/** The state word, and why behind a question mark; with `held`, a Sign-in hold's why and since when as text, and Retry sign-in. */
export function StateWord({ file, listed, feed, held }: { file: Pick<Item, "item" | "errors">; listed: ListedTracker | undefined; feed: Feed | undefined; held?: boolean }) {
  // Left out by Config, Invalid is its one state word (BEHAVIORS 9.31).
  if (trackerTroubleWord(file)) return <ItemTrouble file={file} />;
  const state = trackerState(listed, feed, switchedOn(file.item));
  if (state === "working" || state === "not_read") return null;
  const hold = state === "sign_in_held" ? listed?.sign_in_hold : null;
  const why = hold ? hold.message : state === "failing" ? feed?.failing : state === "refused" ? UNAUTHORIZED : state === "down" ? feed?.error : null;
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
