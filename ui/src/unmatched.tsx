import { Segment, Segmented } from "./segmented";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { Empty, ErrorBox, Loading, announceChange, toOperationError, useAction, useLoad } from "./common";
import { heldRunningSeconds } from "./rematch";
import { type LiveMessage } from "./live";
import { MoreOnScroll, ScrollBox, usePagedList } from "./paged-list";
import { useFocusBack } from "./panel";
import { FieldError } from "./fields";
import { useRefusal } from "./form-hold";
import { FileCopies, keepChange } from "./file-copies";
import { Candidates } from "./pick";
import { Link, navigate, useLocation } from "./router";
import type {
  Kind,
  LibraryAdoptOutput,
  LibraryUnmatchedOutput,
  FileAt,
  MatchAttempt,
  TaskAddOutput,
  MatchAttemptListOutput,
  TitleGetOutput,
  TitleMetadata,
  TitleSearchOutput,
  Unmatchable,
  MediaPathUnmatched,
} from "./types";
import { type UnmatchedCounts, unmatchedAddress } from "./unmatched-tab";
import { kindWord, nameAndYear, NO_MATCH_LABEL, UNMATCHABLE_SHORT, isShow } from "./words";

const KINDS: Kind[] = ["film", "show"];

/** Only a video file can be said to be a film or an episode; the rest can only be ignored. */
const IDENTIFIABLE: Unmatchable[] = [
  "no_title",
  "no_year",
  "no_episode",
  "no_show_folder",
  "auto_adopt_off",
  "unscanned",
];

const PICKS_PAGE = 20;

const unmatchedChanged = (change: LiveMessage) =>
  change.kind === "event" && ["library_scanned", "library_adopted", "library_ignored", "library_unignored", "file_kept"].includes(change.event.name);

const FILES_PAGE = 50;

/** The Reason filter's option for paths library_ignore set aside; not an Unmatchable. */
const IGNORED = "ignored";

type Filtered = { place: string; reason: Unmatchable | typeof IGNORED | "" };

function useFiltered(): Filtered {
  const { query } = useLocation();
  return { place: query.get("place") ?? "", reason: (query.get("reason") ?? "") as Filtered["reason"] };
}

const reasonsOf = (reason: Filtered["reason"]): Unmatchable[] => (reason && reason !== IGNORED ? [reason] : []);

/** One row is enough: each count follows the other filter, whatever the page. */
function useUnmatchedCounts({ place, reason }: Filtered) {
  const reasons = reasonsOf(reason);
  return useLoad(
    `library_unmatched:count:${place}:${reasons.join()}`,
    () => call<LibraryUnmatchedOutput>("library_unmatched", { media_path_id: place || undefined, reasons, limit: 1 }),
    unmatchedChanged,
  );
}

/** Ignored paths in `place`, or in every Media path. */
function ignoredIn(counts: LibraryUnmatchedOutput, place: string): { media_path_id: string; path: string }[] {
  return Object.entries(counts.ignored)
    .filter(([id]) => !place || id === place)
    .flatMap(([media_path_id, paths]) => paths.map((path) => ({ media_path_id, path })));
}

const sum = (counts: Record<string, number | undefined>) => Object.values(counts).reduce<number>((all, n) => all + (n ?? 0), 0);

/** What only the Reason filter lists: removed Titles' files and ignored paths. */
const onlyByReason = (counts: LibraryUnmatchedOutput, place: string) => sum(counts.reasons) - counts.waiting + ignoredIn(counts, place).length;

// A match or a pick writes title_changed; a scan adds more to fill in.
export const picksChanged = (change: LiveMessage) =>
  change.kind === "event" &&
  ["title_changed", "title_removed", "want_added", "library_scanned", "library_adopted"].includes(change.event.name);

function loadPicks(offset: number, limit: number) {
  return call<MatchAttemptListOutput>("match_attempt_list", { needs_pick: true, offset, limit });
}

