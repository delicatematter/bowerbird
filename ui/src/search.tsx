// The header's search bar. It never lists the Library: it answers from what Bowerbird
// already knows at every key (`metadata_search` with `local`), then from the metadata source
// once typing pauses, in one list with each title once. A result Bowerbird holds or wants
// shows its state and opens it; any other opens the add dialog. Every step is an operation
// an agent calls the same way.
import { Segment, Segmented } from "./segmented";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { AskAgain } from "./ask-again";
import { Dialog } from "./form";
import { FieldError } from "./fields";
import { call, type OperationError } from "./api";
import { Help } from "./help";
import {
  ErrorBox,
  KindTag,
  Poster,
  StatePill,
  announceChange,
  toOperationError,
  useChoices,
  useLoad,
  useMediaPaths,
  TitleResult,
  Year,
  Spinner,
} from "./common";
import { searchDrawn, searchGone, typingIn } from "./search-early";
import { numberingBox } from "./numbering-tag";
import { mediaPathPick } from "./media-path-pick";
import { hasTag } from "./placement-rules";
import { ProfileSelect } from "./profile-select";
import { addedWith, pickAtOf, pickWaits, scopeAt, type ReleaseChoice } from "./release-pick";
import { ReleasePicker, headWords, useReleaseList } from "./release-picker";
import { TrackerLine } from "./tracker-line";
import { Link, navigate, useLocation } from "./router";
import { ScopePicker, ScopePreview, episodesOf, offersNewEpisodes } from "./scope";
import { scopeSplit } from "./scope-adding";
import { FOUND, PAUSE_MS, apart, knownPath, merge, parse, type Row } from "./search-results";
import { Checkbox } from "./checkbox";
import { useNoMatch } from "./unmatched";
import { offers } from "./want-actions";
import { STATES } from "./states";
import { TagEditor } from "./title-head";
import { NO_TAGS, type TagEdits } from "./title-draft";
import type {
  ExternalIds,
  Found,
  Kind,
  Scope,
  Tag,
  MetadataLookupOutput,
  TitleMetadata,
  MetadataSearchOutput,
  TitleReadOutput,
  TitleUpdateOutput,
  Want,
} from "./types";
import {
  GONE_LABEL,
  REMOVED_LABEL,
  NO_MEDIA_PATH_LABEL,
  NUMBERING_TAGS,
  RELEASE_CHOICE_LABEL,
  WANTED_LABEL,
  NO_MATCH_LABEL,
  countOf,
  kindWord,
  errorWords,
  isShow,
  titleWantState,
  withoutYear,
} from "./words";

const FOCUS = "bowerbird:focus-search";

/** Puts the cursor in the search bar, as `/` does. */
function focusSearch() {
  window.dispatchEvent(new Event(FOCUS));
}

export function SearchButton({ children }: { children: ReactNode }) {
  return (
    <button type="button" onClick={focusSearch}>
      {children}
    </button>
  );
}

/** A search result, a Title's page, or a name typed by hand that waits to be matched. */
export type Pick = { kind: Kind; name: string; year?: number; ids?: ExternalIds; poster?: string | null };

const pickOf = (title: TitleMetadata): Pick => ({
  kind: title.kind,
  name: title.name,
  year: title.year ?? undefined,
  ids: title.ids,
  poster: title.poster,
});

/** The ids a lookup or match is asked by: every one the source gave. */
const idsOf = (pick: Pick) => {
  const { tmdb_id, tvdb_id, imdb_id } = pick.ids ?? { tmdb_id: null, tvdb_id: null, imdb_id: null };
  return tmdb_id == null && tvdb_id == null && imdb_id == null ? undefined : { tmdb_id, tvdb_id, imdb_id };
};

const keyOf = (pick: Pick) =>
  `${pick.kind}:${pick.ids?.tmdb_id ?? pick.ids?.tvdb_id ?? pick.ids?.imdb_id ?? pick.name}`;

/** One being added; once added, the list says what Bowerbird knows of it. */
type Added = { status: "adding" } | { status: "failed"; error: OperationError };

const failedOf = (added?: Added) => (added?.status === "failed" ? added.error : undefined);

