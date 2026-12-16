// Settings > Trackers: rows only (#1218). A Tracker is added and edited on its own page (TrackerPage.tsx), and
// `ui/scripts/tracker-list.test.ts` fails on an input drawn here.
import type { ReactNode } from "react";
import { call } from "../api";
import { Ago, ErrorBox, Loading, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { AddButton } from "../form";
import { Help } from "../help";
import type { LiveMessage } from "../live";
import { Link, navigate } from "../router";
import { at, withAt } from "../tree";
import { Named, namesOf, useTrackerList, type Names } from "../tracker-names";
import type { ConfigListOutput, Feed, FeedListOutput, Item, ListedScript, ListedTracker } from "../types";
import {
  SCRIPT_ORIGIN_WORDS,
  TRACKER_STATE_WORDS,
  pillClass,
  scriptSavedWords,
  seedingWords,
  trackerOn,
  trackerState,
  type TrackerState,
  type Tone,
} from "../words";
import { Switch } from "../switch";
import { saveItems } from "./SettingsBlocks";

const TRACKERS = "/settings/trackers";
/** The add page's address. */
export const NEW_TRACKER = "new";

export const trackerPage = (id?: string) => `${TRACKERS}/${encodeURIComponent(id ?? NEW_TRACKER)}`;

/** A Tracker item's `on`: absent is on. */
export const switchedOn = (item: unknown) => at(item, "site.on") !== false;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export const useConfigList = (kind: "tracker" | "tracker_script") =>
  useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
export const useFeeds = () =>
  useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) => (change.kind === "nudge" && change.nudge.name === "feed") || configApplied(change),
  );

/** Each Tracker in Config as a row, then the scripts saved in Config. */
export function Trackers() {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const head = (count?: ReactNode) => (
    <div className="page-head">
      <h1>Trackers</h1>
      {count}
      <AddButton thing="Tracker" onClick={() => navigate(trackerPage())} />
    </div>
  );
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (listed.status !== "ready" || configured.status !== "ready") {
    return (
      <section>
        {head()}
        <Loading />
      </section>
    );
  }
  const { trackers, scripts } = listed.value;
  const names = namesOf(listed.value);
  const saved = configured.value.kinds[0]?.items ?? [];
  const listedOf = (id: string) => trackers.find((tracker) => tracker.id === id);
  const feedOf = (id: string) => (feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined);
  const on = saved.filter((file) => trackerOn(trackerState(listedOf(file.id), feedOf(file.id), switchedOn(file.item)))).length;
  return (
    <section>
      {head(
        saved.length > 0 && (
          <span className="count">
            {on} of {saved.length} on
          </span>
        ),
      )}
      {saved.length > 0 && (
        <table className="list stack tracker-rows">
          <thead>
            <tr>
              <th>Name</th>
              <th>State</th>
              <th>Script</th>
              <th>Seeding</th>
              <th>Feed</th>
              <th>On</th>
            </tr>
          </thead>
          <tbody>
            {saved.map((file) => (
              <TrackerRow key={file.id} file={file} listed={listedOf(file.id)} feed={feedOf(file.id)} scripts={scripts} names={names} />
            ))}
          </tbody>
        </table>
      )}
      <Scripts scripts={scripts} names={names} />
    </section>
  );
}

function TrackerRow(props: { file: Item; listed?: ListedTracker; feed?: Feed; scripts: ListedScript[]; names: Names }) {
  const { file, listed, feed, scripts, names } = props;
  const to = trackerPage(file.id);
  const scriptId = at(file.item, "script");
  const script = scripts.find((s) => s.id === scriptId);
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
        {file.errors.length > 0 && <span className="pill pill-trouble">{file.item === null ? "not valid YAML" : "ignored"}</span>}
      </td>
      <td data-label="Script">
        {typeof scriptId === "string" && <Named id={scriptId} name={names.script(scriptId)} />}{" "}
        {script && script.origin !== "builtin" && <span className="pill">{SCRIPT_ORIGIN_WORDS[script.origin]}</span>}
      </td>
      <td data-label="Seeding">{listed && seedingWords(listed.seeding)}</td>
      {/* Its last poll, not on or off: beside the On Switch, a plain "on" read as a second one. */}
      <td data-label="Feed">
        {!feedOn ? <span className={pillClass("off")}>Off</span> : feed?.polled_at ? <Ago at={feed.polled_at} /> : <span className="muted">Never</span>}
      </td>
      <td data-label="On">
        <OnSwitch file={file} name={names.tracker(file.id)} />
      </td>
    </tr>
  );
}

/** Saves the item at once with `site.on` switched. */
function OnSwitch({ file, name }: { file: Item; name: string }) {
  const action = useAction();
  const item = file.item;
  if (item === null || typeof item !== "object") return null;
  return (
    <>
      <Switch
        on={switchedOn(item)}
        label={`${name} on`}
        disabled={action.pending}
        onChange={(on) => action.run(() => saveItems([{ kind: "tracker", id: file.id, item: withAt(item, "site.on", on) }]))}
      />
      {action.error && <ErrorBox error={action.error} />}
    </>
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

/** Each `tracker_script` item, added or replacing a built-in one. No editor: agents write them (#917). */
function Scripts({ scripts, names }: { scripts: ListedScript[]; names: Names }) {
  const configured = useConfigList("tracker_script");
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (configured.status !== "ready") return null;
  const items = configured.value.kinds[0]?.items ?? [];
  if (items.length === 0) return null;
  return (
    <>
      <h2 className="section-title">Scripts</h2>
      <table className="list stack config-rows">
        <tbody>
          {items.map((file) => (
            <ScriptRow key={file.id} file={file} name={names.script(file.id)} script={scripts.find((s) => s.id === file.id && s.origin !== "builtin")} />
          ))}
        </tbody>
      </table>
    </>
  );
}

function ScriptRow({ file, name, script }: { file: Item; name: string; script?: ListedScript }) {
  const confirm = useConfirm();
  const action = useAction();
  const saved = script && scriptSavedWords(script, Date.now());
  return (
    <tr data-item={`tracker_script/${file.id}`}>
      <td className="row-name">
        <Named id={file.id} name={name} />
      </td>
      <td data-label="Origin">
        {/* Undefined for a file Config refused. */}
        {script ? (
          <span className="pill">{SCRIPT_ORIGIN_WORDS[script.origin]}</span>
        ) : (
          <span className="pill pill-trouble">{file.item === null ? "not valid YAML" : "ignored"}</span>
        )}
      </td>
      <td className="muted" data-label="Saved">
        {saved}
      </td>
      <td className="row-actions">
        {confirm.asking ? (
          <Confirm as="span" back="Keep" busy={action.pending} onBack={confirm.back}>
            Remove {name}?{" "}
            <button
              type="button"
              className="danger"
              disabled={action.pending}
              onClick={() => action.run(() => saveItems([{ kind: "tracker_script", id: file.id, item: null }]), confirm.done)}
            >
              Remove
            </button>
          </Confirm>
        ) : (
          <button ref={confirm.opener} type="button" aria-label={`Remove ${name}`} onClick={() => confirm.ask(true)}>
            Remove…
          </button>
        )}
        {action.error && <ErrorBox error={action.error} />}
      </td>
    </tr>
  );
}
