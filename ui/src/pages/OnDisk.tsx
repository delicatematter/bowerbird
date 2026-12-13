import { Fragment, useEffect, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { Ago, Empty, ErrorBox, Loading, Pager, announceChange, toOperationError, useAction, useLoad, useMediaPaths } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { type LiveMessage, onChange } from "../live";
import { Candidates } from "../pick";
import { Link, navigate, useLocation } from "../router";
import type {
  Kind,
  LibraryAdoptOutput,
  LibraryUnmatchedOutput,
  MatchAttempt,
  MatchAttemptListOutput,
  MediaPathHeld,
  MediaPathListOutput,
  MediaPathStatus,
  ScanRefusal,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
  Unmatched,
} from "../types";
import { KIND_LABEL, UNMATCHABLE_SHORT, isShow, scanNews, scanWords, sizeLabel, timeLabel, tookLabel, whenLabel } from "../words";
import { loadSchedules, schedulesChanged } from "./Schedules";

const KINDS: Kind[] = ["film", "show", "daily_show", "anime"];

/** Only a video file can be said to be a film or an episode; the rest can only be ignored. */
const IDENTIFIABLE: Unmatchable[] = [
  "no_title",
  "no_year",
  "extra_video",
  "no_episode",
  "no_show_folder",
  "auto_adopt_off",
];

const PICKS_PAGE = 20;

export const unmatchedChanged = (change: LiveMessage) =>
  change.kind === "event" && ["library_scanned", "library_adopted", "library_ignored", "library_unignored"].includes(change.event.name);

const FILES_PAGE = 50;

/** The counts come whatever the filters, so one row is enough for them. */
function loadUnmatchedCounts() {
  return call<LibraryUnmatchedOutput>("library_unmatched", { limit: 1 });
}

// A match or a pick writes title_changed; a scan adds more to fill in.
export const picksChanged = (change: LiveMessage) =>
  change.kind === "event" &&
  ["title_changed", "title_removed", "want_added", "library_scanned", "library_adopted"].includes(change.event.name);

export function loadPicks(page: number, limit = PICKS_PAGE) {
  return call<MatchAttemptListOutput>("match_attempt_list", { needs_pick: true, offset: page * limit, limit });
}

/**
 * Films and shows taken in from disk the metadata source found nothing for. Not those whose
 * lookup failed: the worker asks again about those soon, and a person cannot help.
 */
export function loadNotFound(page: number, limit = PICKS_PAGE) {
  return call<MatchAttemptListOutput>("match_attempt_list", { not_found: true, offset: page * limit, limit });
}

/** What waits on a person here: files not recognised, films or shows to pick for, and those not found. */
export function useOnDiskWaiting(): { files: number; picks: number; notFound: number } {
  const unmatched = useLoad("library_unmatched:count", loadUnmatchedCounts, unmatchedChanged);
  const picks = useLoad("match_attempt_list:count", () => loadPicks(0, 1), picksChanged);
  const notFound = useLoad("match_attempt_list:not_found_count", () => loadNotFound(0, 1), picksChanged);
  return {
    // A file whose Title was removed is there on purpose: nobody needs to say what it is.
    files: unmatched.status === "ready" ? unmatched.value.waiting : 0,
    picks: picks.status === "ready" ? picks.value.total : 0,
    notFound: notFound.status === "ready" ? notFound.value.total : 0,
  };
}

/** "All recognised" only once a scan has looked at something. */
type Looked = "no_media_path" | "not_scanned" | "scanned";

function looked(media_paths: MediaPathListOutput): Looked {
  const all = Object.values(media_paths.media_paths);
  if (all.length === 0) return "no_media_path";
  return all.some((media_path) => media_path.last_scan) ? "scanned" : "not_scanned";
}

/** The places on disk: scanning them, what needs a pick or was not found, and what the last scans could not place. */
export function OnDisk() {
  const { files, picks, notFound } = useOnDiskWaiting();
  const media_paths = useMediaPaths();
  const seen = media_paths.status === "ready" ? looked(media_paths.value) : undefined;
  const counts = [
    picks > 0 && `${picks} to pick`,
    notFound > 0 && `${notFound} not found`,
    // None is said once, by the section's "All recognised".
    seen === "scanned" && files > 0 && `${files} not recognised`,
  ].filter(Boolean);
  return (
    <section>
      <div className="page-head">
        <h1>On disk</h1>
        {counts.length > 0 && <span className="count">{counts.join(" · ")}</span>}
      </div>
      {seen === "no_media_path" ? (
        <Empty title="No Media path">
          <Link to="/settings/library">Library</Link>
        </Empty>
      ) : (
        <Scans />
      )}
      <Picks />
      <NotFound />
      {(seen === "scanned" || seen === "not_scanned") && (
        <>
          <h2 className="section-title">Not recognised</h2>
          {seen === "not_scanned" ? <Empty title="Not scanned" /> : <Unrecognised />}
        </>
      )}
    </section>
  );
}

/** What the last scans could not place, a page at a time, by place and reason. */
function Unrecognised() {
  const { query } = useLocation();
  const media_path = query.get("media_path") ?? "";
  const reason = (query.get("reason") ?? "") as Unmatchable | "";
  const page = Math.max(0, Number(query.get("files") ?? 1) - 1) || 0;
  const loaded = useLoad(
    `library_unmatched:${media_path}:${reason}:${page}`,
    () =>
      call<LibraryUnmatchedOutput>("library_unmatched", {
        media_path_id: media_path || undefined,
        reasons: reason ? [reason] : [],
        offset: page * FILES_PAGE,
        limit: FILES_PAGE,
      }),
    unmatchedChanged,
  );
  // Ignoring or adopting the last row of a later page empties it: go to the page now last.
  const pages = loaded.status === "ready" ? Math.ceil(loaded.value.total / FILES_PAGE) : 0;
  useEffect(() => {
    if (loaded.status === "ready" && page > 0 && page >= pages) filter("files", pages <= 1 ? "" : String(pages));
  }, [loaded.status, page, pages]);
  /** Another filter starts again at the first page. */
  function filter(name: "media_path" | "reason" | "files", value: string) {
    const next = new URLSearchParams(query);
    if (name !== "files") next.delete("files");
    if (value) next.set(name, value);
    else next.delete(name);
    const search = next.toString();
    navigate(search ? `/settings/disk?${search}` : "/settings/disk");
  }
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items, media_paths, reasons } = loaded.value;
  if (Object.keys(media_paths).length === 0) return <Empty title="All recognised" />;
  const mediaPathIds = Object.keys(media_paths);
  // A filter whose rows are all gone keeps its option, or nothing on the page could clear it.
  const places = [...new Set([...mediaPathIds, ...(media_path ? [media_path] : [])])];
  const counted = [
    ...new Set([...(Object.keys(reasons) as Unmatchable[]).filter((r) => (reasons[r] ?? 0) > 0), ...(reason ? [reason] : [])]),
  ];
  const byPlace = places.length > 1 || !!media_path;
  const byReason = counted.length > 1 || !!reason;
  // The page head counts them; each filter's options count their own.
  return (
    <div className="panel">
      {(byPlace || byReason) && (
        <div className="panel-head">
          <div className="toolbar">
            {byPlace && (
              <select aria-label="Place" value={media_path} onChange={(e) => filter("media_path", e.target.value)}>
                <option value="">Every place</option>
                {places.map((id) => (
                  <option key={id} value={id}>
                    {id} ({media_paths[id] ?? 0})
                  </option>
                ))}
              </select>
            )}
            {byReason && (
              <select aria-label="Reason" value={reason} onChange={(e) => filter("reason", e.target.value)}>
                <option value="">Every reason</option>
                {counted.map((r) => (
                  <option key={r} value={r}>
                    {UNMATCHABLE_SHORT[r]} ({reasons[r] ?? 0})
                  </option>
                ))}
              </select>
            )}
          </div>
        </div>
      )}
      {items.length === 0 ? (
        <p className="muted">
          None here.{" "}
          {(media_path || reason) && (
            <Link to="/settings/disk">Show every file</Link>
          )}
        </p>
      ) : (
        <ul className="disk-files">
          {items.map((file) => (
            <FileRow
              key={`${file.media_path_id}/${file.path}`}
              mediaPathId={file.media_path_id}
              file={file}
              showMediaPath={mediaPathIds.length > 1}
            />
          ))}
        </ul>
      )}
      <Pager path="/settings/disk" param="files" page={page} pages={pages} />
    </div>
  );
}

