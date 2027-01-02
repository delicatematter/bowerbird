import { Fragment, useContext, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "./api";
import { type LiveMessage, configApplied, emit, liveDownload, onChange, useNow } from "./live";
import { Progress } from "./progress";
import { InDialog, Link } from "./router";
import { useClientName } from "./settings";
import { STATES, type Said, type State } from "./states";
import type {
  ConfigListOutput,
  Item,
  DownloadProgress,
  Kind,
  DatedPart,
  ProfileListOutput,
  MediaPathId,
  SeedingRule,
  MediaPathListOutput,
  WantDetail,
  WantState,
} from "./types";
import {
  LOADING_FAILED,
  capitalized,
  dotJoined,
  kindWord,
  wantLine,
  wantStateTip,
  partState,
  clientSays,
  momentLabel,
  COPY_WORDS,
  downloadWord,
  downloadWords,
  type DownloadShown,
  type DownloadWordOf,
  reportAgeLabel,
  seedingWords,
  timeLabel,
  itemTroubleWord,
  pillClass,
  shownError,
  withoutYear,
} from "./words";
import { Help } from "./help";

/** A failed read's error, and what its Retry in `ErrorBox` does. `retrying`: it reads again, and the box stays until it is done. */
export type FailedRead = OperationError & { retry: () => void; retrying?: boolean };

export type Loaded<T> =
  | { status: "loading" }
  | { status: "failed"; error: FailedRead }
  | { status: "ready"; value: T };

export function toOperationError(error: unknown): OperationError {
  if (error instanceof ApiError) return error.error;
  return { kind: "unavailable", message: error instanceof Error ? error.message : String(error) };
}

const CACHE_SIZE = 100;
// The last value of each load, so a page come back to shows what it had at once.
const cache = new Map<string, unknown>();

export function remember(key: string, value: unknown) {
  cache.delete(key);
  cache.set(key, value);
  if (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value as string);
}

/** At sign-out: the next person must not see this one's pages. */
export function forgetLoaded() {
  cache.clear();
}

export function forget(key: string) {
  cache.delete(key);
}

export function remembered<T>(key: string): T | undefined {
  return cache.get(key) as T | undefined;
}

/** How soon a page re-reads after a change, and how often at most while changes keep coming. */
const REREAD_AFTER_MS = 150;
const REREAD_EVERY_MS = 1000;

/**
 * Re-reads for a stream of changes: `delay` after the first, then at most once every
 * `REREAD_EVERY_MS` while they keep coming, and once after the last. A debounce alone
 * re-reads after every change spaced wider than its wait: a library being matched sends
 * one every few hundred milliseconds for minutes. `run` gets when the first change came.
 */
export function rereader(run: (since: number) => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last = 0;
  return {
    soon(delay = REREAD_AFTER_MS) {
      if (timer !== undefined) return;
      const since = Date.now();
      timer = setTimeout(
        () => {
          timer = undefined;
          last = Date.now();
          run(since);
        },
        Math.max(delay, last + REREAD_EVERY_MS - Date.now()),
      );
    },
    stop() {
      clearTimeout(timer);
      timer = undefined;
    },
  };
}

// Reads under way by key: components sharing a key would each re-read at the same change and
// ask twice.
const reading = new Map<string, { started: number; read: Promise<unknown> }>();
// When each key's last answered read started.
const answered = new Map<string, number>();
// When the Live stream or an action last said something changed.
let changed = 0;
onChange(() => {
  changed = Date.now();
});

/** Joins a read of `key` started at or after `since`; an older one may miss the change. */
function shared<T>(key: string, load: () => Promise<T>, since: number): Promise<T> {
  const known = reading.get(key);
  if (known && known.started >= since) return known.read as Promise<T>;
  const started = Date.now();
  const read = load()
    .then((value) => {
      answered.set(key, started);
      return value;
    })
    .finally(() => {
      if (reading.get(key)?.read === read) reading.delete(key);
    });
  reading.set(key, { started, read });
  return read;
}

/**
 * A component drawn after another read `key` takes that read: one started since the last change, under way or answered
 * within `REREAD_EVERY_MS`, so a page asks each question once as its parts appear. Sound only while every
 * Live change sets `changed`.
 */
const answeredLately = (key: string) => cache.has(key) && (answered.get(key) ?? -Infinity) >= Math.max(changed, Date.now() - REREAD_EVERY_MS);

// The mounted loads that have yet to re-read since the last `reload`, and who waits for the last of them.
const due = new Set<object>();
let waiting: (() => void)[] = [];
function reread(load: object) {
  due.delete(load);
  if (due.size > 0) return;
  for (const done of waiting) done();
  waiting = [];
}

/** How long a save waits at most for the page to read back what it saved. */
const READ_BACK_MS = 3000;

/** `announceChange`, answered once every mounted load has re-read, so an edit is let go only when its saved value shows. */
export function readBack(): Promise<void> {
  announceChange();
  if (due.size === 0) return Promise.resolve();
  return new Promise((done) => {
    waiting.push(done);
    setTimeout(done, READ_BACK_MS);
  });
}

/** How long typing rests before what is typed is asked. */
const SETTLED_MS = 400;

/** `value`, once it has stood still for SETTLED_MS. */
export function useSettled(value: string): string {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), SETTLED_MS);
    return () => clearTimeout(timer);
  }, [value]);
  return settled;
}