/** `metadata_lookup` for `pick`, as if it had `tags`; undefined when it has no ids. */
function useLookup(pick: Pick, tags: TagEdits = NO_TAGS) {
  const { added, removed } = tags;
  const with_ = added.length + removed.length > 0 ? { tags: added, tags_removed: removed } : undefined;
  return useLoad<MetadataLookupOutput | undefined>(
    `metadata_lookup:${pick.kind}:${keyOf(pick)}${with_ ? `:${JSON.stringify(with_)}` : ""}`,
    async () => {
      const ids = idsOf(pick);
      return ids == null ? undefined : call<MetadataLookupOutput>("metadata_lookup", { kind: pick.kind, ...ids, ...with_ });
    },
    false,
  );
}

/** The Want is saved even when matching fails: it shows as not matched, and Bowerbird retries. */
export async function addWant(
  pick: Pick,
  profileId?: string,
  scope?: Scope,
  mediaPathId?: string,
  tags?: TagEdits,
  releaseName?: string,
): Promise<{ want: Want }> {
  const want = await call<Want>("title_create", {
    kind: pick.kind,
    name: pick.name,
    year: pick.year,
    ids: idsOf(pick) ?? {},
    scope: isShow(pick.kind) ? scope : undefined,
    profile_id: profileId,
    media_path_id: mediaPathId,
    tags: tags?.added,
    tags_removed: tags?.removed,
    release_name: releaseName,
  });
  const ids = idsOf(pick);
  // Start_spacing_seconds spaces the worker's matches apart, so a second quick add would wait.
  if (ids == null || want.matched) return { want };
  try {
    const { title } = await call<TitleUpdateOutput>("title_update", { title_id: want.title.id, match_ids: ids });
    const read = await call<TitleReadOutput>("title_read", { title_id: title.id, seasons: [] });
    return { want: read.want ?? want };
  } catch {
    return { want };
  }
}