/** Films and shows taken in from disk whose name fits several in the catalogue. */
function Picks() {
  const { notFound } = useOnDiskWaiting();
  const { query } = useLocation();
  const page = Math.max(0, Number(query.get("page") ?? 1) - 1) || 0;
  const loaded = useLoad(`match_attempt_list:${page}`, () => loadPicks(page), picksChanged);
  // Picking the last row of a later page empties it: go to the page that is now last.
  const pages = loaded.status === "ready" ? Math.ceil(loaded.value.total / PICKS_PAGE) : 0;
  useEffect(() => {
    if (loaded.status === "ready" && page > 0 && page >= pages) {
      const next = new URLSearchParams(query);
      if (pages <= 1) next.delete("page");
      else next.set("page", String(pages));
      const search = next.toString();
      navigate(search ? `/settings/disk?${search}` : "/settings/disk");
    }
  }, [loaded.status, page, pages]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items: attempts, total, adopted_waiting: waiting, adopted_needs_pick: picks } = loaded.value;
  const details = waiting - picks - notFound;
  return (
    <>
      {details > 0 && (
        <p className="muted" role="status">
          {details} waiting for details
        </p>
      )}
      {total > 0 && (
        <div className="panel">
          <div className="panel-head">
            <h2>To pick</h2>
            <span className="muted">{total}</span>
          </div>
          <ul className="disk-files picks">
            {attempts.map((attempt) => (
              <PickRow key={attempt.title_id} attempt={attempt} />
            ))}
          </ul>
          <Pager path="/settings/disk" page={page} pages={pages} />
        </div>
      )}
    </>
  );
}