/**
 * Films and shows taken in from disk the metadata source found nothing for. Not those whose
 * lookup failed: the worker asks again about those soon, and a person cannot help.
 */
function loadNotFound(offset: number, limit: number) {
  return call<MatchAttemptListOutput>("match_attempt_list", { not_found: true, offset, limit });
}

/** The Titles the metadata source found nothing for, every page of them: their ids and how many, one read for the Library's cards and its Unmatched tab (#2836). */
function useNotFound() {
  return useLoad(
    "match_attempt_list:not_found",
    async () => {
      const ids = new Set<string>();
      let total = 0;
      for (let offset: number | null = 0; offset !== null; ) {
        const page: MatchAttemptListOutput = await loadNotFound(offset, 500);
        page.items.forEach((attempt) => ids.add(attempt.title_id));
        if (offset === 0) total = page.total;
        offset = page.next_offset ?? null;
      }
      return { ids, total };
    },
    picksChanged,
  );
}

/** The ids of the Titles the metadata source found nothing for: what a Library card reads `No match` by. */
export function useNoMatch(): Set<string> {
  const loaded = useNotFound();
  return loaded.status === "ready" ? loaded.value.ids : new Set();
}

/**
 * What waits on a person from disk; `total` only once every count has loaded. The tab stays
 * `shown` while something only the Reason filter lists is there, so it stays reachable.
 */
export function useUnmatched(): UnmatchedCounts {
  const unmatched = useUnmatchedCounts({ place: "", reason: "" });
  const picks = useLoad("match_attempt_list:count", () => loadPicks(0, 1), picksChanged);
  const notFound = useNotFound();
  const files = unmatched.status === "ready" ? unmatched.value.waiting : 0;
  const pickCount = picks.status === "ready" ? picks.value.total : 0;
  const notFoundCount = notFound.status === "ready" ? notFound.value.total : 0;
  const ready = unmatched.status === "ready" && picks.status === "ready" && notFound.status === "ready";
  if (!ready) return { files, picks: pickCount, notFound: notFoundCount };
  const total = files + pickCount + notFoundCount;
  return { files, picks: pickCount, notFound: notFoundCount, total, shown: total + onlyByReason(unmatched.value, "") > 0 };
}

/** The Library's Unmatched tab: its filters, then Needs a match, No match and Not recognized. */
export function UnmatchedTab({ total }: { total?: number }) {
  const filtered = useFiltered();
  return (
    <>
      <div className="toolbar filter-bar">
        <div className="toolbar-row">
          <Filters />
        </div>
      </div>
      {total === 0 && !filtered.reason && <Empty title="No files to match" />}
      <Attempts heading="Needs a match" needsPick />
      <Attempts heading={NO_MATCH_LABEL} needsPick={false} />
      {filtered.reason === IGNORED ? <Ignored place={filtered.place} /> : <Unrecognized {...filtered} />}
    </>
  );
}

type Filter = "place" | "reason";

function useFilter(): (name: Filter, value: string) => void {
  const { query } = useLocation();
  return (name, value) => {
    const next = new URLSearchParams(query);
    if (value) next.set(name, value);
    else next.delete(name);
    navigate(unmatchedAddress(next));
  };
}

/**
 * Place and Reason, each only with more than one option or with something only it lists.
 * Each option counts what choosing it lists, so the chosen one reads the list's own count.
 */