export function SearchBar() {
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [activeKey, setActiveKey] = useState<string>();
  const [added, setAdded] = useState<Record<string, Added>>({});
  const [adding, setAdding] = useState<Pick>();
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const { path } = useLocation();
  const { name, year } = parse(text);
  const local = useLocal(name, year);
  const found = useFound(name, year);

  useEffect(() => {
    const focus = () => {
      input.current?.focus();
      input.current?.select();
    };
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
      if (typingIn(event.target)) return;
      event.preventDefault();
      focus();
    };
    const onPointer = (event: PointerEvent) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    const early = searchDrawn();
    if (early !== undefined) {
      setText(early);
      setOpen(early !== "");
      focus();
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener(FOCUS, focus);
    document.addEventListener("pointerdown", onPointer);
    return () => {
      searchGone();
      window.removeEventListener("keydown", onKey);
      window.removeEventListener(FOCUS, focus);
      document.removeEventListener("pointerdown", onPointer);
    };
  }, []);
  // A page opened from the panel, or by Back, closes it.
  useEffect(() => setOpen(false), [path]);
  useEffect(() => setActiveKey(undefined), [text]);

  const leave = () => {
    setOpen(false);
    input.current?.blur();
  };
  const go = (to: string) => {
    leave();
    setText("");
    navigate(to);
  };
  // Back to the field the dialog was opened from, its list open again.
  const closeDialog = () => {
    setAdding(undefined);
    setOpen(true);
    input.current?.focus();
  };
  // Added, the search ends: a list reopened under it would re-sort as it re-reads.
  const add = (pick: Pick, profileId: string, scope?: Scope, mediaPathId?: string, tags?: TagEdits, releaseName?: string): Promise<boolean> => {
    const key = keyOf(pick);
    if (added[key]?.status === "adding") return Promise.resolve(false);
    setAdded((now) => ({ ...now, [key]: { status: "adding" } }));
    return addWant(pick, profileId, scope, mediaPathId, tags, releaseName).then(
      () => {
        setAdded(({ [key]: _, ...rest }) => rest);
        setAdding(undefined);
        setOpen(false);
        setText("");
        announceChange();
        return true;
      },
      (e: unknown) => {
        setAdded((now) => ({ ...now, [key]: { status: "failed", error: toOperationError(e) } }));
        return false;
      },
    );
  };
  const open_ = (pick: Pick) => {
    const last = added[keyOf(pick)];
    if (last?.status !== "adding") {
      // A refusal answers the last try, not the next one.
      if (last) setAdded(({ [keyOf(pick)]: _, ...rest }) => rest);
      setAdding(pick);
    }
  };
  const choose = ({ result: { title, known } }: Row) => {
    const path = known && knownPath(known);
    if (path) go(path);
    else open_(pickOf(title));
  };

  const fresh = found.status === "ready" && found.name === name && found.year === year ? found.value : [];
  const rows = merge(local.value, fresh);
  const facts = apart(rows);
  const index = rows.findIndex((row) => row.key === activeKey);
  const current = index < 0 ? 0 : index;

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (adding) return;
    if (event.key === "Escape") {
      event.preventDefault();
      leave();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setOpen(true);
      if (rows.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActiveKey(rows[(current + step + rows.length) % rows.length]?.key);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const row = rows[current];
      if (row) choose(row);
    }
  };

  const shown = open && name !== "" && !adding;
  const activeRow = shown ? rows[current]?.key : undefined;
  const optionId = (key: string) => `search-${key.replace(/[^A-Za-z0-9_-]/g, "-")}`;
  const answered = found.status === "ready" && found.name === name && found.year === year;
  const asking = name.length >= 2 && found.status !== "failed" && !answered;
  const nothing = rows.length === 0 && local.settled && answered;

  return (
    <div className="search" ref={box}>
      <input
        ref={input}
        type="search"
        role="combobox"
        aria-label="Search films and shows"
        aria-expanded={shown}
        aria-controls="search-panel"
        aria-activedescendant={activeRow ? optionId(activeRow) : undefined}
        aria-keyshortcuts="/"
        placeholder="Search films and shows"
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onKeyDown={onKeyDown}
      />
      <kbd className="search-key" aria-hidden="true">
        /
      </kbd>
      {shown && (
        <div className="search-panel" id="search-panel" role="listbox" aria-label="Search results">
          {local.error && <ErrorBox error={local.error} />}
          <ul>
            {rows.map((row, at) => {
              const key = keyOf(pickOf(row.result.title));
              return (
                <ResultRow
                  key={row.key}
                  id={optionId(row.key)}
                  row={row}
                  fact={facts.get(row.key)}
                  active={at === current}
                  added={added[key]}
                  onChoose={() => choose(row)}
                  onHover={() => setActiveKey(row.key)}
                  onAsked={go}
                />
              );
            })}
          </ul>
          {asking && <p className="muted">Searching…</p>}
          {found.status === "failed" && <FoundFailed error={found.error} name={name} year={year} onPick={open_} />}
          {nothing && <p className="muted">Nothing found</p>}
        </div>
      )}
      {adding && (
        <AddDialog
          pick={adding}
          adding={added[keyOf(adding)]?.status === "adding"}
          error={failedOf(added[keyOf(adding)])}
          onAdd={add}
          onClose={closeDialog}
        />
      )}
    </div>
  );
}

type Local = { value: Found[]; settled: boolean; error?: OperationError };

/**
 * What Bowerbird already knows by that name, asked at every key; the last answer stays
 * shown until the next arrives, so the list does not blink while typing.
 */
function useLocal(name: string, year: number | undefined): Local {
  const [state, setState] = useState<Local>({ value: [], settled: true });
  useEffect(() => {
    if (!name) {
      setState({ value: [], settled: true });
      return;
    }
    setState((now) => ({ ...now, settled: false }));
    const abort = new AbortController();
    call<MetadataSearchOutput>("metadata_search", { local: true, name, year }, abort.signal).then(
      (found) => setState({ value: found.titles, settled: true }),
      (e: unknown) => !abort.signal.aborted && setState({ value: [], settled: true, error: toOperationError(e) }),
    );
    return () => abort.abort();
  }, [name, year]);
  return state;
}