/**
 * Loads once per `key`, then again quietly on every `reload` and whenever `refreshOn` says a
 * change from the Live stream touches the value; `false` never re-reads, for answers from
 * outside such as the metadata source. A quiet re-read that fails keeps what is shown.
 * Components using one key share its reads, so one key always means one load.
 */
export function useLoad<T>(
  key: string,
  load: () => Promise<T>,
  refreshOn?: ((change: LiveMessage, value: T) => boolean) | false,
): Loaded<T> {
  const cached = (): Loaded<T> =>
    cache.has(key) ? { status: "ready", value: cache.get(key) as T } : { status: "loading" };
  const [state, setState] = useState<{ key: string; loaded: Loaded<T> }>(() => ({ key, loaded: cached() }));
  const loaded = state.key === key ? state.loaded : cached();
  // The effect outlives renders; these let it see the newest closures and value.
  const latest = useRef({ load, refreshOn, value: undefined as T | undefined });
  latest.current = { load, refreshOn, value: loaded.status === "ready" ? loaded.value : undefined };

  useEffect(() => {
    let current = true;
    let inFlight = false;
    let queued = false;
    const self = {};
    let reloadAt = 0;
    const run = (since = Date.now()) => {
      if (inFlight) {
        queued = true;
        return;
      }
      inFlight = true;
      const began = Date.now();
      shared(key, latest.current.load, since)
        .then(
          (value) => {
            if (!current) return;
            remember(key, value);
            setState({ key, loaded: { status: "ready", value } });
          },
          (error: unknown) => {
            // A failed re-read keeps the value shown.
            if (!current || latest.current.value !== undefined) return;
            const failed: FailedRead = { ...toOperationError(error), retry: () => retry(failed) };
            setState({ key, loaded: { status: "failed", error: failed } });
          },
        )
        .finally(() => {
          inFlight = false;
          if (current && queued) {
            queued = false;
            run();
          } else if (began >= reloadAt) reread(self);
        });
    };
    const retry = (failed: FailedRead) => {
      setState({ key, loaded: { status: "failed", error: { ...failed, retrying: true } } });
      run();
    };
    const later = rereader(run);
    if (!answeredLately(key)) run(changed);
    // Another's read can land between this one's first draw and its effect: drawn as loading, it would stay so.
    else setState((shown) => (shown.key === key && shown.loaded.status === "ready" ? shown : { key, loaded: cached() }));
    const off = onChange((change) => {
      const { refreshOn: touches, value } = latest.current;
      if (touches === false) return;
      if (change.kind === "reload") {
        reloadAt = Date.now();
        due.add(self);
      }
      // One before the first answer cannot be weighed, and that answer may miss it: it asks for one more read.
      if (change.kind === "reload" || (touches && (value === undefined ? inFlight : touches(change, value)))) later.soon();
    });
    return () => {
      current = false;
      later.stop();
      off();
      reread(self);
    };
  }, [key]);
  return loaded;
}

/** Whether one of `loads` is still on its way: a page is drawn once what its blocks stand on is in, so none moves as it comes (D10). */
export const anyLoading = (...loads: Loaded<unknown>[]) => loads.some(({ status }) => status === "loading");

