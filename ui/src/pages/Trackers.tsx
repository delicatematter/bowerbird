// Settings > Trackers: rows only. A Tracker is added and edited on its own page (TrackerPage.tsx), and
// `ui/scripts/tracker-list.test.ts` fails on an input drawn here.
import { Th } from "../columns";
import { call } from "../api";
import { PageHead } from "../page-head";
import { When, Why, Empty, ErrorBox, ItemTrouble, Joined, Loading, QuotaSpent, useLoad } from "../common";
import { ButtonPrimary, ButtonSecondary, type Asked } from "../button";
import { HINTS } from "../hints";
import { configApplied } from "../live";
import { Link, navigate } from "../router";
import { at, withAt } from "../tree";
import { Named, namesOf, useAdapterList, useTrackerList, type Names } from "../tracker-names";
import { type Tone } from "../states";
import type { ConfigListOutput, Feed, FeedListOutput, Item, ListedTracker } from "../types";
import {
  siteLeftOut,
  NOT_YET,
  holdWords,
  seedingWords,
  TRACKER_STATE_WORDS,
  pillClass,
  trackerState,
  trackerTroubleWord,
  UNAUTHORIZED,
  type TrackerState,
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

const DIRECT = "direct";
/** A Tracker's page, opened with its site filled in to be read without Prowlarr. */
const directPage = (id: string) => `${trackerPage(id)}?${DIRECT}`;
export const opensDirect = (query: URLSearchParams) => query.has(DIRECT);
/** The button that has Bowerbird read a site itself. */
export const MOVE_HERE = "Move to Bowerbird";

/** A Tracker item's `enabled`: absent is on. */
export const switchedOn = (item: unknown) => at(item, "enabled") !== false;

export const useConfigList = (kind: string) =>
  useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
export const useFeeds = () =>
  useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) => (change.kind === "nudge" && change.nudge.name === "feed") || configApplied(change),
  );

export const TrackersHead = () => <PageHead title="Trackers" actions={<ButtonPrimary onClick={() => navigate(trackerPage())}>Add tracker</ButtonPrimary>} />;

