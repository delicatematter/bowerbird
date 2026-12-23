import { Segment, Segmented } from "./segmented";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, Loading, toOperationError, useAction, useLoad } from "./common";
import { heldRunningSeconds } from "./rematch";
import { type LiveMessage } from "./live";
import { ScrollBox, usePagedList } from "./paged-list";
import { importChanged } from "./import-screen";
import { ignoredPaths } from "./import-rows";
import { useFocusBack } from "./panel";
import { FieldError } from "./fields";
import { useRefusal } from "./form-hold";
import { Candidates } from "./pick";
import type {
  Kind,
  LibraryUnmatchedOutput,
  MatchAttempt,
  MatchAttemptListOutput,
  TitleGetOutput,
  TitleMetadata,
  TitleSearchOutput,
} from "./types";
import { type UnmatchedCounts } from "./unmatched-tab";
import { kindWord, nameAndYear, NO_MATCH_LABEL } from "./words";

const PICKS_PAGE = 20;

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

/** The Titles the metadata source found nothing for, every page of them: their ids and how many, one read for the Library's cards and its Import tab (#2836). */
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

/** What waits on a person from disk; `total` only once every count has loaded. The tab stays `shown` while an ignored path or a removed Title's file is there. */
export function useUnmatched(): UnmatchedCounts {
  const unmatched = useLoad("library_unmatched:count", () => call<LibraryUnmatchedOutput>("library_unmatched", { limit: 1 }), importChanged);
  const picks = useLoad("match_attempt_list:count", () => loadPicks(0, 1), picksChanged);
  const notFound = useNotFound();
  const files = unmatched.status === "ready" ? unmatched.value.waiting : 0;
  const pickCount = picks.status === "ready" ? picks.value.total : 0;
  const notFoundCount = notFound.status === "ready" ? notFound.value.total : 0;
  const ready = unmatched.status === "ready" && picks.status === "ready" && notFound.status === "ready";
  if (!ready) return { files, picks: pickCount, notFound: notFoundCount };
  const total = files + pickCount + notFoundCount;
  return { files, picks: pickCount, notFound: notFoundCount, total, shown: total + ignoredPaths(unmatched.value).length + (unmatched.value.reasons.removed ?? 0) > 0 };
}

/** Titles, not files, that wait for a match: whose name fits several in the catalog, or none. */
export const TitlesToMatch = () => (
  <>
    <Attempts heading="Needs a match" needsPick />
    <Attempts heading={NO_MATCH_LABEL} needsPick={false} />
  </>
);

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
        <ul className="disk-files">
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
  /** That film's running time by its headers, beside each entry's. */
  heldSeconds?: number;
}) {
  const { kinds, first, onPick, onClose, busy, extra, heldSeconds } = props;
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
          <Candidates found={results} onPick={onPick} heldSeconds={heldSeconds} />
        </>
      )}
    </div>
  );
}