/** The failed ones of `loads` as one error, whose Retry reads them all. */
export function failedRead(...loads: Loaded<unknown>[]): FailedRead | undefined {
  const failed = loads.flatMap((load) => (load.status === "failed" ? [load.error] : []));
  return failed[0] && { ...failed[0], retrying: failed.some(({ retrying }) => retrying), retry: () => failed.forEach(({ retry }) => retry()) };
}

/** After an action here: every page re-reads, since not every change writes an Event. */
export function announceChange() {
  emit({ kind: "reload" });
}

/** An action: pending until the server answers, and its error to show beside the button. */
export function useAction() {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<OperationError>();
  /** True once it worked; a refusal shows as `error` instead. */
  const run = <T,>(work: () => Promise<T>, done?: (value: T) => void): Promise<boolean> => {
    setPending(true);
    setError(undefined);
    return work()
      .then((value) => {
        done?.(value);
        announceChange();
        return true;
      })
      .catch((e: unknown) => {
        setError(toOperationError(e));
        return false;
      })
      .finally(() => setPending(false));
  };
  return { pending, error, run, clear: () => setError(undefined) };
}

/** Outside https and localhost there is no `navigator.clipboard`: there the browser copies a selection, as for Cmd+C. */
async function toClipboard(text: string) {
  if (navigator.clipboard) return navigator.clipboard.writeText(text);
  const from = document.activeElement;
  const box = document.createElement("textarea");
  box.value = text;
  box.readOnly = true;
  box.className = "visually-hidden";
  // Beside the button: outside an open dialog the page is inert, and nothing there can be selected.
  (from?.parentElement ?? document.body).append(box);
  box.select();
  const copied = document.execCommand("copy");
  box.remove();
  if (from instanceof HTMLElement) from.focus();
  if (!copied) throw new Error("not copied");
}

/** A Copy button's word once the clipboard answered, and the copy: `text` may be read first, as from an operation. */
export function useCopy(): [string | undefined, (text: () => string | Promise<string>) => void] {
  const [copied, setCopied] = useState<string>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const say = (word: string) => {
    clearTimeout(timer.current);
    setCopied(word);
    timer.current = setTimeout(() => setCopied(undefined), 2000);
  };
  const copy = (text: () => string | Promise<string>) => {
    void Promise.resolve()
      .then(text)
      .then(toClipboard)
      .then(
        () => say(COPY_WORDS.copied),
        () => say(COPY_WORDS.failed),
      );
  };
  return [copied, copy];
}

/** A moment as `momentLabel` reads it, ticking; the full time on hover. */
export function When({ at, due }: { at: string; due?: boolean }) {
  const now = useNow();
  return (
    <time dateTime={at} title={timeLabel(at)}>
      {momentLabel(at, now, due)}
    </time>
  );
}

/** No break before the dot: a wrapped line never starts with a separator. */
const SEPARATOR = "\u00a0· ";

/**
 * Figures joined by " · " in one span: as loose text in a stacked cell, each piece would be a
 * flex item and the cell's gap would double the space around each separator.
 */
export function Joined({ parts }: { parts: ReactNode[] }) {
  if (parts.length === 0) return null;
  return (
    <span className="joined">
      {parts.map((part, i) => (
        <Fragment key={i}>
          {i > 0 && SEPARATOR}
          <span>{part}</span>
        </Fragment>
      ))}
    </span>
  );
}

/** What waits for a Tracker's spent daily quota, a search or a Feed, and the reset it waits for. */
export function QuotaSpent({ resetsAt }: { resetsAt: string }) {
  return <Joined parts={[STATES.quota_spent.word, <>resets <When at={resetsAt} due /></>]} />;
}

/** A search its Trackers' limits hold back, and when it goes on. */
export function Waiting({ until }: { until: string }) {
  return <Joined parts={[STATES.rate_limited.word, <When at={until} due />]} />;
}

const streamed = (download: DownloadShown): download is DownloadProgress => "part_ids" in download;

/**
 * A Download as the client last reported it, and its age once stale; or that it is queued. The one
 * component of a Download's facts, in one order, on Downloads and Activity.
 * `stated`: a state word beside it already says the word. `bar` false: a bar beside it already draws the fill.
 */