/** Each Tracker in Config as a row, then each site of Prowlarr's that is none. */
export function Trackers() {
  const listed = useTrackerList();
  const adapterList = useAdapterList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (adapterList.status === "failed") return <ErrorBox error={adapterList.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  // Without its feed, a Tracker that works would read Not checked.
  if (feeds.status === "failed") return <ErrorBox error={feeds.error} />;
  if (listed.status !== "ready" || adapterList.status !== "ready" || configured.status !== "ready" || feeds.status !== "ready") return <Loading />;
  const { trackers, left_out } = listed.value;
  const names = namesOf(listed.value, adapterList.value);
  const saved = configured.value.kinds[0]?.items ?? [];
  const listedOf = (id: string) => trackers.find((tracker) => tracker.id === id);
  const feedOf = (id: string) => feeds.value.feeds.find((f) => f.indexer_id === id);
  const movesHere = (id: string) => {
    const direct = listedOf(id)?.direct;
    return adapterList.value.adapters.some((adapter) => adapter.id === direct?.adapter);
  };
  return (
    <section>
      <TrackersHead />
      {saved.length + left_out.length === 0 ? (
        <Empty title="No trackers" />
      ) : (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>State</th>
              {saved.some(({ id }) => movesHere(id)) ? <Th tip="tracker.move">Adapter</Th> : <th>Adapter</th>}
              <Th tip="column.seeding">Seeding</Th>
              <Th tip="column.feed">Feed</Th>
              <th>Enabled</th>
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => (
              <TrackerRow key={file.id} file={file} listed={listedOf(file.id)} feed={feedOf(file.id)} names={names} movesHere={movesHere(file.id)} />
            ))}
            {left_out.map(({ name, left_out, tracker }) => (
              <TableRow rowStyle="off" key={`${left_out} ${name}`}>
                <td className="row-name">{name}</td>
                <td data-label="State">
                  <span className="tag type-small tone-bad">{siteLeftOut(left_out, tracker)}</span>
                </td>
                <td data-label="Adapter">{PROWLARR}</td>
                <td />
                <td />
                <td />
              </TableRow>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/** `movesHere`: an Adapter here reads its site without Prowlarr. */
function TrackerRow(props: { file: Item; listed?: ListedTracker; feed?: Feed; names: Names; movesHere: boolean }) {
  const { file, listed, feed, names, movesHere } = props;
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
      <td data-label="State">
        <StateWord file={file} listed={listed} feed={feed} held />
      </td>
      <td data-label="Adapter">
        <span className="adapter-pick">
          <AdapterOf item={file.item} names={names} />
          {movesHere && (
            <ButtonSecondary label={`${MOVE_HERE}: ${names.tracker(file.id)}`} onClick={() => navigate(directPage(file.id))}>
              {MOVE_HERE}
            </ButtonSecondary>
          )}
        </span>
      </td>
      <td data-label="Seeding">{listed && seedingWords(listed.remove_seeded)}</td>
      {/* Its last poll, not on or off: beside the Enabled tick, a plain "on" read as a second one. */}
      <td data-label="Feed">
        {!feedOn || !feed ? (
          <span className={pillClass("off")}>Off</span>
        ) : feed.polled_at ? (
          <span>
            {feed.seen === null && "Tried "}
            <When at={feed.polled_at} />
          </span>
        ) : (
          NOT_YET
        )}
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

/** Whether a Tracker's own page says its state in a word: its Connect's check says that it works, its switch that it is off, and no mark that it was never called. */
export const statedOf = (file: Pick<Item, "item" | "errors">, listed: ListedTracker | undefined, feed: Feed | undefined): boolean =>
  trackerTroubleWord(file) !== null || !["working", "not_read", "off"].includes(trackerState(listed, feed, switchedOn(file.item)));

/** The state word and why, in words; with `held`, a Sign-in hold's since when too, and Retry sign-in. `brief`: the page says why itself. */
export function StateWord({ file, listed, feed, held, brief }: { file: Pick<Item, "item" | "errors">; listed: ListedTracker | undefined; feed: Feed | undefined; held?: boolean; brief?: boolean }) {
  // Left out by Config, Invalid is its one state word (BEHAVIORS 9.31).
  if (trackerTroubleWord(file)) return <ItemTrouble file={file} brief={brief} />;
  const state = trackerState(listed, feed, switchedOn(file.item));
  const hold = state === "sign_in_held" ? listed?.sign_in_hold : null;
  const why = hold ? hold.message : state === "failing" ? feed?.failing : state === "down" ? feed?.error : null;
  const word = <span className={pillClass(TONE[state])}>{TRACKER_STATE_WORDS[state]}</span>;
  const paused =
    state !== "paused" || !listed?.refused_until ? null : listed.quota?.left === 0 ? (
      <QuotaSpent resetsAt={listed.quota.resets_at} />
    ) : (
      <Joined parts={["The site asked Bowerbird to wait", <>back <When at={listed.refused_until} due /></>]} />
    );
  // On one line, so the head's buttons stay level with its heading.
  if (brief && paused) return <Joined parts={[word, paused]} />;
  return (
    <>
      {word}
      {held && hold && listed ? (
        <>
          <span className="cell-note">
            {holdWords(hold)} · <When at={hold.since} />
          </span>
          <ClearHold id={listed.id} name={listed.name} />
        </>
      ) : state === "unset" ? (
        <Why tone="info">{HINTS["tracker.unset"]}</Why>
      ) : paused ? (
        <Why tone="info">{paused}</Why>
      ) : (
        !(brief && hold) && <Why>{why}</Why>
      )}
    </>
  );
}

/** Clears a Sign-in hold: the next poll or search signs in once. */
export function ClearHold({ id, name }: { id: string; name: string }) {
  return (
    <ButtonSecondary label={`Retry ${name}'s sign-in`} confirm={{ title: `Retry ${name}'s sign-in?`, action: "Retry sign-in", harmless: true }} onClick={() => call("sign_in_hold_clear", { indexer_id: id })}>
      Retry sign-in…
    </ButtonSecondary>
  );
}
