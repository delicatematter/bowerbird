import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, Loading, Pager, announceChange, toOperationError, useAction, useLoad } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { type LiveMessage } from "./live";
import { Candidates } from "./pick";
import { Link, navigate, useLocation } from "./router";
import type {
  Kind,
  LibraryAdoptOutput,
  LibraryUnmatchedOutput,
  MatchAttempt,
  MatchAttemptListOutput,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
  Unmatched,
} from "./types";
import { type UnmatchedCounts, unmatchedAddress } from "./unmatched-tab";
import { kindWord, UNMATCHABLE_SHORT, isShow } from "./words";

const KINDS: Kind[] = ["film", "show"];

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

const unmatchedChanged = (change: LiveMessage) =>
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

function loadPicks(page: number, limit = PICKS_PAGE) {
  return call<MatchAttemptListOutput>("match_attempt_list", { needs_pick: true, offset: page * limit, limit });
}

/**
 * Films and shows taken in from disk the metadata source found nothing for. Not those whose
 * lookup failed: the worker asks again about those soon, and a person cannot help.
 */
function loadNotFound(page: number, limit = PICKS_PAGE) {
  return call<MatchAttemptListOutput>("match_attempt_list", { not_found: true, offset: page * limit, limit });
}

/** What waits on a person from disk; `total` only once every count has loaded. */
export function useUnmatched(): UnmatchedCounts {
  const unmatched = useLoad("library_unmatched:count", loadUnmatchedCounts, unmatchedChanged);
  const picks = useLoad("match_attempt_list:count", () => loadPicks(0, 1), picksChanged);
  const notFound = useLoad("match_attempt_list:not_found_count", () => loadNotFound(0, 1), picksChanged);
  // A file whose Title was removed is there on purpose: nobody needs to say what it is.
  const files = unmatched.status === "ready" ? unmatched.value.waiting : 0;
  const pickCount = picks.status === "ready" ? picks.value.total : 0;
  const notFoundCount = notFound.status === "ready" ? notFound.value.total : 0;
  const ready = unmatched.status === "ready" && picks.status === "ready" && notFound.status === "ready";
  return { files, picks: pickCount, notFound: notFoundCount, total: ready ? files + pickCount + notFoundCount : undefined };
}

/** The Library's Unmatched tab: its row of tabs and filters, then To pick, Not found and Not recognised. */
export function UnmatchedTab({ tabs }: { tabs: ReactNode }) {
  return (
    <>
      <div className="toolbar library-filters">
        {tabs}
        <Filters />
      </div>
      <Picks />
      <NotFound />
      <Unrecognised />
    </>
  );
}

type Filter = "place" | "reason" | "files";

/** Another filter starts again at the first page. */
function useFilter(): (name: Filter, value: string) => void {
  const { query } = useLocation();
  return (name, value) => {
    const next = new URLSearchParams(query);
    if (name !== "files") next.delete("files");
    if (value) next.set(name, value);
    else next.delete(name);
    navigate(unmatchedAddress(next));
  };
}

/** Place and Reason, each only with more than one option; each option counts its own. */
function Filters() {
  const { query } = useLocation();
  const filter = useFilter();
  const counts = useLoad("library_unmatched:count", loadUnmatchedCounts, unmatchedChanged);
  if (counts.status !== "ready") return null;
  const { media_paths, reasons } = counts.value;
  const place = query.get("place") ?? "";
  const reason = (query.get("reason") ?? "") as Unmatchable | "";
  // A filter whose rows are all gone keeps its option, or nothing on the page could clear it.
  const places = [...new Set([...Object.keys(media_paths), ...(place ? [place] : [])])];
  const counted = [
    ...new Set([...(Object.keys(reasons) as Unmatchable[]).filter((r) => (reasons[r] ?? 0) > 0), ...(reason ? [reason] : [])]),
  ];
  return (
    <>
      {(places.length > 1 || !!place) && (
        <select aria-label="Place" value={place} onChange={(e) => filter("place", e.target.value)}>
          <option value="">Every place</option>
          {places.map((id) => (
            <option key={id} value={id}>
              {id} ({media_paths[id] ?? 0})
            </option>
          ))}
        </select>
      )}
      {(counted.length > 1 || !!reason) && (
        <select aria-label="Reason" value={reason} onChange={(e) => filter("reason", e.target.value)}>
          <option value="">Every reason</option>
          {counted.map((r) => (
            <option key={r} value={r}>
              {UNMATCHABLE_SHORT[r]} ({reasons[r] ?? 0})
            </option>
          ))}
        </select>
      )}
    </>
  );
}

/** What the last scans could not place, a page at a time, by place and reason. */
function Unrecognised() {
  const { query } = useLocation();
  const filter = useFilter();
  const place = query.get("place") ?? "";
  const reason = (query.get("reason") ?? "") as Unmatchable | "";
  const page = Math.max(0, Number(query.get("files") ?? 1) - 1) || 0;
  const loaded = useLoad(
    `library_unmatched:${place}:${reason}:${page}`,
    () =>
      call<LibraryUnmatchedOutput>("library_unmatched", {
        media_path_id: place || undefined,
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
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items, media_paths, total } = loaded.value;
  if (Object.keys(media_paths).length === 0) return null;
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Not recognised</h2>
        <span className="muted">{total}</span>
      </div>
      {items.length === 0 ? (
        <p className="muted">
          None here. <Link to="/?unmatched">Show every file</Link>
        </p>
      ) : (
        <ul className="disk-files">
          {items.map((file) => (
            <FileRow
              key={`${file.media_path_id}/${file.path}`}
              mediaPathId={file.media_path_id}
              file={file}
              showMediaPath={Object.keys(media_paths).length > 1}
            />
          ))}
        </ul>
      )}
      <Pager path="/" address={unmatchedAddress} param="files" page={page} pages={pages} />
    </div>
  );
}

/** Films and shows taken in from disk whose name fits several in the catalogue. */
function Picks() {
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
      navigate(unmatchedAddress(next));
    }
  }, [loaded.status, page, pages]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { items: attempts, total } = loaded.value;
  if (total === 0) return null;
  return (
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
      <Pager path="/" address={unmatchedAddress} page={page} pages={pages} />
    </div>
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
              {attempt.file && `${attempt.file.media_path_id} · `}read as {read} · {kindWord(attempt.kind)}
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
  onPick: (title: TitleMetadata) => void;
  onBack: () => void;
  /** Hides the results while a pick is being taken. */
  busy?: boolean;
  /** Kept on screen between the search and its results, given the Kind searched for. */
  extra?: (kind: Kind) => ReactNode;
}) {
  const { kinds, first, onPick, onBack, busy, extra } = props;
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
                {kindWord(k)}
              </button>
            ))}
          </div>
        )}
        <input
          type="search"
          aria-label="Name"
          placeholder={`${kindWord(kind)} name`}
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
          <p className="muted">Pick one</p>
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