export function DownloadBar(props: { download: DownloadShown; stated?: boolean; bar?: boolean }) {
  // Ticks each second, which also picks up the stream's newest copy.
  const now = useNow();
  // A `download_list` row was drawn over the stream by `liveSummary`.
  const download = streamed(props.download) ? liveDownload(props.download) : props.download;
  const { lead, rest } = downloadWords(download, now, props.stated);
  const reported = download.reported_at;
  const age = reported ? reportAgeLabel(reported, now) : null;
  return (
    <div className="download">
      {props.bar !== false && <Progress value={download.progress} queued={download.state === "queued" && !props.download.checking} />}
      <span className="download-words">
        <Joined parts={lead} />
        <ClientWord download={download} />
        {age && reported && (
          <>
            {SEPARATOR}
            <time dateTime={reported} title={timeLabel(reported)}>
              {age}
            </time>
          </>
        )}
        <ClientWhy download={download} />
      </span>
      {rest.length > 0 && (
        <span className="download-words download-rest">
          <Joined parts={rest} />
        </span>
      )}
    </div>
  );
}

type ClientSaid = { download: DownloadWordOf & Pick<DownloadProgress, "message"> };

/** The client's bare word for a Download, behind a question mark: never shown as its state. */
function ClientWord({ download }: ClientSaid) {
  const client = useClientName();
  if (download.stopping || download.checking || download.stuck || download.state === "error") return null;
  return <Help text={clientSays(download, client) ?? undefined} about={downloadWord(download)} />;
}

/** Why the client says a Download is stuck or in error, whole. */
function ClientWhy({ download }: ClientSaid) {
  const client = useClientName();
  if (download.stopping || download.checking || !(download.stuck || download.state === "error")) return null;
  return <Why tone={download.stuck ? "attention" : "error"}>{clientSays(download, client)}</Why>;
}

/** A Tracker's seeding rule in words with its mark; with `trackerId`, a link to where the rule is set. */
export function SeedingWords({ rule, trackerId }: { rule: SeedingRule; trackerId?: string | null }) {
  const words = seedingWords(rule);
  return (
    <span className={rule.enabled ? undefined : "nowrap"}>
      {trackerId ? <Link to={`/settings/trackers/${encodeURIComponent(trackerId)}`}>{words}</Link> : words}
      <Help tip={rule.enabled ? "seeding.removed_at" : "seeding.unmanaged"} about={words} />
    </span>
  );
}

export function PartPill({ part, download }: { part: DatedPart; download?: DownloadProgress }) {
  const live = download && liveDownload(download);
  return <StatePill state={partState(part, live)} />;
}

/** What changes a Profile or which Titles have it. */
const PROFILE_CHANGES = ["config.updated", "title.requested", "title.reopened", "title.profile_updated", "title.match_updated", "title.removed"];

/** The Profiles, which Titles have each, and the signed-in user's New Want Profile. */
export function useChoices(): Loaded<ProfileListOutput> {
  return useLoad(
    "profile_list",
    () => call<ProfileListOutput>("profile_list"),
    (change) =>
      (change.kind === "event" && PROFILE_CHANGES.includes(change.event.name)) ||
      (change.kind === "nudge" && change.nudge.name === "new_want_profile"),
  );
}

export function useMediaPaths() {
  return useLoad(
    "media_path_list",
    () => call<MediaPathListOutput>("media_path_list"),
    // A removed Title's files leave the totals, and come back when it is asked for again.
    // A Tag added or removed changes the known Tags the tag filter and Add tag offer. A scan
    // starting or ending changes `scanning` and `last_scan`, and a copy check `copies`.
    (change) =>
      (change.kind === "event" &&
        ["config.updated", "title.removed", "title.requested", "title.reopened", "title.media_path_updated", "title.tags_updated"].includes(change.event.name)) ||
      (change.kind === "nudge" && ["scan", "copy_check"].includes(change.nudge.name)),
  );
}

/** The Library's Config item, as `settings_save` takes it back. */
export function useLibraryConfig() {
  return useLoad(
    "config_list:library",
    () => call<ConfigListOutput>("config_list", { kind: "library" }),
    configApplied,
  );
}

