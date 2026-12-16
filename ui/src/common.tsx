import { Fragment, useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "./api";
import type { Frame } from "./frames";
import { type LiveMessage, emit, liveDownload, onChange, useNow } from "./live";
import { Link, useLocation } from "./router";
import type {
  ConfigListOutput,
  DownloadProgress,
  Kind,
  DatedPart,
  PartState,
  ProfileListOutput,
  MediaPathId,
  MediaPathListOutput,
  WantDetail,
  WantState,
} from "./types";
import {
  kindWord,
  partWord,
  wantLine,
  WANT_STATE_HELP,
  WANT_STATE_LABEL,
  agoLabel,
  clientSays,
  downloadWord,
  downloadWords,
  type DownloadWordOf,
  errorWords,
  reportAgeLabel,
  timeLabel,
  pillClass,
  tone,
} from "./words";
import { Help } from "./help";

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

/** Joins a read of `key` started at or after `since`; an older one may miss the change. */
function shared<T>(key: string, load: () => Promise<T>, since: number): Promise<T> {
  const known = reading.get(key);
  if (known && known.started >= since) return known.read as Promise<T>;
  const read = load().finally(() => {
    if (reading.get(key)?.read === read) reading.delete(key);
  });
  reading.set(key, { started: Date.now(), read });
  return read;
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
    const run = (quiet: boolean, since = Date.now()) => {
      if (inFlight) {
        again = true;
        return;
      }
      inFlight = true;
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
          }
        });
    };
    const reread = rereader((since) => run(true, since));
    run(cache.has(key));
    const off = onChange((change) => {
      const { refreshOn: touches, value } = latest.current;
      if (touches === false) return;
      if (change.kind === "reload" || (touches && value !== undefined && touches(change, value))) reread.soon();
    });
    return () => {
      current = false;
      reread.stop();
      off();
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
  const run = <T,>(work: () => Promise<T>, done?: (value: T) => void) => {
    setPending(true);
    setError(undefined);
    work()
      .then((value) => {
        done?.(value);
        announceChange();
      })
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setPending(false));
  };
  return { pending, error, run, clear: () => setError(undefined) };
}

/** "12 s ago", ticking; the full time on hover. */
export function Ago({ at }: { at: string }) {
  const now = useNow();
  return (
    <time dateTime={at} title={timeLabel(at)}>
      {agoLabel(at, now)}
    </time>
  );
}

/** Figures joined by " · ": a narrow window breaks the line between two, never inside one ("9 min left"). */
function Figures({ words }: { words: string[] }) {
  return words.map((word, i) => (
    <Fragment key={i}>
      {i > 0 && " · "}
      <span>{word}</span>
    </Fragment>
  ));
}

/** A running Download as the client last reported it, and its age once stale; or that it is queued. */
export function DownloadBar(props: { download: DownloadProgress; compact?: boolean }) {
  const { compact } = props;
  // Ticks each second, which also picks up the stream's newest copy.
  const now = useNow();
  const download = liveDownload(props.download);
  const queued = download.state === "queued";
  const { lead, rest } = downloadWords(download, now);
  const age = reportAgeLabel(download.reported_at, now);
  return (
    <div className={compact ? "download compact" : "download"}>
      <div
        className="bar"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(download.progress * 100)}
      >
        <div
          className={queued ? "bar-fill queued" : "bar-fill fetching"}
          style={{ width: `${download.progress * 100}%` }}
        />
      </div>
      <span className="download-words">
        <Figures words={lead} />
        <ClientWord download={download} />
        {age && (
          <>
            {" · "}
            <time dateTime={download.reported_at} title={timeLabel(download.reported_at)}>
              {age}
            </time>
          </>
        )}
      </span>
      {!compact && rest.length > 0 && (
        <span className="download-words download-rest">
          <Figures words={rest} />
        </span>
      )}
    </div>
  );
}

/** The client's own word for a Download, behind a question mark: never shown as its state. */
export function ClientWord({ download }: { download: DownloadWordOf & Pick<DownloadProgress, "message"> }) {
  if (!download.message || download.stopping) return null;
  return <Help text={clientSays(download.message)} about={downloadWord(download)} />;
}

export function PartPill({ part, download }: { part: DatedPart; download?: DownloadProgress }) {
  const live = download && liveDownload(download);
  return <StatePill state={part.state} label={partWord(part, live)} />;
}

