import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { Ago, Empty, ErrorBox, Loading, Pager, announceChange, toOperationError, useAction, useLoad } from "../common";
import { type LiveMessage, onChange } from "../live";
import { Candidates } from "../pick";
import { Link, navigate, useLocation } from "../router";
import type {
  Kind,
  LibraryAdoptOutput,
  LibraryUnmatchedOutput,
  MatchAttempt,
  MatchAttemptListOutput,
  RootListOutput,
  RootStatus,
  ScanRefusal,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
  Unmatched,
} from "../types";
import { KIND_LABEL, UNMATCHABLE_LABEL, UNMATCHABLE_SHORT, hoursLabel, isShow, scanWords } from "../words";

const KINDS: Kind[] = ["film", "show", "daily_show", "anime"];

/** Only a video file can be said to be a film or an episode; the rest can only be ignored. */
const IDENTIFIABLE: Unmatchable[] = [
  "no_title",
  "no_year",
  "extra_video",
  "no_episode",
  "no_show_folder",
  "auto_import_off",
];

const PICKS_PAGE = 20;

export const unmatchedChanged = (change: LiveMessage) =>
  change.kind === "event" && ["library_scanned", "library_adopted", "library_ignored"].includes(change.event.name);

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

/** The places on disk: scanning them, what needs a pick or was not found, and what the last scans could not place. */
export function OnDisk() {
  const { files, picks, notFound } = useOnDiskWaiting();
  return (
    <section>
      <div className="page-head">
        <h1>On disk</h1>
        <span className="count">
          {picks > 0 && `${picks} to pick · `}
          {notFound > 0 && `${notFound} not found · `}
          {files} not recognised
        </span>
      </div>
      <Scans />
      <Picks />
      <NotFound />
      <h2 className="section-title">Not recognised</h2>
      <Unrecognised />
    </section>
  );
}

/** What the last scans could not place, a page at a time, by place and reason. */
function Unrecognised() {
  const { query } = useLocation();
  const root = query.get("root") ?? "";
  const reason = (query.get("reason") ?? "") as Unmatchable | "";
  const page = Math.max(0, Number(query.get("files") ?? 1) - 1) || 0;
  const loaded = useLoad(
    `library_unmatched:${root}:${reason}:${page}`,
    () =>
      call<LibraryUnmatchedOutput>("library_unmatched", {
        root_id: root || undefined,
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
  function filter(name: "root" | "reason" | "files", value: string) {
    const next = new URLSearchParams(query);
    if (name !== "files") next.delete("files");
    if (value) next.set(name, value);
    else next.delete(name);
    const search = next.toString();
    navigate(search ? `/settings/disk?${search}` : "/settings/disk");
  }
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items, total, roots, reasons } = loaded.value;
  if (Object.keys(roots).length === 0) {
    return (
      <Empty title="Every file was recognised">
        Files the last scan could not place show here, so you can say what they are.
      </Empty>
    );
  }
  const rootIds = Object.keys(roots);
  // A filter whose rows are all gone keeps its option, or nothing on the page could clear it.
  const places = [...new Set([...rootIds, ...(root ? [root] : [])])];
  const counted = [
    ...new Set([...(Object.keys(reasons) as Unmatchable[]).filter((r) => (reasons[r] ?? 0) > 0), ...(reason ? [reason] : [])]),
  ];
  return (
    <div className="panel">
      <div className="panel-head">
        <div className="toolbar">
          {(places.length > 1 || root) && (
            <select aria-label="Place" value={root} onChange={(e) => filter("root", e.target.value)}>
              <option value="">Every place</option>
              {places.map((id) => (
                <option key={id} value={id}>
                  {id} ({roots[id] ?? 0})
                </option>
              ))}
            </select>
          )}
          {(counted.length > 1 || reason) && (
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
        <span className="muted">{total} not recognised</span>
      </div>
      {items.length === 0 ? (
        <p className="muted">
          None here.{" "}
          {(root || reason) && (
            <Link to="/settings/disk">Show every file</Link>
          )}
        </p>
      ) : (
        <ul className="disk-files">
          {items.map((file) => (
            <FileRow
              key={`${file.root_id}/${file.path}`}
              rootId={file.root_id}
              file={file}
              showRoot={rootIds.length > 1}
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
          {details === 1
            ? "1 film or show taken in from disk still waits for its poster and details"
            : `${details} films and shows taken in from disk still wait for their poster and details`}
          ; Bowerbird looks them up a few at a time.
        </p>
      )}
      {total > 0 && (
        <div className="panel">
          <div className="panel-head">
            <h2>Which one is it?</h2>
            <span className="muted">{total} to pick</span>
          </div>
          <p className="muted">
            Each name fits more than one film or show. Pick the right one and Bowerbird fills in the rest.
          </p>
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
        <h2>Details not found</h2>
        <span className="muted">{total} not found</span>
      </div>
      <p className="muted">
        The metadata source has nothing under these names, so they have no poster or details. Search under another name
        and pick the right one.
      </p>
      <ul className="disk-files picks">
        {attempts.map((attempt) => (
          <PickRow key={attempt.title_id} attempt={attempt} />
        ))}
      </ul>
      {total > attempts.length && (
        <p className="muted">And {total - attempts.length} more, shown once these are settled.</p>
      )}
    </div>
  );
}

/** The folder a Title's file names: a film's or show's own folder, or the file at a Root's top. */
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
              {attempt.file && `${attempt.file.root_id} · `}Read from the name: {read}, {KIND_LABEL[attempt.kind]}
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
    if (title.ids.tmdb_id == null) return;
    setPicked(title);
    pick.run(() => call("title_refresh", { title_id: attempt.title_id, tmdb_id: title.ids.tmdb_id }));
  };
  const read = `${attempt.name}${attempt.year != null ? ` (${attempt.year})` : ""}`;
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
          prompt={`Pick what ${read} is:`}
          onPick={choose}
          onBack={() => setSearching(false)}
        />
      ) : (
        some && (
          <>
            {attempt.not_found && <p className="muted">Close, but none has this name and year:</p>}
            <Candidates found={attempt.candidates.map((title) => ({ title, known: null }))} onPick={choose} />
          </>
        )
      )}
      {pick.error && <ErrorBox error={pick.error} />}
    </>
  );
}

type Running = Record<string, boolean>;

/** Which Roots are being scanned, from the Live stream's `scan` nudges. */
function useScanning(): Running {
  const [running, setRunning] = useState<Running>({});
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "nudge" && change.nudge.name === "scan") {
          const { root_id, running: now } = change.nudge;
          setRunning((before) => ({ ...before, [root_id]: now }));
        }
      }),
    [],
  );
  return running;
}