/** Whether a Jellyfin or a Plex says what was played: `off` with one connected that syncs no watch data; undefined while not known. */
export function usePlayer(): "none" | "off" | "syncs" | undefined {
  const jellyfin = useLoad("config_list:jellyfin_sink", () => call<ConfigListOutput>("config_list", { kind: "jellyfin_sink" }), configApplied);
  const plex = useLoad("config_list:plex_server", () => call<ConfigListOutput>("config_list", { kind: "plex_server" }), configApplied);
  const syncs = (item: Item) => item.errors.length === 0 && (item.item as { sync_watch_data?: boolean } | undefined)?.sync_watch_data === true;
  const items = [jellyfin, plex].flatMap((loaded) => (loaded.status === "ready" ? loaded.value.kinds.flatMap((kind) => kind.items) : []));
  if (items.some(syncs)) return "syncs";
  if (jellyfin.status !== "ready" || plex.status !== "ready") return undefined;
  return items.length > 0 ? "off" : "none";
}

/** Only while watch data syncs do the Library's Never watched filter and Last watched sort exist. */
export const useWatchSync = (): boolean => usePlayer() === "syncs";

export const Retry = ({ read }: { read: Pick<FailedRead, "retry" | "retrying"> }) =>
  read.retrying ? (
    <Spinner label="Loading" />
  ) : (
    <button type="button" onClick={read.retry}>
      Retry
    </button>
  );

// The failed reads drawn: on the page or in a dialog, those with one message share the first one's box, and its Retry reads them all.
type Drawn = { id: string; error: FailedRead; inDialog: boolean };
let failures: Drawn[] = [];
const failuresShown = new Set<() => void>();
const setFailures = (next: Drawn[]) => {
  failures = next;
  for (const show of failuresShown) show();
};
const onFailures = (show: () => void) => {
  failuresShown.add(show);
  return () => failuresShown.delete(show);
};

function FailedReadBox({ error }: { error: FailedRead }) {
  const id = useId();
  const inDialog = useContext(InDialog);
  const same = useSyncExternalStore(onFailures, () => failures).filter((one) => one.inDialog === inDialog && one.error.message === error.message);
  // Its place is kept while it reads again, so the box does not move to another.
  useLayoutEffect(() => {
    const own = { id, error, inDialog };
    setFailures(failures.some((one) => one.id === id) ? failures.map((one) => (one.id === id ? own : one)) : [...failures, own]);
  }, [id, error, inDialog]);
  useLayoutEffect(() => () => setFailures(failures.filter((one) => one.id !== id)), [id]);
  if (same.length > 0 && same[0].id !== id) return null;
  const retry = () => {
    for (const one of same) one.error.retry();
  };
  return (
    <div className="error-box" role="alert">
      <p>{withCode(dotJoined([LOADING_FAILED, capitalized(shownError(error.message))]))}</p>
      <Retry read={{ retry, retrying: same.some((one) => one.error.retrying) }} />
    </div>
  );
}

/**
 * An operation's refusal, its whole message as text, never behind a `?` (design language rule 30). Its `hint`
 * is for agents. A failed read says so first, and can be tried again. `children`: lines of `.error-message`, where the
 * refusal is not one OperationError.
 */
export function ErrorBox(props: { error: OperationError | FailedRead } | { children: ReactNode }) {
  if ("error" in props && "retry" in props.error) return <FailedReadBox error={props.error} />;
  return (
    <div className="error-box" role="alert">
      {"error" in props ? <p>{withCode(capitalized(shownError(props.error.message)))}</p> : props.children}
    </div>
  );
}

/** A refusal that leads with its input's key, as `[key, words]`: `running: a length of time…`. */
export function fieldOf(error: OperationError | undefined): [string, string] | undefined {
  const match = error && /^([a-z_.]+): (.*)$/s.exec(error.message);
  return match?.[1] && match[2] ? [match[1], match[2]] : undefined;
}

/** An error or a reason as a person reads it, wherever it shows. */
export const whyWords = (why: ReactNode): ReactNode => (typeof why === "string" ? withCode(capitalized(shownError(why))) : why);

/** Why, whole, on a line of its own under the state it belongs to, never behind a `?` (rule 30). Nothing to say, no line. */
export function Why({ children, tone = "error" }: { children: ReactNode; tone?: "error" | "attention" | "info" }) {
  return children ? <span className={`why type-small tone-${tone}`}>{whyWords(children)}</span> : null;
}