/** What changes a Profile or which Titles have it. */
const PROFILE_CHANGES = ["config_applied", "want_added", "want_changed", "title_changed", "title_removed"];

/** The Profiles, which Titles have each, and the signed-in user's New Want Profile. */
export function useChoices(): Loaded<ProfileListOutput> {
  return useLoad(
    "profile_list",
    () => call<ProfileListOutput>("profile_list"),
    (change) => change.kind === "event" && PROFILE_CHANGES.includes(change.event.name),
  );
}

export function useMediaPaths() {
  return useLoad(
    "media_path_list",
    () => call<MediaPathListOutput>("media_path_list"),
    // A removed Title's files leave the totals, and come back when it is asked for again.
    (change) =>
      (change.kind === "event" && ["config_applied", "title_removed", "want_added", "want_changed"].includes(change.event.name)) ||
      (change.kind === "nudge" && change.nudge.name === "scan" && !change.nudge.running),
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

/** An unknown path, or an item address whose id is malformed or names nothing. */
export function NotFound() {
  return (
    <Empty title="Not found">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}

/** An operation's refusal in page words, the whole message behind the question mark; its `hint` is written for agents. */
export function ErrorBox({ error }: { error: OperationError }) {
  return (
    <div className="error-box" role="alert">
      <p className="error-message">
        <ErrorWords error={error} />
      </p>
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
  return (
    <>
      {words}
      <Help text={words.toLowerCase() === error.message.toLowerCase() ? undefined : error.message} about={words} />
    </>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <p className="empty-title">{title}</p>
      {children && <div className="empty-body">{children}</div>}
    </div>
  );
}

export function Loading() {
  return <p className="loading">Loading…</p>;
}

export function StatePill({ state, label, to }: { state: PartState | WantState; label: string; to?: string }) {
  const className = pillClass(tone(state));
  return to ? (
    <Link to={to} className={className}>
      {label}
    </Link>
  ) : (
    <span className={className}>{label}</span>
  );
}

export function WantPill({ state, to }: { state: WantState; to?: string }) {
  return (
    <>
      <StatePill state={state} label={WANT_STATE_LABEL[state]} to={to} />
      <Help text={WANT_STATE_HELP[state]} about={WANT_STATE_LABEL[state]} />
    </>
  );
}

/** A Want's second line under its word. The refused count links to the Want's page, which lists them; on that page it is plain text. Without `searched`, no last search: a card labels it apart. */
export function WantLine({ want, linked = true, searched = true }: { want: WantDetail; linked?: boolean; searched?: boolean }) {
  const now = useNow();
  const { words, refused } = wantLine(searched ? want : { ...want, searched_at: null }, now);
  if (words.length === 0 && refused === 0) return null;
  return (
    <span className="cell-note">
      {words.join(" · ")}
      {refused > 0 && (
        <>
          {words.length > 0 && " · "}
          {linked ? <Link to={`/wants/${want.id}`}>{refused} refused</Link> : `${refused} refused`}
        </>
      )}
    </span>
  );
}

/** A Media path's panel in Settings > Library. */
export const mediaPathPage = (media_path: MediaPathId) => `/settings/library?media_path=${encodeURIComponent(media_path)}`;

/** A Media path's Library tab. */
export const libraryTab = (media_path: MediaPathId) => `/?media_path=${encodeURIComponent(media_path)}`;

/** The read-only Media path a Want waits on, for a row with no Media path of its own. */
export function ReadOnlyMediaPathLink({ media_path }: { media_path?: MediaPathId | null }) {
  if (!media_path) return null;
  return (
    <>
      {" · "}
      <Link to={mediaPathPage(media_path)}>{media_path}</Link>
    </>
  );
}

export function KindTag({ kind }: { kind: Kind }) {
  return <span className="kind">{kindWord(kind)}</span>;
}

/** A Title's Tags; `onRemove` adds a button to each, `pending` grays the ones being saved. */
export function Tags(props: {
  tags: string[];
  onRemove?: (tag: string) => void;
  pending?: string[];
  fixed?: string[];
  help?: Record<string, { help: string }>;
}) {
  const { tags, onRemove, pending = [], fixed = [], help = {} } = props;
  if (tags.length === 0) return <p className="muted">No tags.</p>;
  return (
    <ul className="tags">
      {tags.map((tag) => (
        <li key={tag} className={pending.includes(tag) ? "tag pending" : "tag"}>
          {tag}
          {Object.hasOwn(help, tag) && <Help text={help[tag].help} about={tag} />}
          {onRemove && !fixed.includes(tag) && (
            <button type="button" className="link" aria-label={`Remove the tag ${tag}`} onClick={() => onRemove(tag)}>
              ×
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}

/** The metadata source's poster; the name drawn on graphite when there is none or it fails. */
export function Poster({ name, url, small }: { name: string; url?: string | null; small?: boolean }) {
  const [broken, setBroken] = useState(false);
  useEffect(() => setBroken(false), [url]);
  const className = small ? "poster poster-small" : "poster";
  if (url && !broken) {
    return (
      <img className={className} src={url} alt="" loading="lazy" onError={() => setBroken(true)} />
    );
  }
  return (
    <div className={`${className} drawn`} aria-hidden="true">
      <span>{name}</span>
    </div>
  );
}

/** Past MAX_FRAMES: `held` and `fetching` are shares of the whole. */
export function Bar({ held, fetching }: { held: number; fetching: number }) {
  return (
    <div className="bar" aria-hidden="true">
      <div className="bar-fill" style={{ width: `${held * 100}%` }} />
      {fetching > 0 && <div className="bar-fill fetching" style={{ width: `${Math.min(fetching, 1 - held) * 100}%` }} />}
    </div>
  );
}

/** One cell per frame; `done` is how far the fetching frames are filled, when known. */
export function Frames({ frames, labels, done }: { frames: Frame[]; labels?: string[]; done?: number }) {
  return (
    <span className="frames" aria-hidden="true">
      {frames.map((frame, at) => (
        <i
          key={at}
          className={`frame-${frame}`}
          style={frame === "fetching" && done !== undefined ? ({ "--done": `${done * 100}%` } as CSSProperties) : undefined}
        >
          {labels?.[at]}
        </i>
      ))}
    </span>
  );
}

/**
 * A name filter the address holds. Typing reaches the address after a pause, so not every keystroke
 * is a request; any other change to the address (Back, a link) types over it. The latest `write` is
 * called, so a filter changed during the pause is kept. `clear` empties the box without writing.
 */
export function useNameFilter(name: string, write: (name: string) => void) {
  const [typed, setTyped] = useState(name);
  const written = useRef(name);
  useEffect(() => {
    if (name === written.current) return;
    written.current = name;
    setTyped(name);
  }, [name]);
  const live = useRef({ name, write });
  live.current = { name, write };
  useEffect(() => {
    const timer = setTimeout(() => {
      const next = typed.trim();
      if (next === live.current.name) return;
      written.current = next;
      live.current.write(next);
    }, 250);
    return () => clearTimeout(timer);
  }, [typed]);
  const clear = () => {
    written.current = "";
    setTyped("");
  };
  return { typed, setTyped, clear };
}

// #1833: Wants, Warnings and Compare take `MoreOnScroll`, and `usePage` and `Pager` go.

/** The page the address names under `param`, counted from 0; a missing or bad one is the first. */
export function usePage(param = "page"): number {
  const { query } = useLocation();
  return Math.max(0, Number(query.get(param) ?? 1) - 1) || 0;
}

/**
 * Previous and next for a list read a page at a time; `page` counts from 0, the URL's from 1.
 * `param` names the page in the query, so two lists on one page page apart; the rest of the
 * query (a list's filters) is kept.
 */
export function Pager(props: {
  path: string;
  /** Writes the address in place of `path?query`, for one whose query has a bare key. */
  address?: (query: URLSearchParams) => string;
  page: number;
  pages: number;
  param?: string;
}) {
  const { path, address, page, pages, param = "page" } = props;
  const { query } = useLocation();
  if (pages <= 1) return null;
  const to = (index: number) => {
    const next = new URLSearchParams(query);
    if (index === 0) next.delete(param);
    else next.set(param, String(index + 1));
    if (address) return address(next);
    const search = next.toString();
    return search ? `${path}?${search}` : path;
  };
  return (
    <div className="more">
      {page > 0 && <Link to={to(page - 1)}>Previous</Link>}{" "}
      <span className="muted">
        Page {page + 1} of {pages}
      </span>{" "}
      {page + 1 < pages && <Link to={to(page + 1)}>Next</Link>}
    </div>
  );
}