const NOT_FOUND_SHOWN = 100;

/** Films and shows taken in from disk whose details the metadata source does not have under that name. */
function NotFound() {
  const loaded = useLoad("match_attempt_list:not_found", () => loadNotFound(0, NOT_FOUND_SHOWN), picksChanged);
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items: attempts, total } = loaded.value;
  if (total === 0) return null;
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Not found</h2>
        <span className="muted">{total}</span>
      </div>
      <ul className="disk-files picks">
        {attempts.map((attempt) => (
          <PickRow key={attempt.title_id} attempt={attempt} />
        ))}
      </ul>
      {total > attempts.length && (
        <p className="muted">{total - attempts.length} more</p>
      )}
    </div>
  );
}

/** The folder a Title's file names: a film's or show's own folder, or the file at a Media path's top. */
function folderOf(path: string): string {
  return path.split("/")[0] ?? path;
}

function PickRow({ attempt }: { attempt: MatchAttempt }) {
  const read = `${attempt.name}${attempt.year != null ? ` (${attempt.year})` : ""}`;
  return (
    <li className="disk-file">
      <AttemptPick
        attempt={attempt}
        head={
          <span>
            {attempt.file ? <code>{folderOf(attempt.file.path)}</code> : <b>{read}</b>}
            <span className="cell-note">
              {attempt.file && `${attempt.file.media_path_id} · `}read as {read} · {KIND_LABEL[attempt.kind]}
            </span>
          </span>
        }
      />
    </li>
  );
}

/**
 * Pick the match of a Title taken in from disk: from the attempt's candidates, or a search.
 * Picking calls `title_refresh`, whose `title_changed` takes the Title off every list.
 */