/** Server text's `code` spans (a doc comment's, a refusal's) in code font, never as backticks. */
export function withCode(text: string): ReactNode {
  return text.split("`").map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part));
}

/** A Remove's refusals, as the server words them, in one line. */
export function refusalWords(reasons: string[]): ReactNode {
  return reasons.map((why, index) => (
    <Fragment key={index}>
      {index > 0 && " · "}
      {withCode(capitalized(why))}
    </Fragment>
  ));
}

/** An empty list (ui.md, "An empty list reads one way"): "No <things>" and at most one action. */
export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <p className="empty-title">{title}</p>
      {children && <div className="empty-body">{children}</div>}
    </div>
  );
}

/** A filtered list with nothing in it: the page's one Clear filters. */
export function NoMatches({ clear }: { clear: () => void }) {
  return (
    <Empty title="Nothing matches">
      <button type="button" onClick={clear}>
        Clear filters
      </button>
    </Empty>
  );
}

export function Loading() {
  return <p className="loading">Loading…</p>;
}

/** A film reel's outline with its five windows cut out, 200 wide around 0,0. */
const REEL = (() => {
  const at = (r: number, angle: number) => `${(r * Math.cos(angle)).toFixed(1)} ${(r * Math.sin(angle)).toFixed(1)}`;
  const arc = (r: number, sweep: 0 | 1, to: string) => `A${r} ${r} 0 0 ${sweep} ${to}`;
  const round = (corner: string, to: string) => `Q${corner} ${to}`;
  const disk = (r: number) => [`M${r} 0`, arc(r, 1, `${-r} 0`), arc(r, 1, `${r} 0`), "Z"];
  const windows = [0, 1, 2, 3, 4].flatMap((i) => {
    const middle = -Math.PI / 2 + ((i + 0.5) * 2 * Math.PI) / 5;
    const [a, b] = [middle - 0.42, middle + 0.42];
    const outer = [`M${at(84, a + 0.1)}`, arc(84, 1, at(84, b - 0.1)), round(at(84, b), at(75, b)), `L${at(46, b)}`];
    const inner = [round(at(38, b), at(38, b - 0.2)), arc(38, 0, at(38, a + 0.2)), round(at(38, a), at(46, a)), `L${at(75, a)}`];
    return [...outer, ...inner, round(at(84, a), at(84, a + 0.1)), "Z"];
  });
  return [...disk(100), ...windows, ...disk(8)].join("");
})();

/** The one spinner: a turning film reel. `label` names what runs, where no word beside it does. */
export function Spinner({ label }: { label?: string }) {
  const reel = (
    <svg viewBox="-100 -100 200 200" aria-hidden="true">
      <path d={REEL} fillRule="evenodd" />
    </svg>
  );
  return label ? (
    <span className="spinner" role="status" aria-label={label}>
      {reel}
    </span>
  ) : (
    <span className="spinner" aria-hidden="true">
      {reel}
    </span>
  );
}

/** A state in its word and color (states.ts), or what `jobWord` or `titleState` says of a thing; `label` where the page has a narrower word. */
export function StatePill({ state, label }: { state: State | Said; label?: string }) {
  const { word, tone } = typeof state === "string" ? STATES[state] : state;
  return <span className={pillClass(tone)}>{label ?? word}</span>;
}

/**
 * A Config item's mark when the running process leaves it out, on every row that lists one. It
 * brings its own space: it follows a name or a state word, never flush against it.
 */
export function ItemTrouble({ file, brief }: { file: Pick<Item, "item" | "errors">; /** The page lists why itself. */ brief?: boolean }) {
  const word = itemTroubleWord(file);
  if (!word) return null;
  return (
    <>
      {" "}
      <span className="pill pill-trouble">{word}</span>
      {!brief &&
        file.errors.map(({ field, message }, index) => (
          <Why key={index}>
            {field ? (
              <>
                <code>{field}</code>: {withCode(shownError(message))}
              </>
            ) : (
              message
            )}
          </Why>
        ))}
    </>
  );
}

/** `kind` is required, undefined included: a state's help may differ for a film and a show. */
export function WantPill({ state, kind }: { state: WantState; kind: Kind | undefined }) {
  return (
    <>
      <StatePill state={state} />
      <Help tip={wantStateTip(state, kind)} about={STATES[state].word} />
    </>
  );
}