function Filters() {
  const filtered = useFiltered();
  const { place, reason } = filtered;
  const filter = useFilter();
  const counts = useUnmatchedCounts(filtered);
  if (counts.status !== "ready") return null;
  const { media_paths, reasons, waiting } = counts.value;
  const ignored = ignoredIn(counts.value, place).length;
  const byPlace =
    reason === IGNORED ? Object.fromEntries(Object.entries(counts.value.ignored).map(([id, paths]) => [id, paths.length])) : media_paths;
  // A filter whose rows are all gone keeps its option, or nothing on the page could clear it.
  const places = [...new Set([...Object.keys(byPlace), ...(place ? [place] : [])])];
  const counted = [...new Set([...(Object.keys(reasons) as Unmatchable[]).filter((r) => (reasons[r] ?? 0) > 0), ...reasonsOf(reason)])];
  const ignoredOption = ignored > 0 || reason === IGNORED;
  return (
    <>
      {(places.length > 1 || !!place) && (
        <select aria-label="Place" value={place} onChange={(e) => filter("place", e.target.value)}>
          <option value="">Every place ({sum(byPlace)})</option>
          {places.map((id) => (
            <option key={id} value={id}>
              {id} ({byPlace[id] ?? 0})
            </option>
          ))}
        </select>
      )}
      {(counted.length > 1 || onlyByReason(counts.value, place) > 0 || !!reason) && (
        <select aria-label="Reason" value={reason} onChange={(e) => filter("reason", e.target.value)}>
          <option value="">Every reason ({waiting})</option>
          {counted.map((r) => (
            <option key={r} value={r}>
              {UNMATCHABLE_SHORT[r]} ({reasons[r] ?? 0})
            </option>
          ))}
          {ignoredOption && <option value={IGNORED}>Ignored ({ignored})</option>}
        </select>
      )}
    </>
  );
}

/** What the last scans could not place, by place and reason. */
function Unrecognized({ place, reason }: Filtered) {
  const list = usePagedList<MediaPathUnmatched, LibraryUnmatchedOutput>({
    key: `library_unmatched:${place}:${reason}`,
    page: FILES_PAGE,
    read: (offset, limit) =>
      call<LibraryUnmatchedOutput>("library_unmatched", {
        media_path_id: place || undefined,
        reasons: reasonsOf(reason),
        offset,
        limit,
      }),
    rereadOn: unmatchedChanged,
    idOf: (file) => `${file.media_path_id}/${file.path}`,
  });
  if (!list.items || !list.last) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  const { media_paths, total } = list.last;
  if (Object.keys(media_paths).length === 0) return null;
  const [only] = reasonsOf(reason);
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>{only ? UNMATCHABLE_SHORT[only] : "Not recognized"}</h2>
        <span className="muted">{total}</span>
      </div>
      {list.items.length === 0 ? (
        <p className="muted">
          None here. <Link to="/?unmatched">Show every file</Link>
        </p>
      ) : (
        <ul className="disk-files">
          {list.items.map((file) => (
            <FileRow
              key={`${file.media_path_id}/${file.path}`}
              mediaPathId={file.media_path_id}
              file={file}
              showMediaPath={Object.keys(media_paths).length > 1}
            />
          ))}
        </ul>
      )}
      <MoreOnScroll list={list.scroll} />
    </div>
  );
}

/** Paths library_ignore set aside, each with Restore. */
function Ignored({ place }: { place: string }) {
  const counts = useUnmatchedCounts({ place, reason: IGNORED });
  if (counts.status !== "ready") return counts.status === "failed" ? <ErrorBox error={counts.error} /> : <Loading />;
  const paths = ignoredIn(counts.value, place);
  const many = Object.keys(counts.value.ignored).length > 1;
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>Ignored</h2>
        <span className="muted">{paths.length}</span>
      </div>
      {paths.length === 0 ? (
        <p className="muted">
          None here. <Link to="/?unmatched">Show every file</Link>
        </p>
      ) : (
        <ul className="disk-files">
          {paths.map((ignored) => (
            <IgnoredRow key={`${ignored.media_path_id}/${ignored.path}`} {...ignored} showMediaPath={many} />
          ))}
        </ul>
      )}
    </div>
  );
}

function IgnoredRow({ media_path_id, path, showMediaPath }: { media_path_id: string; path: string; showMediaPath: boolean }) {
  const restore = useAction();
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{path}</code>
          {showMediaPath && <span className="cell-note">{media_path_id}</span>}
        </span>
        <span className="disk-file-actions">
          <button
            type="button"
            aria-label={`Restore ${path}`}
            disabled={restore.pending}
            onClick={() => restore.run(() => call("library_ignore", { media_path_id, path, undo: true }))}
          >
            Restore
          </button>
        </span>
      </div>
      {restore.error && <ErrorBox error={restore.error} />}
    </li>
  );
}