export function AttemptPick({ attempt, head }: { attempt: MatchAttempt; head: ReactNode }) {
  const [searching, setSearching] = useState(false);
  const pick = useAction();
  const [picked, setPicked] = useState<TitleMetadata>();
  const choose = (title: TitleMetadata) => {
    setPicked(title);
    pick.run(() => call("title_refresh", { title_id: attempt.title_id, ...title.ids }));
  };
  const filling = pick.pending || (picked !== undefined && !pick.error);
  const some = attempt.candidates.length > 0;
  return (
    <>
      <div className="disk-file-head">
        {head}
        {!searching && !filling && (
          <span className="disk-file-actions">
            <button type="button" className={some ? undefined : "primary"} onClick={() => setSearching(true)}>
              {some ? "Search for another…" : "Search…"}
            </button>
          </span>
        )}
      </div>
      {filling ? (
        <p className="muted" role="status">
          Filling in {picked?.name}
          {picked?.year != null && ` (${picked.year})`}…
        </p>
      ) : searching ? (
        <TitleSearch
          kinds={[attempt.kind]}
          first={{ kind: attempt.kind, name: attempt.name, year: attempt.year?.toString() ?? "" }}
          prompt="Pick one"
          onPick={choose}
          onBack={() => setSearching(false)}
        />
      ) : (
        some && (
          <>
            {attempt.not_found && <p className="muted">Close matches</p>}
            <Candidates found={attempt.candidates.map((title) => ({ title, known: null }))} onPick={choose} />
          </>
        )
      )}
      {pick.error && <ErrorBox error={pick.error} />}
    </>
  );
}

type Running = Record<string, boolean>;

/** Which Media paths are being scanned, from the Live stream's `scan` nudges. */
export function useScanning(): Running {
  const [running, setRunning] = useState<Running>({});
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "nudge" && change.nudge.name === "scan") {
          const { media_path_id, running: now } = change.nudge;
          setRunning((before) => ({ ...before, [media_path_id]: now }));
        }
      }),
    [],
  );
  return running;
}

/** A Media path's scan: running, refused, or what the last one found. */
export function ScanState({ media_path, running }: { media_path: MediaPathStatus; running: boolean }) {
  const last = media_path.last_scan;
  if (running) return <span className="pill pill-busy">Scanning…</span>;
  if (media_path.refused) {
    return (
      <span className="trouble">
        Scan refused <Ago at={media_path.refused.at} />
      </span>
    );
  }
  if (!last) return <span className="muted">Not scanned</span>;
  return (
    <>
      {scanWords(last)}{" "}
      <span className="muted">
        · scanned <Ago at={last.at} />
      </span>
    </>
  );
}