/** A Want's second line under its word. The refused count links to the Title's page, which lists them; on that page it is plain text. */
export function WantLine({ want, linked = true }: { want: WantDetail; linked?: boolean }) {
  const { words, refused } = wantLine(want);
  if (words.length === 0 && refused === 0) return null;
  const count = linked ? <Link to={`/titles/${want.title.id}`}>{refused} refused</Link> : `${refused} refused`;
  return (
    <span className="cell-note">
      <Joined parts={[...words, ...(refused > 0 ? [count] : [])]} />
    </span>
  );
}

/** A Media path's Library tab. */
export const libraryTab = (media_path: MediaPathId) => `/?media_path=${encodeURIComponent(media_path)}`;

/** A film's clapperboard or a show's television, told by shape alone, in no color of its own. */
export function KindMark({ kind, decorative }: { kind: Kind; decorative?: boolean }) {
  const word = kindWord(kind);
  const className = `kind-mark kind-mark-${kind}`;
  if (decorative) return <span className={className} aria-hidden="true" />;
  return <span className={className} role="img" aria-label={word} title={word} />;
}

export function KindTag({ kind }: { kind: Kind }) {
  return (
    <span className="kind">
      <KindMark kind={kind} decorative />
      {kindWord(kind)}
    </span>
  );
}

/** A Title's year, in the one style every page draws a year in. */
export function Year({ year }: { year?: number | null }) {
  return year != null ? <span className="figure">{year}</span> : <>Year unknown</>;
}

/** A found Title in a list to pick from: poster, name, year and kind, then `fact`; `children` on a line below. */
export function TitleResult(props: { title: { name: string; year?: number | null; kind: Kind; poster?: string | null }; fact?: string; children?: ReactNode }) {
  const { title } = props;
  return (
    <>
      <Poster url={title.poster} small />
      <span className="result-words">
        <span>
          <span className="card-name">{withoutYear(title.name, title.year)}</span>
          {title.year != null && <span className="muted"> (<Year year={title.year} />)</span>} <KindTag kind={title.kind} />
          {props.fact && <span className="muted figure"> {props.fact}</span>}
        </span>
        {props.children}
      </span>
    </>
  );
}

/** The metadata source's poster; an empty graphite cover when there is none or it fails. */
export function Poster({ url, small }: { url?: string | null; small?: boolean }) {
  // The address that failed: a flag reset by an effect would lose an error that comes before the effect runs.
  const [broken, setBroken] = useState<string>();
  const className = small ? "poster poster-small" : "poster";
  if (url && url !== broken) {
    return (
      <img className={className} src={url} alt="" loading="lazy" onError={() => setBroken(url)} />
    );
  }
  return <div className={`${className} drawn`} aria-hidden="true" />;
}

/** Whether two Release names are one Release: case aside, as the engine compares them. */
export const sameRelease = (a: string, b?: string | null) => b != null && a.toLowerCase() === b.toLowerCase();

/**
 * A Release's name, on every page. It wraps only after `.`, `-` or `_`; a piece longer
 * than the line still breaks, so a phone never scrolls sideways. A `mark` stays on its last piece's line.
 */
export function ReleaseName({ name, className, mark }: { name: string; className?: "inline" | "muted" | "cell-note"; mark?: ReactNode }) {
  const pieces = name.split(/(?<=[._-])/);
  return (
    <code className={className ? `release ${className}` : "release"}>
      {pieces.map((piece, at) => (
        <Fragment key={at}>
          {at > 0 && <wbr />}
          {mark && at === pieces.length - 1 ? (
            <span className="key-end">
              {piece}
              {mark}
            </span>
          ) : (
            piece
          )}
        </Fragment>
      ))}
    </code>
  );
}

/**
 * A folder path in a table cell. It wraps only after a `/`, never at a `-`, so its column never shrinks below its
 * longest folder name. `file`: of a file, whose name also wraps after a `.` or a `-`.
 */
export function PathName({ path, file = false }: { path: string; file?: boolean }) {
  return (
    <code className="path">
      {path.split(file ? /(?<=[/.-])/ : /(?<=\/)/).map((piece, at) => (
        <Fragment key={at}>
          {at > 0 && <wbr />}
          <span>{piece}</span>
        </Fragment>
      ))}
    </code>
  );
}