function Scans() {
  const roots = useLoad(
    "root_list",
    () => call<RootListOutput>("root_list"),
    (change) =>
      (change.kind === "event" && change.event.name === "config_applied") ||
      (change.kind === "nudge" && change.nudge.name === "scan" && !change.nudge.running),
  );
  const running = useScanning();
  const scan = useAction();
  const start = (rootId?: string, confirmGone = false) =>
    scan.run(() =>
      call("library_scan", { ...(rootId ? { root_id: rootId } : {}), ...(confirmGone ? { confirm_gone: true } : {}) }),
    );
  if (roots.status === "loading") return <Loading />;
  if (roots.status === "failed") return <ErrorBox error={roots.error} />;
  const ids = Object.keys(roots.value.roots);
  // A refusal shows beside its place; the call's error would only repeat it.
  const anyRefused = ids.some((id) => roots.value.roots[id]?.refused);
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Scan</h2>
        <button type="button" className="primary" disabled={scan.pending} onClick={() => start()}>
          {scan.pending ? "Scanning…" : "Scan everything"}
        </button>
      </div>
      <p className="muted">
        A scan takes in new films and episodes, notices files gone from disk, and never moves or renames anything.{" "}
        {roots.value.scan_interval_hours > 0
          ? `Bowerbird scans every ${hoursLabel(roots.value.scan_interval_hours)} by itself.`
          : "Bowerbird does not scan by itself: scans are switched off in the Library settings."}
      </p>
      <ul className="disk-roots">
        {ids.map((id) => {
          const root = roots.value.roots[id];
          const last = root?.last_scan;
          const refused = running[id] ? undefined : root?.refused;
          return (
            <li key={id}>
              <span>
                <b>{id}</b>
                <code className="cell-note">{roots.value.roots[id]?.path}</code>
              </span>
              <span className="disk-root-state" role="status">
                {running[id] ? (
                  <span className="pill pill-busy">Scanning…</span>
                ) : refused ? (
                  <span className="trouble">
                    Scan refused <Ago at={refused.at} />
                  </span>
                ) : last ? (
                  <>
                    {last.adopted + last.gone === 0 && "Nothing new: "}
                    {scanWords(last)}{" "}
                    <span className="muted">
                      · scanned <Ago at={last.at} />
                    </span>
                  </>
                ) : (
                  <span className="muted">Not scanned yet</span>
                )}
              </span>
              <button type="button" disabled={scan.pending || running[id]} onClick={() => start(id)}>
                Scan
              </button>
              {refused && root && (
                <Refused
                  root={root}
                  refused={refused}
                  busy={scan.pending}
                  onScanAnyway={() => start(id, true)}
                />
              )}
            </li>
          );
        })}
      </ul>
      {scan.error && !anyRefused && <ErrorBox error={scan.error} />}
    </div>
  );
}