function Scans() {
  const media_paths = useMediaPaths();
  const running = useScanning();
  const scan = useAction();
  const start = (mediaPathId?: string, confirmGone = false) =>
    scan.run(() =>
      call("library_scan", { ...(mediaPathId ? { media_path_id: mediaPathId } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }),
    );
  if (media_paths.status === "loading") return <Loading />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const ids = Object.keys(media_paths.value.media_paths);
  // A refusal shows beside its place; the call's error would only repeat it.
  const anyRefused = ids.some((id) => media_paths.value.media_paths[id]?.refused);
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Scan</h2>
        <button type="button" className="primary" disabled={scan.pending} onClick={() => start()}>
          {scan.pending ? "Scanning…" : "Scan everything"}
        </button>
      </div>
      <ScanSchedule />
      <table className="data stack disk-media-paths">
        <thead>
          <tr>
            <th>Media path</th>
            <th className="num">Titles</th>
            <th className="num">Files</th>
            <th className="num">Size</th>
            <th className="num">Free</th>
            <th>Last scan</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {ids.map((id) => {
            const media_path = media_paths.value.media_paths[id];
            if (!media_path) return null;
            const refused = running[id] ? undefined : media_path.refused;
            return (
              <Fragment key={id}>
                <tr>
                  <td>
                    <b>{id}</b>
                    <code className="cell-note">{media_path.path}</code>
                  </td>
                  <HeldCells held={media_path.held} />
                  <td className="num" data-label="Free">
                    {media_path.free_bytes != null && media_path.total_bytes != null && (
                      <>
                        {sizeLabel(media_path.free_bytes)} <span className="muted">of {sizeLabel(media_path.total_bytes)}</span>
                      </>
                    )}
                  </td>
                  <td data-label="Last scan" role="status">
                    <LastScanCell media_path={media_path} running={!!running[id]} />
                  </td>
                  <td>
                    <button type="button" disabled={scan.pending || running[id]} onClick={() => start(id)}>
                      Scan
                    </button>
                  </td>
                </tr>
                {refused && (
                  <tr>
                    <td colSpan={7}>
                      <Refused
                        media_path={media_path}
                        refused={refused}
                        busy={scan.pending}
                        onScanAnyway={() => start(id, true)}
                      />
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
        {ids.length > 1 && (
          <tfoot>
            <tr>
              <td>
                <b>Total</b>
              </td>
              <HeldCells held={media_paths.value.held} />
              <td />
              <td />
              <td />
            </tr>
          </tfoot>
        )}
      </table>
      {scan.error && !anyRefused && <ErrorBox error={scan.error} />}
    </div>
  );
}

/** When and how fast; what the scan found only where it is news. */
function LastScanCell({ media_path, running }: { media_path: MediaPathStatus; running: boolean }) {
  const last = media_path.last_scan;
  if (running || media_path.refused || !last) return <ScanState media_path={media_path} running={running} />;
  const news = scanNews(last);
  return (
    <>
      <Ago at={last.at} /> <span className="muted">in {tookLabel(last.seconds)}</span>
      {news && <span className="cell-note">{news}</span>}
    </>
  );
}

function HeldCells({ held }: { held: MediaPathHeld }) {
  return (
    <>
      <td className="num" data-label="Titles">
        {held.titles}
      </td>
      <td className="num" data-label="Files">
        {held.files}
      </td>
      <td className="num" data-label="Size">
        {sizeLabel(held.bytes)}
      </td>
    </>
  );
}

/** `library_scan`'s Schedule: how often and when next, or Off. */
function ScanSchedule() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  return (
    <dl className="fields">
      <dt>Schedule</dt>
      <dd>
        <Link to="/settings/schedules">{scan.on ? whenLabel(scan.when) : "Off"}</Link>
        {scan.next_run_at && (
          <span className="muted">
            {" "}
            · next <time dateTime={scan.next_run_at}>{timeLabel(scan.next_run_at)}</time>
          </span>
        )}
      </dd>
    </dl>
  );
}

/** Why the latest scan of a place changed nothing there, and what to do about it. */
function Refused(props: { media_path: MediaPathStatus; refused: ScanRefusal; busy: boolean; onScanAnyway: () => void }) {
  const { media_path, refused, busy, onScanAnyway } = props;
  const confirm = useConfirm();
  const overridable = refused.cause === "too_many_gone" || refused.cause === "empty";
  const what: Record<ScanRefusal["cause"], ReactNode> = {
    too_many_gone: (
      <>
        {refused.gone} of {refused.recorded} files missing, limit {refused.max_gone_percent}%
      </>
    ),
    empty: <>Empty, {refused.recorded} files recorded</>,
    missing: (
      <>
        Folder missing: <code>{media_path.path}</code>
      </>
    ),
    unreadable: (
      <>
        Unreadable: <code>{media_path.path}</code>: {refused.reason}
      </>
    ),
    overlap: <>Overlap: {refused.reason}</>,
    failed: <>Failed: {refused.reason}</>,
  };
  return (
    <div className="disk-media-path-refused" role="alert">
      <p>
        {what[refused.cause]}
        {media_path.last_scan && (
          <span className="muted">
            {" "}
            · last good scan <Ago at={media_path.last_scan.at} />
          </span>
        )}
      </p>
      {overridable &&
        (confirm.asking ? (
          <Confirm back="Back" busy={busy} onBack={confirm.back}>
            Mark {refused.gone} files gone? Each raises a File gone Warning.{" "}
            <button type="button" className="danger" disabled={busy} onClick={onScanAnyway}>
              {busy ? "Scanning…" : "Mark them gone"}
            </button>
          </Confirm>
        ) : (
          <p>
            <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
              Scan anyway…
            </button>
          </p>
        ))}
    </div>
  );
}

/** One file or folder the scan left alone, and what a person can say about it. */
function FileRow({ mediaPathId, file, showMediaPath }: { mediaPathId: string; file: Unmatched; showMediaPath?: boolean }) {
  const [identifying, setIdentifying] = useState(false);
  const confirm = useConfirm();
  const ignore = useAction();
  const identifiable = IDENTIFIABLE.includes(file.reason);
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{file.path}</code>
          <span className="cell-note">
            {showMediaPath && `${mediaPathId} · `}
            {UNMATCHABLE_SHORT[file.reason]}
          </span>
        </span>
        {!identifying && !confirm.asking && (
          <span className="disk-file-actions">
            {identifiable && (
              <button type="button" className="primary" onClick={() => setIdentifying(true)}>
                Say what it is…
              </button>
            )}
            <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
              Ignore…
            </button>
          </span>
        )}
      </div>
      {confirm.asking && (
        <Confirm back="Back" busy={ignore.pending} onBack={confirm.back}>
          Ignore it for good? Nothing on disk changes.{" "}
          <button
            type="button"
            className="danger"
            disabled={ignore.pending}
            onClick={() => ignore.run(() => call("library_ignore", { media_path_id: mediaPathId, path: file.path }))}
          >
            {ignore.pending ? "Ignoring…" : "Ignore it"}
          </button>
        </Confirm>
      )}
      {ignore.error && <ErrorBox error={ignore.error} />}
      {identifying && <Identify mediaPathId={mediaPathId} file={file} onBack={() => setIdentifying(false)} />}
    </li>
  );
}

/** A name and year to search by, from what the path says before release words begin. */
export function guess(path: string): { name: string; year: string; kind: Kind } {
  const parts = path.split("/");
  const file = (parts[parts.length - 1] ?? "").replace(/\.[^.]+$/, "");
  const episode = /\bS\d{1,2}E\d{1,3}\b|\b\d{1,2}x\d{2}\b/i.test(file);
  // A folder with a year in it names the film; otherwise the file is the better clue.
  const folder = parts.length > 1 ? (parts[0] ?? "") : "";
  const words = (/\b(19|20)\d\d\b/.test(folder) ? folder : file).replace(/[._]+/g, " ");
  const year = /\b(19\d\d|20\d\d)\b/.exec(words)?.[1] ?? "";
  const cut = words.search(/[([]|\b(19|20)\d\d\b|\b(480|576|720|1080|2160)p\b|\bS\d{1,2}E\d{1,3}\b|\bseason\b/i);
  const name = (cut > 0 ? words.slice(0, cut) : words).trim();
  return { name, year, kind: episode ? "show" : "film" };
}

/** Search the catalogue as on the add page, searching at once for the first guess, and pick. */
export function TitleSearch(props: {
  kinds: Kind[];
  first: { kind: Kind; name: string; year: string };
  prompt: string;
  onPick: (title: TitleMetadata) => void;
  onBack: () => void;
  /** Hides the results while a pick is being taken. */
  busy?: boolean;
  /** Kept on screen between the search and its results, given the Kind searched for. */
  extra?: (kind: Kind) => ReactNode;
}) {
  const { kinds, first, prompt, onPick, onBack, busy, extra } = props;
  const [kind, setKind] = useState<Kind>(first.kind);
  const [name, setName] = useState(first.name);
  const [year, setYear] = useState(first.year);
  const [results, setResults] = useState<TitleSearchOutput["titles"]>();
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<OperationError>();
  const typedYear = /^\d{4}$/.test(year.trim()) ? Number(year.trim()) : undefined;

  const search = (event?: FormEvent) => {
    event?.preventDefault();
    if (!name.trim()) return;
    setSearching(true);
    setError(undefined);
    setResults(undefined);
    call<TitleSearchOutput>("title_search", { kind, name: name.trim(), year: typedYear })
      .then((found) => setResults(found.titles))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setSearching(false));
  };
  useEffect(() => search(), []);

  return (
    <div className="identify">
      <form className="toolbar" onSubmit={search}>
        {kinds.length > 1 && (
          <div className="segmented" role="group" aria-label="Kind">
            {kinds.map((k) => (
              <button key={k} type="button" className={kind === k ? "on" : undefined} onClick={() => setKind(k)}>
                {KIND_LABEL[k]}
              </button>
            ))}
          </div>
        )}
        <input
          type="search"
          aria-label="Name"
          placeholder={`${KIND_LABEL[kind]} name`}
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <input
          className="year"
          inputMode="numeric"
          aria-label="Year"
          placeholder="Year"
          value={year}
          onChange={(event) => setYear(event.target.value)}
        />
        <button type="submit" disabled={!name.trim() || searching}>
          Search
        </button>
        <button type="button" className="link" onClick={onBack}>
          Back
        </button>
      </form>
      {extra?.(kind)}
      {(searching || busy) && <Loading />}
      {error && <ErrorBox error={error} />}
      {results && results.length === 0 && <p className="muted">Nothing found</p>}
      {results && results.length > 0 && !busy && (
        <>
          <p className="muted">{prompt}</p>
          <Candidates found={results} onPick={onPick} />
        </>
      )}
    </div>
  );
}

/** Search, pick, and the file is adopted as that film or show. */
function Identify({ mediaPathId, file, onBack }: { mediaPathId: string; file: Unmatched; onBack: () => void }) {
  const [season, setSeason] = useState("");
  const [episode, setEpisode] = useState("");
  const [error, setError] = useState<OperationError>();
  const [adopting, setAdopting] = useState(false);

  const numbered = /^\d+$/.test(season.trim()) && /^\d+$/.test(episode.trim());
  const adopt = (title: TitleMetadata) => {
    setAdopting(true);
    setError(undefined);
    call<LibraryAdoptOutput>("library_adopt", {
      media_path_id: mediaPathId,
      path: file.path,
      kind: title.kind,
      name: title.name,
      year: title.year ?? undefined,
      ids: title.ids,
      episode: isShow(title.kind) && numbered ? { season: Number(season), number: Number(episode) } : undefined,
    })
      .then(async (adopted) => {
        // The poster and Tags; the file is in the library either way.
        const { tmdb_id, tvdb_id, imdb_id } = adopted.title.ids;
        if (tmdb_id != null || tvdb_id != null || imdb_id != null) {
          await call("title_refresh", { title_id: adopted.title.id }).catch(() => undefined);
        }
        announceChange();
      })
      .catch((e: unknown) => {
        setError(toOperationError(e));
        setAdopting(false);
      });
  };

  return (
    <>
      <TitleSearch
        kinds={KINDS}
        first={guess(file.path)}
        prompt="Pick one"
        onPick={adopt}
        onBack={onBack}
        busy={adopting}
        extra={(kind) =>
          isShow(kind) && (
            <p className="toolbar">
              <span className="muted">Episode</span>
              <input
                className="year"
                inputMode="numeric"
                aria-label="Season"
                placeholder="Season"
                value={season}
                onChange={(e) => setSeason(e.target.value)}
              />
              <input
                className="year"
                inputMode="numeric"
                aria-label="Episode"
                placeholder="Episode"
                value={episode}
                onChange={(e) => setEpisode(e.target.value)}
              />
            </p>
          )
        }
      />
      {error && <ErrorBox error={error} />}
    </>
  );
}