type FoundState =
  | { status: "idle" | "loading" }
  | { status: "ready"; value: Found[]; name: string; year?: number }
  | { status: "failed"; error: OperationError };

/** After a pause in typing; a newer search cancels the one in flight. The server rate-limits the source. */
function useFound(name: string, year?: number): FoundState {
  const [state, setState] = useState<FoundState>({ status: "idle" });
  useEffect(() => {
    if (name.length < 2) {
      setState({ status: "idle" });
      return;
    }
    setState({ status: "loading" });
    const abort = new AbortController();
    const timer = setTimeout(() => {
      call<MetadataSearchOutput>("metadata_search", { name, year }, abort.signal).then(
        (found) =>
          !abort.signal.aborted && setState({ status: "ready", value: found.titles.slice(0, FOUND), name, year }),
        (e: unknown) => !abort.signal.aborted && setState({ status: "failed", error: toOperationError(e) }),
      );
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [name, year]);
  return state;
}

function ResultRow(props: {
  id: string;
  row: Row;
  fact?: string;
  active: boolean;
  added?: Added;
  onChoose: () => void;
  /** The pointer moved over the row: it takes the highlight the arrow keys move. */
  onHover: () => void;
  /** Asked again: to the Want's page. */
  onAsked: (path: string) => void;
}) {
  const { row, active, added } = props;
  const { title, known } = row.result;
  let state: ReactNode;
  // Nothing known of it yet: Add, a button of its own beside the row's.
  let addable = false;
  // Inside the row's button, which a question mark cannot be.
  const wanted = known?.want_state;
  // As its Library card reads it (BEHAVIORS 8.37).
  const noMatch = useNoMatch();
  if (known?.held && noMatch.has(known.title_id)) state = <StatePill state="needs_pick" label={NO_MATCH_LABEL} />;
  // "No Tracker" says why nothing is searched, not what the Title is: the row names the Title's state.
  else if (wanted === "no_tracker")
    state = known?.held ? (
      <StatePill state="available" />
    ) : (
      <StatePill state="searching" label={WANTED_LABEL} />
    );
  else if (wanted) state = <StatePill state={titleWantState(wanted, !!known?.held)} />;
  else if (known?.held) state = <StatePill state="available" />;
  else {
    addable = true;
    state = (known?.gone || known?.removed) && (
      <span className="search-state">
        {known?.gone && <span className="pill pill-trouble">{GONE_LABEL}</span>}
        {known?.removed && <span className="pill pill-off">{REMOVED_LABEL}</span>}
      </span>
    );
  }
  return (
    <li
      id={props.id}
      role="option"
      aria-selected={active}
      className={active ? "search-row on" : "search-row"}
      data-from={row.from}
      onMouseMove={active ? undefined : props.onHover}
    >
      <div className="search-line">
        <button type="button" className="search-main" disabled={added?.status === "adding"} onClick={props.onChoose}>
          <TitleResult title={title} fact={props.fact} />
          {state}
        </button>
        {addable && (
          <button
            type="button"
            className="control-small"
            tabIndex={-1}
            aria-label={`Add ${title.name}`}
            disabled={added?.status === "adding"}
            onClick={props.onChoose}
          >
            Add
          </button>
        )}
        {wanted && known?.want_id && known.ask_again && offers(wanted, "ask_again") && (
          <AskAgain title={title} scope={known.ask_again} onAsked={() => props.onAsked(`/titles/${known.title_id}`)} />
        )}
      </div>
      {added?.status === "failed" && <ErrorBox error={added.error} />}
    </li>
  );
}

/** The metadata source failed: its error, and adding by name, matched later. */
function FoundFailed(props: { error: OperationError; name: string; year?: number; onPick: (pick: Pick) => void }) {
  const { error, name, year } = props;
  return (
    <div className="search-failed">
      <ErrorBox error={error} />
      <div className="actions">
        {(["film", "show"] as Kind[]).map((kind) => (
          <button key={kind} type="button" onClick={() => props.onPick({ kind, name, year })}>
            Add “{withoutYear(name, year)}”{year ? ` (${year})` : ""} as {kindWord(kind).toLowerCase()}
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * Adding a Want: the Title's own Profile, else this person's Default, for a show its
 * episodes (`scope` when opened from a season or episode), and the Media path when there is more
 * than one or it is read-only, its Tags, and for a show its Numbering Tags, as `metadata_lookup` offers them.
 * Escape cancels; closing returns focus to what opened it.
 */
export function AddDialog(props: {
  pick: Pick;
  scope?: Scope;
  /** Opened from a Title already in the Library: its own Profile, which `title_create` would otherwise replace. */
  profileId?: string;
  onAdd: (pick: Pick, profileId: string, scope?: Scope, mediaPathId?: string, tags?: TagEdits, releaseName?: string) => Promise<boolean>;
  onClose: () => void;
  adding: boolean;
  /** Why the last Add was refused. */
  error?: OperationError;
}) {
  const { onAdd, onClose, adding, error } = props;
  const { pick } = props;
  const { kind } = pick;
  const show = isShow(kind);
  const choices = useChoices();
  const mediaPaths = useMediaPaths();
  // title_create refuses every Want then (BEHAVIORS 1.37).
  const noMediaPath = mediaPaths.status === "ready" && mediaPaths.value.media_paths.length === 0;
  const lookup = useLookup(pick);
  const [profile, setProfile] = useState<string | undefined>(props.profileId);
  const [scope, setScope] = useState<Scope>(props.scope ?? { selection: "all", future: true });
  const [media_path, setMediaPath] = useState<string>();
  const [numbering, setNumbering] = useState<Record<Tag, boolean>>({});
  const [edits, setEdits] = useState<TagEdits>(NO_TAGS);
  const [release, setRelease] = useState<ReleaseChoice>("best");
  // Kept with what it was listed for: another season or Profile lists other Releases.
  const [taken, setTaken] = useState<{ listed: string; name: string }>();
  const looked = lookup.status === "ready" ? lookup.value : undefined;
  const episodes = episodesOf(looked?.title.parts ?? []);
  const { wanted, skipped } = scopeSplit(scope, episodes);
  const boxes = (show ? Object.entries(NUMBERING_TAGS) : []).map(([tag, words]) => ({
    tag,
    ...words,
    ...numberingBox(tag, looked, numbering[tag]),
  }));
  const titleTags = { kind, tags: looked?.tags ?? [] };
  const turned = (on: boolean) => boxes.filter((box) => box.checked === on && box.given !== on).map((box) => box.tag);
  const tags: TagEdits = { added: [...edits.added, ...turned(true)], removed: [...edits.removed, ...turned(false)] };
  // Where its files go with those Tags; what was last read stays shown until it is.
  const placing = useLookup(pick, tags);
  const lastPlaced = useRef<MetadataLookupOutput>(undefined);
  if (placing.status === "ready") lastPlaced.current = placing.value;
  const placed = lastPlaced.current;
  const failed = [lookup, placing].find((one) => one.status === "failed");
  // A Numbering Tag typed or taken off turns its switch.
  const editTags = ({ added, removed }: TagEdits) => {
    const own = boxes.filter((box) => !box.fixed);
    const turn = own.flatMap(({ tag, given }) => (hasTag(added, tag) ? [[tag, true]] : given ? [[tag, !hasTag(removed, tag)]] : []));
    setNumbering((now) => ({ ...now, ...Object.fromEntries(turn) }));
    const others = (tags: Tag[]) => tags.filter((tag) => !own.some((box) => hasTag([box.tag], tag)));
    setEdits({ added: others(added), removed: others(removed) });
  };
  const chosen = profile ?? (choices.status === "ready" ? choices.value.new_want_profile_id : undefined);
  const choice = placed?.media_path_choice;
  const offered = placed && choice ? mediaPathPick(placed.media_paths, choice) : undefined;
  const pickable = offered !== undefined && !offered.fixed && offered.offers.length > 1;
  const filmMinutes = show ? undefined : looked?.title.parts[0]?.running_minutes;
  const keptFiles = looked?.known?.kept ?? 0;
  // Sent only when it differs from metadata_lookup's choice: left alone, its Kind and Tags choose the Media path.
  const picked = media_path ?? offered?.preselected;
  const mediaPathId = picked !== choice?.media_path_id ? picked : undefined;
  const unwritable = !!offered && offered.preselected === undefined;
  const ids = idsOf(pick);
  const pickScope: Scope = show ? scope : { selection: "all", future: false };
  const outParts = (looked?.title.parts ?? []).map(({ season, number }, at) => ({
    season,
    number,
    out: !!looked?.out[at],
  }));
  // A pick needs the Title's ids to search for it, and a show one season.
  const pickAt = ids && looked ? pickAtOf(kind, pickScope, outParts) : undefined;
  const notOut = !!ids && !!looked && !pickAt && scopeAt(kind, pickScope) !== undefined;
  const list = useReleaseList(
    { kind, ids: ids ?? { tmdb_id: null, tvdb_id: null, imdb_id: null }, profile_id: chosen ?? "", tags: tags.added, tags_removed: tags.removed },
    pickAt,
    release === "pick" && !!chosen,
  );
  // On a show's Scope of nothing or several, Choose stays chosen and Add waits.
  const kept = show && !notOut && release === "pick";
  const asked: ReleaseChoice = pickAt || kept ? release : "best";
  // With nothing to pick, Choose stays chosen and Add sends Best (BEHAVIORS 1.14).
  const releaseChoice = pickAt ? addedWith(asked, list.listed) : asked;
  const listed = JSON.stringify([pickAt, chosen, tags.added, tags.removed]);
  const releaseName = taken?.listed === listed ? taken.name : undefined;
  const summary = show && episodes.length > 0;
  const future = scope.future && offersNewEpisodes(looked?.title.status);
  // The summary then reads Nothing, which is the reason.
  const none = summary && wanted.length === 0 && !future;
  const waits = none ? "Nothing" : pickWaits(releaseChoice, pickAt, wanted.length, list.listed, releaseName);
  const ready = !!chosen && lookup.status !== "loading" && !adding && !unwritable && !noMediaPath && waits === null;
  const send = () =>
    ready && chosen
      ? onAdd(pick, chosen, show ? scope : undefined, mediaPathId, tags, releaseChoice === "pick" ? releaseName : undefined)
      : Promise.resolve(false);
  // The press on Add that leaves the Tag box adds its Tag, so Add waits for that Tag's Media path and then sends it.
  const placeRead = placing.status !== "loading";
  const newest = useRef(send);
  newest.current = send;
  const waiting = useRef<() => void>(undefined);
  useEffect(() => {
    if (placeRead) waiting.current?.();
  }, [placeRead]);
  const submit = async () => {
    if (!placeRead) await new Promise<void>((read) => (waiting.current = read));
    return newest.current();
  };
  const nothing = notOut ? STATES.unreleased.word : asked === "pick" ? headWords(list) : null;
  // Drawn under every episode, so it scrolls into view.
  const drawn = asked === "pick" && (list.loaded.status === "failed" || (list.loaded.status === "ready" && !!list.loaded.value));
  const picker = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (drawn) picker.current?.scrollIntoView({ block: "nearest" });
  }, [drawn, listed]);
  return (
    <Dialog
      label={`Add ${pick.name}`}
      className={asked === "pick" ? "add-dialog picking" : "add-dialog"}
      loading={lookup.status === "loading" || (placing.status === "loading" && !placed) || choices.status === "loading"}
      head={
        <div className="dialog-head">
          <Poster url={pick.poster} small />
          <div>
            <h2>{withoutYear(pick.name, pick.year)}</h2>
            <p className="meta">
              <KindTag kind={kind} />
              <Year year={pick.year} />
            </p>
          </div>
        </div>
      }
      submit="Add"
      ready={ready}
      actions={
        <>
          {/* Beside Add, so a long season list never scrolls it out of sight. */}
          {summary && <ScopePreview wanted={wanted} skipped={skipped} future={future} />}
          {waits && !none && <span className="muted">{waits}</span>}
          {/* Files already in a read-only Media path: its pill is the reason, though others may be writable. */}
          {unwritable
            ? !offered?.fixed && <FieldError aside>No writable Media path</FieldError>
            : error &&
              !adding && (
                <FieldError aside role="alert">{errorWords(error)}</FieldError>
              )}
        </>
      }
      onSubmit={submit}
      onClose={onClose}
    >
      <dl className="facts">
        <dt>
          <label htmlFor="add-profile">Profile</label>
        </dt>
        <dd>
          {chosen !== undefined && (
            <ProfileSelect
              id="add-profile"
              value={chosen}
              onChange={setProfile}
              minutes={filmMinutes}
            />
          )}
        </dd>
        {noMediaPath && (
          <>
            <dt>Media path</dt>
            <dd>
              <Link to="/settings/storage">{NO_MEDIA_PATH_LABEL}</Link>
            </dd>
          </>
        )}
        {offered && (
          <>
            <dt>{pickable ? <label htmlFor="add-media-path">Media path</label> : "Media path"}</dt>
            <dd>
              {pickable ? (
                <div className="path-pick-line">
                  <select
                    id="add-media-path"
                    value={picked ?? choice?.media_path_id}
                    disabled={unwritable}
                    // The rules' own choice again is no pick: it follows the Tags.
                    onChange={(e) => setMediaPath(e.target.value === offered.preselected ? undefined : e.target.value)}
                  >
                    {offered.offers.map(({ media_path_id: id, read_only }) => (
                      <option key={id} value={id} disabled={read_only}>
                        {read_only ? `${id} · Read-only` : id}
                      </option>
                    ))}
                  </select>
                  {placing.status === "loading" && media_path === undefined && (
                    <Spinner label="Reading the Media path" />
                  )}
                </div>
              ) : (
                <>
                  {choice?.media_path_id}
                  {offered.offers[0]?.read_only && (
                    <>
                      {" "}
                      <span className="pill pill-trouble">Read-only</span>
                    </>
                  )}
                </>
              )}
            </dd>
          </>
        )}
        <dt>Tags</dt>
        <dd>
          <TagEditor
            of={titleTags}
            listed={titleTags.tags.filter((tag) => !boxes.some((box) => box.tag === tag))}
            edits={{ added: edits.added, removed: tags.removed }}
            onEdit={editTags}
          />
        </dd>
        {keptFiles > 0 && (
          <>
            <dt>
              On disk <Help tip="search.on_disk" about="On disk" />
            </dt>
            <dd>{countOf(keptFiles, "file")}</dd>
          </>
        )}
        <dt>Release</dt>
        <dd>
          <Segmented label="Release" radio>
            {(["best", "pick"] as const).map((one) => (
              <Segment key={one} on={asked === one} disabled={one === "pick" && asked !== "pick" && !pickAt} onClick={() => setRelease(one)}>
                {RELEASE_CHOICE_LABEL[one]}
              </Segment>
            ))}
          </Segmented>
          {show && <Help tip="search.pick_release" about={RELEASE_CHOICE_LABEL.pick} />}
          {nothing && <span className="muted"> {nothing}</span>}
        </dd>
        {boxes.map(({ tag, label, checked, fixed }) => (
          <Fragment key={tag}>
            <dt>
              {label} <Help tip={`tag.${tag}`} about={label} />
            </dt>
            <dd>
              <Checkbox type="switch"
                on={checked}
                label={label}
                disabled={fixed}
                onChange={(on) => setNumbering((now) => ({ ...now, [tag]: on }))}
              />
            </dd>
          </Fragment>
        ))}
      </dl>
      {failed?.status === "failed" && <ErrorBox error={failed.error} />}
      {show && <ScopePicker episodes={episodes} scope={scope} onChange={setScope} status={looked?.title.status} />}
      {drawn && (
        <div ref={picker}>
          {list.loaded.status === "failed" && <ErrorBox error={list.loaded.error} />}
          {list.loaded.status === "ready" && list.loaded.value && (
            <div className="add-pick">
              <TrackerLine list={list.loaded.value} />
              <ReleasePicker list={list.loaded.value} season={pickAt?.season !== undefined} picked={releaseName} onPick={(release) => setTaken(release && { listed, name: release.name })} />
            </div>
          )}
        </div>
      )}
    </Dialog>
  );
}