/** Why the latest scan of a place changed nothing there, and what to do about it. */
function Refused(props: { root: RootStatus; refused: ScanRefusal; busy: boolean; onScanAnyway: () => void }) {
  const { root, refused, busy, onScanAnyway } = props;
  const [confirming, setConfirming] = useState(false);
  const overridable = refused.cause === "too_many_gone" || refused.cause === "empty";
  const what: Record<ScanRefusal["cause"], ReactNode> = {
    too_many_gone: (
      <>
        {refused.gone} of {refused.recorded} files are missing from disk, more than the {refused.max_gone_percent}%
        limit, so none was marked gone. Check the disk is mounted. If the files were deleted on purpose, scan anyway.
      </>
    ),
    empty: (
      <>
        It is empty, yet {refused.recorded} files are recorded there: is the disk mounted? If it really is empty, scan
        anyway.
      </>
    ),
    missing: (
      <>
        The folder <code>{root.path}</code> is not there: is the disk mounted?
      </>
    ),
    unreadable: (
      <>
        Bowerbird may not read <code>{root.path}</code>: {refused.reason}
      </>
    ),
    overlap: (
      <>
        Nothing is scanned or placed here: {refused.reason}. Move the place or the folder apart.
      </>
    ),
    failed: <>Scanning it went wrong: {refused.reason}</>,
  };
  return (
    <div className="disk-root-refused" role="alert">
      <p>
        <b>Nothing in it changed.</b> {what[refused.cause]}
        {root.last_scan && (
          <span className="muted">
            {" "}
            The last scan that went through was <Ago at={root.last_scan.at} />.
          </span>
        )}
      </p>
      {overridable &&
        (confirming ? (
          <p className="confirm">
            Mark the {refused.gone} missing files gone? Each film or show that lost its file then asks on Warnings
            whether to fetch it again; nothing is downloaded by itself.{" "}
            <button type="button" className="danger" disabled={busy} onClick={onScanAnyway}>
              {busy ? "Scanning…" : "Mark them gone"}
            </button>{" "}
            <button type="button" disabled={busy} onClick={() => setConfirming(false)}>
              Back
            </button>
          </p>
        ) : (
          <p>
            <button type="button" onClick={() => setConfirming(true)}>
              Scan anyway…
            </button>
          </p>
        ))}
    </div>
  );
}

/** One file or folder the scan left alone, and what a person can say about it. */
function FileRow({ rootId, file, showRoot }: { rootId: string; file: Unmatched; showRoot?: boolean }) {
  const [mode, setMode] = useState<"identify" | "ignore">();
  const ignore = useAction();
  const identifiable = IDENTIFIABLE.includes(file.reason);
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{file.path}</code>
          <span className="cell-note">
            {showRoot && `${rootId} · `}
            {UNMATCHABLE_LABEL[file.reason]}
          </span>
        </span>
        {mode === undefined && (
          <span className="disk-file-actions">
            {identifiable && (
              <button type="button" className="primary" onClick={() => setMode("identify")}>
                Say what it is…
              </button>
            )}
            <button type="button" onClick={() => setMode("ignore")}>
              Ignore…
            </button>
          </span>
        )}
      </div>
      {mode === "ignore" && (
        <p className="confirm" role="alert">
          Never list or take in {file.path.includes("/") ? "this file" : "this"} again? Nothing on disk changes.{" "}
          <button
            type="button"
            className="danger"
            disabled={ignore.pending}
            onClick={() => ignore.run(() => call("library_ignore", { root_id: rootId, path: file.path }))}
          >
            {ignore.pending ? "Ignoring…" : "Ignore it"}
          </button>{" "}
          <button type="button" disabled={ignore.pending} onClick={() => setMode(undefined)}>
            Back
          </button>
        </p>
      )}
      {ignore.error && <ErrorBox error={ignore.error} />}
      {mode === "identify" && <Identify rootId={rootId} file={file} onBack={() => setMode(undefined)} />}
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
      {results && results.length === 0 && <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>}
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
function Identify({ rootId, file, onBack }: { rootId: string; file: Unmatched; onBack: () => void }) {
  const [season, setSeason] = useState("");
  const [episode, setEpisode] = useState("");
  const [error, setError] = useState<OperationError>();
  const [adopting, setAdopting] = useState(false);

  const numbered = /^\d+$/.test(season.trim()) && /^\d+$/.test(episode.trim());
  const adopt = (title: TitleMetadata) => {
    setAdopting(true);
    setError(undefined);
    call<LibraryAdoptOutput>("library_adopt", {
      root_id: rootId,
      path: file.path,
      kind: title.kind,
      name: title.name,
      year: title.year ?? undefined,
      ids: title.ids,
      episode: isShow(title.kind) && numbered ? { season: Number(season), number: Number(episode) } : undefined,
    })
      .then(async (adopted) => {
        // The poster and Tags; the file is in the library either way.
        if (adopted.title.ids.tmdb_id != null) {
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
        prompt={`Pick what ${file.path} is:`}
        onPick={adopt}
        onBack={onBack}
        busy={adopting}
        extra={(kind) =>
          isShow(kind) && (
            <p className="toolbar">
              <span className="muted">Episode, if the file name does not say:</span>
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