/** Films and shows taken in from disk: whose name fits several in the catalog, or none. */
function Attempts({ heading, needsPick }: { heading: string; needsPick: boolean }) {
  const list = usePagedList<MatchAttempt, MatchAttemptListOutput>({
    key: `match_attempt_list:${needsPick ? "needs_pick" : "not_found"}`,
    page: PICKS_PAGE,
    read: (offset, limit) => (needsPick ? loadPicks : loadNotFound)(offset, limit),
    rereadOn: picksChanged,
    idOf: (attempt) => attempt.title_id,
  });
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : null;
  if (list.total === 0) return null;
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>{heading}</h2>
        <span className="muted">{list.total}</span>
      </div>
      <ScrollBox list={list.scroll}>
        <ul className="disk-files picks">
          {list.items.map((attempt) => (
            <PickRow key={attempt.title_id} attempt={attempt} />
          ))}
        </ul>
      </ScrollBox>
    </div>
  );
}


/** The folder a Title's file names: a film's or show's own folder, or the file at a Media path's top. */
function folderOf(path: string): string {
  return path.split("/")[0] ?? path;
}

function PickRow({ attempt }: { attempt: MatchAttempt }) {
  const read = nameAndYear(attempt.name, attempt.year);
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

/** A film taken in from disk: its file's running time, so a pick shows File 48 min and Shorter as Change match does. */
function useHeldSeconds(attempt: MatchAttempt): number | undefined {
  const film = attempt.kind === "film";
  const loaded = useLoad(
    `title_get:file:${attempt.title_id}`,
    () => (film ? call<TitleGetOutput>("title_get", { title_id: attempt.title_id }) : Promise.resolve(undefined)),
    false,
  );
  return loaded.status === "ready" && loaded.value ? heldRunningSeconds(loaded.value.media_files) : undefined;
}

/**
 * Pick the match of a Title taken in from disk: from the attempt's candidates, or a search.
 * Picking calls `want_match` for a pending Want, else `title_refresh`; either takes the Title off every list.
 */
export function AttemptPick({ attempt, head, lead }: { attempt: MatchAttempt; head: ReactNode; lead?: ReactNode }) {
  const [searching, setSearching] = useState(false);
  const pick = useAction();
  const [picked, setPicked] = useState<TitleMetadata>();
  const choose = (title: TitleMetadata) => {
    setPicked(title);
    pick.run(() =>
      attempt.want_id
        ? call("want_match", { want_id: attempt.want_id, ...title.ids })
        : call("title_refresh", { title_id: attempt.title_id, ...title.ids }),
    );
  };
  const filling = pick.pending || (picked !== undefined && !pick.error);
  const some = attempt.candidates.length > 0;
  const held = useHeldSeconds(attempt);
  return (
    <>
      <div className="disk-file-head">
        {head}
        <span className="disk-file-actions">
          <button
            type="button"
            aria-pressed={searching && !filling}
            disabled={filling}
            onClick={() => setSearching(!searching)}
          >
            {some ? "Search for another…" : "Search…"}
          </button>
        </span>
      </div>
      {lead}
      {filling && !searching && (
        <p className="muted" role="status">
          Filling in {picked && nameAndYear(picked.name, picked.year)}…
        </p>
      )}
      {/* Mounted while filling in, so a refused pick leaves the search as typed. */}
      {searching ? (
        <TitleSearch
          kinds={[attempt.kind]}
          first={{ kind: attempt.kind, name: attempt.name, year: attempt.year?.toString() ?? "" }}
          onPick={choose}
          onClose={() => setSearching(false)}
          busy={filling}
          heldSeconds={held}
        />
      ) : (
        !filling &&
        some && (
          <>
            {attempt.not_found && <p className="muted">Close matches</p>}
            <Candidates found={attempt.candidates.map((title) => ({ title, known: null }))} onPick={choose} heldSeconds={held} />
          </>
        )
      )}
      {pick.error && <ErrorBox error={pick.error} />}
    </>
  );
}

/** One file or folder the scan left alone, and what a person can say about it. */
function FileRow(props: { mediaPathId: string; file: MediaPathUnmatched; showMediaPath?: boolean }) {
  return props.file.reason === "extra_video" ? <DuplicateRow {...props} /> : <OtherRow {...props} />;
}

/** A video beside a film's or episode's file: both files, and Keep this queues the one kept as a Task (#3078). */
function DuplicateRow({ mediaPathId, file, showMediaPath }: { mediaPathId: string; file: MediaPathUnmatched; showMediaPath?: boolean }) {
  const [open, setOpen] = useState(false);
  const [kept, setKept] = useState<FileAt>();
  const keep = useAction();
  const files = file.files ?? [];
  const choose = (at: FileAt) => {
    setKept(at);
    keep.run(async () => {
      const answer = await call<TaskAddOutput>("task_add", { changes: [keepChange(files, at)] });
      const refused = answer.items[0]?.refused;
      if (refused) throw new Error(refused);
    });
  };
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{file.path}</code>
          <span className="cell-note">
            {showMediaPath && `${mediaPathId} · `}
            <button type="button" className="link" aria-expanded={open} disabled={files.length < 2} onClick={() => setOpen(!open)}>
              {UNMATCHABLE_SHORT[file.reason]}
            </button>
          </span>
        </span>
      </div>
      {open && <FileCopies files={files} kept={kept} onKeep={(chosen) => choose({ media_path_id: chosen.media_path_id, path: chosen.path })} disabled={keep.pending || (!!kept && !keep.error)} />}
      {keep.error && <ErrorBox error={keep.error} />}
    </li>
  );
}

