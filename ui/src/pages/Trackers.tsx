// Settings > Trackers: rows only (#1218). A Tracker is added and edited on its own page (TrackerPage.tsx), and
// `ui/scripts/tracker-list.test.ts` fails on an input drawn here.
import type { ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { When, Empty, ErrorBox, ItemTrouble, Loading, SeedingWords, useLoad } from "../common";
import { AddButton } from "../form";
import { Help } from "../help";
import type { LiveMessage } from "../live";
import { Link, navigate } from "../router";
import { at, withAt } from "../tree";
import { Named, namesOf, useAdapterList, useTrackerList, type Names } from "../tracker-names";
import type { ConfigListOutput, Feed, FeedListOutput, Item, ListedAdapter, ListedTracker } from "../types";
import {
  ITEM_ORIGIN_WORDS,
  TRACKER_STATE_WORDS,
  pillClass,
  adapterSavedWords,
  trackerOn,
  trackerState,
  type TrackerState,
  type Tone,
} from "../words";
import { SavedSwitch } from "../saved-switch";
import { hasBuiltin, RemoveItem, saveItems } from "./SettingsBlocks";

export const TRACKERS = "/settings/trackers";
/** The add page's address. */
export const NEW_TRACKER = "new";

export const trackerPage = (id?: string) => `${TRACKERS}/${encodeURIComponent(id ?? NEW_TRACKER)}`;

/** A Tracker item's `on`: absent is on. */
export const switchedOn = (item: unknown) => at(item, "site.on") !== false;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export const useConfigList = (kind: "tracker" | "adapter") =>
  useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
export const useFeeds = () =>
  useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) => (change.kind === "nudge" && change.nudge.name === "feed") || configApplied(change),
  );

/** Each Tracker in Config as a row, then the Adapters saved in Config. */
export function Trackers() {
  const listed = useTrackerList();
  const adapterList = useAdapterList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const head = (count?: ReactNode) => (
    <PageHead title="Trackers" summary={count} actions={<AddButton thing="Tracker" onClick={() => navigate(trackerPage())} />} />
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
  const on = saved.filter((file) => trackerOn(trackerState(listedOf(file.id), feedOf(file.id), switchedOn(file.item)))).length;
  return (
    <section>
      {head(
        saved.length > 0 && `${on} of ${saved.length} on`,
      )}
      {saved.length === 0 ? (
        <Empty title="No Trackers" />
      ) : (
        <table className="list stack tracker-rows">
          <thead>
            <tr>
              <th>Name</th>
              <th>State</th>
              <th>Adapter</th>
              <th>Seeding</th>
              <th>Feed</th>
              <th>On</th>
            </tr>
          </thead>
          <tbody>
            {saved.map((file) => (
              <TrackerRow key={file.id} file={file} listed={listedOf(file.id)} feed={feedOf(file.id)} adapters={adapters} names={names} />
            ))}
          </tbody>
        </table>
      )}
      <Adapters adapters={adapters} names={names} />
    </section>
  );
}

function TrackerRow(props: { file: Item; listed?: ListedTracker; feed?: Feed; adapters: ListedAdapter[]; names: Names }) {
  const { file, listed, feed, adapters, names } = props;
  const to = trackerPage(file.id);
  const adapterId = at(file.item, "adapter");
  const adapter = adapters.find((a) => a.id === adapterId);
  const feedOn = at(file.item, "searching.feed") !== false;
  return (
    <tr
      className="row-link"
      data-item={`tracker/${file.id}`}
      onClick={(event) => {
        if (!(event.target as HTMLElement).closest("a, button")) navigate(to);
      }}
    >
      <td className="row-name">
        <Link to={to}>
          <Named id={file.id} name={names.tracker(file.id)} />
        </Link>
      </td>
      <td data-label="State">
        <StateWord listed={listed} feed={feed} on={switchedOn(file.item)} />
        <ItemTrouble file={file} />
      </td>
      <td data-label="Adapter">
        {typeof adapterId === "string" && <Named id={adapterId} name={names.adapter(adapterId)} />}{" "}
        {adapter && adapter.origin !== "builtin" && <span className="pill">{ITEM_ORIGIN_WORDS[adapter.origin]}</span>}
      </td>
      <td data-label="Seeding">{listed && <SeedingWords rule={listed.seeding} />}</td>
      {/* Its last poll, not on or off: beside the On Switch, a plain "on" read as a second one. */}
      <td data-label="Feed">
        {!feedOn ? <span className={pillClass("off")}>Off</span> : feed?.polled_at ? <When at={feed.polled_at} /> : <span className="muted">Never</span>}
      </td>
      <td data-label="On">
        <OnSwitch file={file} name={names.tracker(file.id)} />
      </td>
    </tr>
  );
}

/** Saves the item at once with `site.on` switched. */
function OnSwitch({ file, name }: { file: Item; name: string }) {
  const item = file.item;
  if (item === null || typeof item !== "object") return null;
  return (
    <SavedSwitch
      on={switchedOn(item)}
      label={`${name} on`}
      onSet={(on) => saveItems([{ kind: "tracker", id: file.id, item: withAt(item, "site.on", on) }])}
    />
  );
}

const TONE: Partial<Record<TrackerState, Tone>> = { unset: "off", off: "off", sign_in_held: "trouble", refused: "trouble", failing: "trouble" };

/** The state word, and why behind a question mark. */
export function StateWord({ listed, feed, on }: { listed: ListedTracker | undefined; feed: Feed | undefined; on: boolean }) {
  const state = trackerState(listed, feed, on);
  const why = state === "sign_in_held" ? listed?.sign_in_hold?.message : state === "failing" ? feed?.failing : state === "down" || state === "refused" ? feed?.error : null;
  return (
    <>
      <span className={pillClass(TONE[state])}>{TRACKER_STATE_WORDS[state]}</span>
      <Help text={why ?? undefined} about={TRACKER_STATE_WORDS[state]} />
    </>
  );
}

/** Each `adapter` item, added or replacing a built-in one. No editor: agents write them (#917). */
function Adapters({ adapters, names }: { adapters: ListedAdapter[]; names: Names }) {
  const configured = useConfigList("adapter");
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (configured.status !== "ready") return null;
  const items = configured.value.kinds[0]?.items ?? [];
  if (items.length === 0) return null;
  return (
    <>
      <h2 className="section-title">Adapters</h2>
      <table className="list stack config-rows">
        <thead>
          <tr>
            <th>Name</th>
            <th>Origin</th>
            <th>Saved</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {items.map((file) => (
            <AdapterRow
              key={file.id}
              file={file}
              name={names.adapter(file.id)}
              adapter={adapters.find((a) => a.id === file.id && a.origin !== "builtin")}
              reset={hasBuiltin(adapters, file.id)}
            />
          ))}
        </tbody>
      </table>
    </>
  );
}

function AdapterRow({ file, name, adapter, reset }: { file: Item; name: string; adapter?: ListedAdapter; reset: boolean }) {
  const saved = adapter && adapterSavedWords(adapter, Date.now());
  return (
    <tr data-item={`adapter/${file.id}`}>
      <td className="row-name">
        <Named id={file.id} name={name} />
      </td>
      <td data-label="Origin">
        {/* Undefined for a file Config refused. */}
        {adapter ? (
          <span className="pill">{ITEM_ORIGIN_WORDS[adapter.origin]}</span>
        ) : (
          <ItemTrouble file={file} />
        )}
      </td>
      <td className="muted" data-label="Saved">
        {saved}
      </td>
      <td className="row-actions">
        <RemoveItem kind="adapter" id={file.id} name={name} reset={reset} />
      </td>
    </tr>
  );
}
