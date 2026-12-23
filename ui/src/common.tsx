import { Fragment, useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "./api";
import { AskDelete } from "./delete";
import type { Frame } from "./frames";
import { PageHead } from "./page-head";
import { type LiveMessage, emit, liveDownload, onChange, useNow } from "./live";
import { Link } from "./router";
import { STATES, type Said, type State } from "./states";
import type {
  AttemptOutcome,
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
  capitalized,
  kindWord,
  wantLine,
  wantStateTip,
  ATTEMPT_OUTCOME_LABEL,
  partState,
  clientSays,
  momentLabel,
  COPY_WORDS,
  downloadWord,
  downloadWords,
  type DownloadShown,
  type DownloadWordOf,
  errorWords,
  reportAgeLabel,
  seedingWords,
  timeLabel,
  itemTroubleWord,
  pillClass,
  shownError,
  withoutYear,
} from "./words";
import { Help, tipText } from "./help";

export type Loaded<T> =
  | { status: "loading" }
  | { status: "failed"; error: OperationError }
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
 * within `REREAD_EVERY_MS`, so a page asks each question once as its parts appear (#2836). Sound only while every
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
    let again = false;
    const self = {};
    let reloadAt = 0;
    const run = (quiet: boolean, since = Date.now()) => {
      if (inFlight) {
        again = true;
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
            if (current && !quiet) setState({ key, loaded: { status: "failed", error: toOperationError(error) } });
          },
        )
        .finally(() => {
          inFlight = false;
          if (current && again) {
            again = false;
            run(true);
          } else if (began >= reloadAt) reread(self);
        });
    };
    const later = rereader((since) => run(true, since));
    if (!answeredLately(key)) run(cache.has(key), changed);
    // Another's read can land between this one's first draw and its effect: drawn as loading, it would stay so.
    else setState((shown) => (shown.key === key && shown.loaded.status === "ready" ? shown : { key, loaded: cached() }));
    const off = onChange((change) => {
      const { refreshOn: touches, value } = latest.current;
      if (touches === false) return;
      if (change.kind === "reload") {
        reloadAt = Date.now();
        due.add(self);
      }
      if (change.kind === "reload" || (touches && value !== undefined && touches(change, value))) later.soon();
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
  // Outside https and localhost `navigator.clipboard` is missing, so the call itself throws.
  const copy = (text: () => string | Promise<string>) => {
    void Promise.resolve()
      .then(text)
      .then((read) => navigator.clipboard.writeText(read))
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

/** No break before the dot: a wrapped line never starts with a separator (#2011). */
const SEPARATOR = "\u00a0· ";

/**
 * Figures joined by " · " in one span: as loose text in a stacked cell, each piece would be a
 * flex item and the cell's gap would double the space around each separator (#2011).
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
 * component of a Download's facts, in one order, on Downloads, Activity and the Want's page and card.
 * `stated`: a state word beside it already says the word. `bar` false: a bar beside it already draws the fill.
 */
export function DownloadBar(props: { download: DownloadShown; stated?: boolean; bar?: boolean }) {
  // Ticks each second, which also picks up the stream's newest copy.
  const now = useNow();
  // A `download_list` row was drawn over the stream by `liveSummary`.
  const download = streamed(props.download) ? liveDownload(props.download) : props.download;
  const queued = download.state === "queued";
  const { lead, rest } = downloadWords(download, now, props.stated);
  const reported = download.reported_at;
  const age = reported ? reportAgeLabel(reported, now) : null;
  return (
    <div className="download">
      {props.bar !== false && (
        <div
          className="bar"
          data-mark="track"
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(download.progress * 100)}
        >
          <div
            className={queued ? "bar-fill queued" : "bar-fill fetching"}
            data-mark={queued ? "queued" : "fetching"}
            style={{ width: `${download.progress * 100}%` }}
          />
        </div>
      )}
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
      </span>
      {rest.length > 0 && (
        <span className="download-words download-rest">
          <Joined parts={rest} />
        </span>
      )}
    </div>
  );
}

/** What the client says of a Download, behind a question mark: never shown as its state. */
export function ClientWord({ download }: { download: DownloadWordOf & Pick<DownloadProgress, "message"> }) {
  if (download.stopping) return null;
  return <Help text={clientSays(download) ?? undefined} about={downloadWord(download)} />;
}

/** A Tracker's seeding rule in words, Unmanaged with its mark; with `trackerId`, a link to where the rule is set. */
export function SeedingWords({ rule, trackerId }: { rule: SeedingRule; trackerId?: string | null }) {
  const words = seedingWords(rule);
  return (
    <>
      {trackerId ? <Link to={`/settings/trackers/${encodeURIComponent(trackerId)}`}>{words}</Link> : words}
      {!rule.enabled && <Help tip="seeding.unmanaged" about={words} />}
    </>
  );
}

export function PartPill({ part, download }: { part: DatedPart; download?: DownloadProgress }) {
  const live = download && liveDownload(download);
  return <StatePill state={partState(part, live)} />;
}

/** What changes a Profile or which Titles have it. */
const PROFILE_CHANGES = ["config_applied", "want_added", "want_changed", "title_changed", "title_removed"];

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
    // starting or ending changes `scanning` and `last_scan`.
    (change) =>
      (change.kind === "event" &&
        ["config_applied", "title_removed", "want_added", "want_changed", "tag_added", "tag_removed"].includes(change.event.name)) ||
      (change.kind === "nudge" && change.nudge.name === "scan"),
  );
}

/** The Library's Config item, as `settings_save` takes it back. */
export function useLibraryConfig() {
  return useLoad(
    "config_list:library",
    () => call<ConfigListOutput>("config_list", { kind: "library" }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
}

/** A Jellyfin or a Plex syncs watch data: only then do the Library's Never watched filter and Last watched sort exist (#2759, #2769). */
export function useWatchSync(): boolean {
  const applied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";
  const jellyfin = useLoad("config_list:jellyfin_sink", () => call<ConfigListOutput>("config_list", { kind: "jellyfin_sink" }), applied);
  const plex = useLoad("config_list:plex_server", () => call<ConfigListOutput>("config_list", { kind: "plex_server" }), applied);
  const syncs = (item: Item) => item.errors.length === 0 && (item.item as { sync_watch_data?: boolean } | undefined)?.sync_watch_data === true;
  return [jellyfin, plex].some((loaded) => loaded.status === "ready" && loaded.value.kinds.some((kind) => kind.items.some(syncs)));
}

/** An unknown path, or an item address whose id is malformed or names nothing; `back` is the list it would be in. */
export function NotFound({ back = { to: "/", label: "Library" } }: { back?: { to: string; label: string } }) {
  return (
    <section>
      <p className="form-page-back">
        <Link to={back.to}>← {back.label}</Link>
      </p>
      <PageHead title="Not found" />
    </section>
  );
}

/**
 * An operation's refusal, its whole message as text: a `?` is for a place with no room (design language rule 30). Its `hint`
 * is for agents. `children`: lines of `.error-message`, where the refusal is not one OperationError.
 */
/** `error` with `children`: its words, then what can be done about it. */
export function ErrorBox(props: { error: OperationError; children?: ReactNode } | { children: ReactNode }) {
  return (
    <div className="error-box" role="alert">
      {"error" in props && <p>{withCode(capitalized(shownError(props.error.message)))}</p>}
      {props.children}
    </div>
  );
}

/** A refusal that leads with its input's key, as `[key, words]`: `running: a length of time…`. */
export function fieldOf(error: OperationError | undefined): [string, string] | undefined {
  const match = error && /^([a-z_.]+): (.*)$/s.exec(error.message);
  return match?.[1] && match[2] ? [match[1], match[2]] : undefined;
}

/** A refusal's words, and its message behind Help when the words are not it. */
export function ErrorWords({ error }: { error: OperationError }) {
  const words = errorWords(error);
  const message = shownError(error.message);
  return (
    <>
      {withCode(words)}
      <Help text={words.toLowerCase() === message.toLowerCase() ? undefined : withCode(message)} about={words} />
    </>
  );
}

/** Server text's `code` spans (a doc comment's, a refusal's) in code font, never as backticks (#2222). */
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

/** A turning ring. `label` names what runs, where no word beside it does. */
export function Spinner({ label }: { label?: string }) {
  return label ? <span className="spinner" role="status" aria-label={label} /> : <span className="spinner" aria-hidden="true" />;
}

/** A state in its word and color (states.ts), or what `jobWord` or `titleState` says of a thing; `label` where the page has a narrower word. */
export function StatePill({ state, label, to }: { state: State | Said; label?: string; to?: string }) {
  const { word, tone } = typeof state === "string" ? STATES[state] : state;
  const className = pillClass(tone);
  return to ? (
    <Link to={to} className={className}>
      {label ?? word}
    </Link>
  ) : (
    <span className={className}>{label ?? word}</span>
  );
}

/**
 * A Config item's mark when the running process leaves it out, on every row that lists one. It
 * brings its own space: it follows a name or a state word, never flush against it (#2117).
 */
export function ItemTrouble({ file }: { file: Pick<Item, "item" | "errors"> }) {
  const word = itemTroubleWord(file);
  if (!word) return null;
  const why = file.errors.map((error) => (error.field ? `${error.field}: ${error.message}` : error.message)).join("; ");
  return (
    <>
      {" "}
      <span className="pill pill-trouble">{word}</span>
      {why && <Help text={why} about={word} />}
    </>
  );
}

/**
 * A Want's last and next search, or match while unmatched, as `dt`/`dd` rows: its card and its
 * page both draw them here, so they read one time (#2224). `missed`: a line each under the last; the card
 * passes none, so it shows no miss lines.
 */
export function AttemptFacts({ want, missed = [] }: { want: WantDetail; missed?: ReactNode[] }) {
  const tried = want.matched ? "search" : "match";
  const attempt = want.last_attempt;
  // The server dates a matched attempt at `searched_at`; a canceled Want has `searched_at` and no attempt.
  const last = attempt?.at ?? want.searched_at;
  const next = want.matched ? want.search_at : want.match_at;
  const quiet = attempt?.outcome === "shadowed" || (want.state === "available" && attempt?.outcome === "nothing_found_yet");
  const said = attempt && !quiet ? attempt : undefined;
  const when = <Joined parts={[last ? <When at={last} /> : "Never", ...(said ? [<AttemptWord outcome={said.outcome} />] : [])]} />;
  return (
    <>
      {(last || want.matched) && (
        <>
          <dt>Last {tried}</dt>
          {missed.length > 0 ? (
            <dd className="lines">
              <span>{when}</span>
              {missed}
            </dd>
          ) : (
            <dd>{when}</dd>
          )}
        </>
      )}
      {next && (
        <>
          <dt>Next {tried}</dt>
          <dd>
            {want.not_searched === "quota_spent" ? (
              <QuotaSpent resetsAt={next} />
            ) : want.not_searched === "rate_limited" ? (
              <Waiting until={next} />
            ) : (
              <When at={next} due />
            )}
          </dd>
        </>
      )}
    </>
  );
}

/** A last search's or match try's word, with its tip when it has one. The mark is held to the last word, which wraps with it (#2455). */
export function AttemptWord({ outcome }: { outcome: AttemptOutcome }) {
  const word = ATTEMPT_OUTCOME_LABEL[outcome];
  const tip = `attempt.${outcome}`;
  if (!tipText(tip)) return word;
  const last = word.lastIndexOf(" ") + 1;
  return (
    <>
      {word.slice(0, last)}
      <span className="nowrap">
        {word.slice(last)}
        <Help tip={tip} about={word} />
      </span>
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

/** A Media path's panel in Settings > Storage. */
export const mediaPathPage = (media_path: MediaPathId) => `/settings/storage?media_path=${encodeURIComponent(media_path)}`;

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

/** A Title's Tags; `onRemove` adds a button to each, `pending` grays the ones being saved. */
export function Tags(props: {
  tags: string[];
  onRemove?: (tag: string) => void;
  pending?: string[];
  fixed?: string[];
  /** Each Tag's hint, `tag.<name>` in hints.ts, where it has one. */
  tipped?: boolean;
}) {
  const { tags, onRemove, pending = [], fixed = [], tipped = false } = props;
  if (tags.length === 0) return <p className="muted">No Tags</p>;
  return (
    <ul className="tags">
      {tags.map((tag) => (
        <li key={tag} className={["tag", pending.includes(tag) && "pending", onRemove && fixed.includes(tag) && "fixed"].filter(Boolean).join(" ")}>
          {tag}
          {tipped && <Help tip={`tag.${tag}`} about={tag} />}
          {onRemove && !fixed.includes(tag) && (
            <AskDelete
              what={`Tag ${tag}`}
              word="Remove"
              onDelete={() => onRemove(tag)}
              button={(ask) => (
                <button type="button" className="link" aria-label={`Remove Tag ${tag}`} onClick={ask}>
                  ×
                </button>
              )}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

/** The metadata source's poster; an empty graphite cover when there is none or it fails (#2023). */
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
 * A Release's name, on every page. It wraps only after `.`, `-` or `_` (#2019); a piece longer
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
 * longest folder name (#2190).
 */
export function PathName({ path }: { path: string }) {
  return (
    <code className="path">
      {path.split(/(?<=\/)/).map((piece, at) => (
        <Fragment key={at}>
          {at > 0 && <wbr />}
          <span>{piece}</span>
        </Fragment>
      ))}
    </code>
  );
}

/** Past MAX_FRAMES: `held` and `fetching` are shares of the whole. */
export function Bar({ held, fetching }: { held: number; fetching: number }) {
  return (
    <div className="bar" data-mark="track" aria-hidden="true">
      <div className="bar-fill" data-mark="held" style={{ width: `${held * 100}%` }} />
      {fetching > 0 && <div className="bar-fill fetching" data-mark="fetching" style={{ width: `${Math.min(fetching, 1 - held) * 100}%` }} />}
    </div>
  );
}

/** One cell per frame; `done` is how far the fetching frames are filled, when known. */
export function Frames({ frames, done }: { frames: Frame[]; done?: number }) {
  return (
    <span className="frames" data-mark="track" aria-hidden="true">
      {frames.map((frame, at) => (
        <i
          key={at}
          className={`frame-${frame}`}
          data-mark={frame}
          style={frame === "fetching" && done !== undefined ? ({ "--done": `${done * 100}%` } as CSSProperties) : undefined}
        />
      ))}
    </span>
  );
}