function OtherRow({ mediaPathId, file, showMediaPath }: { mediaPathId: string; file: MediaPathUnmatched; showMediaPath?: boolean }) {
  const [identifying, setIdentifying] = useState(false);
  const ignore = useAction();
  const identifiable = IDENTIFIABLE.includes(file.reason);
  return (
    <li className="disk-file">
      <div className="disk-file-head">
        <span>
          <code>{file.path}</code>
          <span className="cell-note">
            {showMediaPath && `${mediaPathId} · `}
            {file.title_id ? <Link to={`/titles/${file.title_id}`}>{UNMATCHABLE_SHORT[file.reason]}</Link> : UNMATCHABLE_SHORT[file.reason]}
          </span>
        </span>
        <span className="disk-file-actions">
          {identifiable && (
            <button type="button" className="primary" aria-pressed={identifying} onClick={() => setIdentifying(!identifying)}>
              Say what it is…
            </button>
          )}
          {/* Restore under Reason > Ignored takes it back, so no confirm. */}
          <button
            type="button"
            disabled={ignore.pending}
            onClick={() => ignore.run(() => call("library_ignore", { media_path_id: mediaPathId, path: file.path }))}
          >
            Ignore
          </button>
        </span>
      </div>
      {ignore.error && <ErrorBox error={ignore.error} />}
      {identifying && <Identify mediaPathId={mediaPathId} file={file} onClose={() => setIdentifying(false)} />}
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

/** Search the catalog as on the add page, searching at once for the first guess, and pick. */
export function TitleSearch(props: {
  kinds: Kind[];
  first: { kind: Kind; name: string; year: string };
  onPick: (title: TitleMetadata) => void;
  onClose: () => void;
  /** Hides the results while a pick is being taken. */
  busy?: boolean;
  /** Kept on screen between the search and its results, given the Kind searched for. */
  extra?: (kind: Kind) => ReactNode;
  /** A matched Title whose match changes: its own entry reads Current match. */
  matchedTitleId?: string;
  /** That film's running time by its headers, beside each entry's. */
  heldSeconds?: number;
}) {
  const { kinds, first, onPick, onClose, busy, extra, matchedTitleId, heldSeconds } = props;
  const [kind, setKind] = useState<Kind>(first.kind);
  const [name, setName] = useState(first.name);
  const [year, setYear] = useState(first.year);
  const [results, setResults] = useState<TitleSearchOutput["titles"]>();
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<OperationError>();
  const typedYear = /^\d{4}$/.test(year.trim()) ? Number(year.trim()) : undefined;
  const panel = useFocusBack<HTMLDivElement>();
  // A list in a box that scrolls: its file's row, the search and its results come into view together.
  useEffect(() => {
    if (results && !busy) panel.current?.closest("li.disk-file")?.scrollIntoView?.({ block: "start" });
  }, [results, busy]);

  const [yearRefused, leaveYear] = useRefusal(year.trim() !== "" && typedYear === undefined ? "4 digits" : undefined, year);
  const wrongYear = year.trim() !== "" && typedYear === undefined;

  const search = (event?: FormEvent) => {
    event?.preventDefault();
    if (!name.trim() || wrongYear) return;
    setSearching(true);
    setError(undefined);
    setResults(undefined);
    const running = heldSeconds ? true : undefined;
    call<TitleSearchOutput>("title_search", { kind, name: name.trim(), year: typedYear, running })
      .then((found) => setResults(found.titles))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setSearching(false));
  };
  useEffect(() => search(), []);

  return (
    <div ref={panel} className="identify">
      <form className="toolbar" onSubmit={search}>
        {kinds.length > 1 && (
          <Segmented label="Kind">
            {kinds.map((k) => (
              <Segment key={k} on={kind === k} onClick={() => setKind(k)}>
                {kindWord(k)}
              </Segment>
            ))}
          </Segmented>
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
          aria-invalid={!!yearRefused || undefined}
          onChange={(event) => setYear(event.target.value)}
          onBlur={leaveYear}
        />
        <button type="submit" disabled={!name.trim() || wrongYear || searching}>
          Search
        </button>
        <button type="button" onClick={onClose}>
          Close
        </button>
        {yearRefused && <FieldError>{yearRefused}</FieldError>}
      </form>
      {extra?.(kind)}
      {(searching || busy) && <Loading />}
      {error && <ErrorBox error={error} />}
      {results && results.length === 0 && <p className="muted">Nothing found</p>}
      {results && results.length > 0 && !busy && (
        <>
          <p className="muted">Pick one</p>
          <Candidates found={results} onPick={onPick} matchedTitleId={matchedTitleId} heldSeconds={heldSeconds} />
        </>
      )}
    </div>
  );
}

/** Search, pick, and the file is adopted as that film or show. */
function Identify({ mediaPathId, file, onClose }: { mediaPathId: string; file: MediaPathUnmatched; onClose: () => void }) {
  const [season, setSeason] = useState("");
  const [episode, setEpisode] = useState("");
  const [error, setError] = useState<OperationError>();
  const [adopting, setAdopting] = useState(false);

  const numbered = /^\d+$/.test(season.trim()) && /^\d+$/.test(episode.trim());
  const [numberRefused, leaveNumbers] = useRefusal(!numbered && (season.trim() !== "" || episode.trim() !== "") ? "Season and episode, each a whole number" : undefined, [season, episode]);
  const adopt = (title: TitleMetadata) => {
    if (isShow(title.kind) && !numbered && (season.trim() !== "" || episode.trim() !== "")) return;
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
        onClose={onClose}
        busy={adopting}
        extra={(kind) =>
          isShow(kind) && (
            <p className="toolbar" onBlur={leaveNumbers}>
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
              {numberRefused && <FieldError>{numberRefused}</FieldError>}
            </p>
          )
        }
      />
      {error && <ErrorBox error={error} />}
    </>
  );
}
