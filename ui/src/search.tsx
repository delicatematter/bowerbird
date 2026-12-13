// The header's search bar. It never lists the Library: it answers from what Bowerbird
// already knows at every key (`title_search` with `local`), then from the metadata source
// once typing pauses, in one list with each title once. A result Bowerbird holds or wants
// shows its state and opens it; any other opens the add dialog. Every step is an operation
// an agent calls the same way.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { call, type OperationError } from "./api";
import { MetadataLine } from "./attribution";
import {
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  WantPill,
  announceChange,
  forget,
  toOperationError,
  useChoices,
  useLoad,
} from "./common";
import { mediaPathPick } from "./media-path-pick";
import { ProfileSelect } from "./profile-select";
import { navigate, useLocation } from "./router";
import { ScopePicker, ScopePreview, type Episode } from "./scope";
import { scopeCounts } from "./scope-adding";
import type {
  ExternalIds,
  PartNumber,
  Found,
  Known,
  Kind,
  Scope,
  TitleLookupOutput,
  TitleMetadata,
  TitleSearchOutput,
  Want,
  WantMatchOutput,
} from "./types";
import { GONE_LABEL, kindWord, errorWords, isShow, offeredKind } from "./words";

const FOCUS = "bowerbird:focus-search";
/** #346: the local answer at every key, the metadata source after this pause. */
const PAUSE_MS = 500;
const FOUND = 8;

/** Puts the cursor in the search bar, as `/` does. */
function focusSearch() {
  window.dispatchEvent(new Event(FOCUS));
}

export function SearchLink({ children }: { children: ReactNode }) {
  return (
    <button type="button" className="link" onClick={focusSearch}>
      {children}
    </button>
  );
}

/** "dune 2021": the name, and a trailing year to narrow by. */
function parse(text: string): { name: string; year?: number } {
  const match = /^(.*\S)\s+((?:19|20)\d\d)$/.exec(text.trim());
  return match?.[1] && match[2] ? { name: match[1], year: Number(match[2]) } : { name: text.trim() };
}

/** A search result, a Title's page, or a name typed by hand that waits to be matched. */
export type Pick = { kind: Kind; name: string; year?: number; ids?: ExternalIds; poster?: string | null };

const pickOf = (title: TitleMetadata): Pick => ({
  kind: offeredKind(title.kind),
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
  `${isShow(pick.kind) ? "show" : "film"}:${pick.ids?.tmdb_id ?? pick.ids?.tvdb_id ?? pick.ids?.imdb_id ?? pick.name}`;

type Added = { status: "adding" } | { status: "added"; want: Want } | { status: "failed"; error: OperationError };

const failedOf = (added?: Added) => (added?.status === "failed" ? added.error : undefined);

/** The Want is saved even when matching fails: it shows as not matched, and Bowerbird retries. */
export async function addWant(pick: Pick, profileId?: string, scope?: Scope, mediaPathId?: string): Promise<{ want: Want }> {
  const want = await call<Want>("want_add", {
    kind: pick.kind,
    name: pick.name,
    year: pick.year,
    ids: idsOf(pick) ?? {},
    scope: isShow(pick.kind) ? scope : undefined,
    profile_id: profileId,
    media_path_id: mediaPathId,
  });
  // The add may have changed the user's New Want Profile: the next Add dialog must not start on the old one.
  forget("profile_list");
  const ids = idsOf(pick);
  // #763: start_spacing_seconds spaces the worker's matches apart, so a second quick add would wait.
  if (ids == null || want.matched) return { want };
  try {
    const matched = await call<WantMatchOutput>("want_match", { want_id: want.id, ...ids });
    return { want: matched.want };
  } catch {
    return { want };
  }
}

/** Near enough to `title::comparable` to tell one title in two answers. */
function comparable(name: string): string {
  return name
    .toLowerCase()
    .replace(/&/g, "and")
    .replace(/ß/g, "ss")
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .replace(/[^\p{L}\p{N}]/gu, "");
}

const group = (kind: Kind) => (isShow(kind) ? "show" : "film");
const idKey = (title: TitleMetadata) =>
  title.ids.tmdb_id != null
    ? `tmdb:${group(title.kind)}:${title.ids.tmdb_id}`
    : title.ids.tvdb_id != null
      ? `tvdb:${group(title.kind)}:${title.ids.tvdb_id}`
      : undefined;
const nameKey = (title: TitleMetadata) => `name:${group(title.kind)}:${comparable(title.name)}:${title.year ?? ""}`;

/** A result, under the key it first showed with, and which answers listed it. */
type Row = { key: string; result: Found; from: "local" | "metadata" | "both" };

/**
 * The local answer in its order, then the metadata source's titles it lacks. A metadata
 * result for a listed title fills that row in where it is, so nothing moves under the
 * pointer. One title: the same TMDB or TVDB id, else Kind, name and year for a Title not matched yet.
 */
function merge(local: Found[], found: Found[]): Row[] {
  const rows: Row[] = local.map((result) => ({
    key: idKey(result.title) ?? result.known?.title_id ?? nameKey(result.title),
    result,
    from: "local",
  }));
  for (const result of found) {
    const id = idKey(result.title);
    const same = rows.find(
      ({ result: { title } }) =>
        (id !== undefined && idKey(title) === id) || (idKey(title) === undefined && nameKey(title) === nameKey(result.title)),
    );
    if (!same) {
      rows.push({ key: id ?? nameKey(result.title), result, from: "metadata" });
    } else if (same.from === "local") {
      same.result = { title: result.title, known: same.result.known ?? result.known };
      same.from = "both";
    }
  }
  return rows;
}

/** Where a result Bowerbird holds or wants opens: the Library's page while held, else its Want. */
function knownPath(known: Known): string | undefined {
  if (!known.held && !known.want_id) return undefined;
  if (!known.held && known.want_id) return `/wants/${known.want_id}`;
  return `/titles/${known.title_id}`;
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
  const local = useLocal(name, year, added);
  const found = useFound(name, year);

  useEffect(() => {
    const focus = () => {
      input.current?.focus();
      input.current?.select();
    };
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable], [role=dialog]")) return;
      event.preventDefault();
      focus();
    };
    const onPointer = (event: PointerEvent) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener(FOCUS, focus);
    document.addEventListener("pointerdown", onPointer);
    return () => {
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
  const add = (pick: Pick, profileId: string, scope?: Scope, mediaPathId?: string) => {
    const key = keyOf(pick);
    if (added[key]?.status === "adding" || added[key]?.status === "added") return;
    setAdded((now) => ({ ...now, [key]: { status: "adding" } }));
    addWant(pick, profileId, scope, mediaPathId).then(
      (done) => {
        setAdded((now) => ({ ...now, [key]: { status: "added", ...done } }));
        closeDialog();
        announceChange();
      },
      (e: unknown) => setAdded((now) => ({ ...now, [key]: { status: "failed", error: toOperationError(e) } })),
    );
  };
  const open_ = (pick: Pick) => {
    const done = added[keyOf(pick)];
    if (done?.status === "added") go(`/wants/${done.want.id}`);
    else if (done?.status !== "adding") {
      // A refusal answers the last try, not the next one.
      if (done) setAdded(({ [keyOf(pick)]: _, ...rest }) => rest);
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
        placeholder="Search films and shows  /"
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onKeyDown={onKeyDown}
      />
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
                  active={at === current}
                  added={added[key]}
                  onChoose={() => choose(row)}
                />
              );
            })}
          </ul>
          {asking && <p className="muted search-asking">Searching…</p>}
          {found.status === "failed" && <FoundFailed error={found.error} name={name} year={year} onPick={open_} />}
          {nothing && <p className="muted">Nothing found</p>}
          <MetadataLine />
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
function useLocal(name: string, year: number | undefined, added: Record<string, Added>): Local {
  const [state, setState] = useState<Local>({ value: [], settled: true });
  const wanted = Object.values(added).filter((a) => a.status === "added").length;
  useEffect(() => {
    if (!name) {
      setState({ value: [], settled: true });
      return;
    }
    setState((now) => ({ ...now, settled: false }));
    const abort = new AbortController();
    call<TitleSearchOutput>("title_search", { local: true, name, year }, abort.signal).then(
      (found) => setState({ value: found.titles, settled: true }),
      (e: unknown) => !abort.signal.aborted && setState({ value: [], settled: true, error: toOperationError(e) }),
    );
    return () => abort.abort();
  }, [name, year, wanted]);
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
      const search = (kind: Kind) =>
        call<TitleSearchOutput>("title_search", { kind, name, year }, abort.signal).then((found) => found.titles);
      Promise.allSettled([search("film"), search("show")]).then(([films, shows]) => {
        if (abort.signal.aborted) return;
        const lists = [films, shows].flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
        const failed = [films, shows].find((r) => r.status === "rejected");
        if (lists.length === 0 && failed?.status === "rejected") {
          setState({ status: "failed", error: toOperationError(failed.reason) });
          return;
        }
        // Each list is best first: take turns, so the best film and the best show lead.
        const merged: Found[] = [];
        for (let i = 0; merged.length < FOUND && lists.some((list) => i < list.length); i++) {
          for (const list of lists) if (list[i] && merged.length < FOUND) merged.push(list[i] as Found);
        }
        setState({ status: "ready", value: merged, name, year });
      });
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [name, year]);
  return state;
}

function ResultRow(props: { id: string; row: Row; active: boolean; added?: Added; onChoose: () => void }) {
  const { row, active, added } = props;
  const { title, known } = row.result;
  let state: ReactNode;
  if (added?.status === "added") state = <WantPill state={added.want.state} />;
  else if (known?.want_state) state = <WantPill state={known.want_state} />;
  else if (known?.held) state = <WantPill state="available" />;
  else
    state = (
      <span className="search-state">
        {known?.gone && <span className="pill pill-trouble">{GONE_LABEL}</span>}
        <span className="search-add">Add</span>
      </span>
    );
  return (
    <li
      id={props.id}
      role="option"
      aria-selected={active}
      className={active ? "search-row on" : "search-row"}
      data-from={row.from}
    >
      <div className="search-line">
        <button type="button" className="search-main" disabled={added?.status === "adding"} onClick={props.onChoose}>
          <Poster name={title.name} url={title.poster} small />
          <span className="result-words">
            <span>
              <span className="card-name">{title.name}</span>{" "}
              <span className="muted">({title.year ?? "year unknown"})</span> <KindTag kind={title.kind} />
            </span>
            {!known && title.original_name && title.original_name !== title.name && (
              <span className="muted">Originally “{title.original_name}”</span>
            )}
            {!known && title.overview && <span className="overview">{title.overview}</span>}
          </span>
          {state}
        </button>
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
            Add “{name}”{year ? ` (${year})` : ""} as {kindWord(kind).toLowerCase()}
          </button>
        ))}
      </div>
    </div>
  );
}

/**
 * Adding a Want: the Profile this person used last (else the Library's default), for a show its
 * episodes (`scope` when opened from a season or episode), and the Media path when there is more
 * than one or it is read-only, as `title_lookup` offers them. Enter adds, Escape cancels; closing
 * returns focus to what opened it.
 */
export function AddDialog(props: {
  pick: Pick;
  scope?: Scope;
  /** Opened from a Title already in the Library: its own Profile, which `want_add` would otherwise replace. */
  profileId?: string;
  /** Episodes in the Library, from the Title page. */
  held?: PartNumber[];
  /** The Title has a Want, which `want_add` changes. */
  changing?: boolean;
  onAdd: (pick: Pick, profileId: string, scope?: Scope, mediaPathId?: string) => void;
  onClose: () => void;
  adding: boolean;
  /** Why the last Add was refused. */
  error?: OperationError;
}) {
  const { onAdd, onClose, adding, error } = props;
  // #465 (anime), #466 (daily): each Tag is offered here once it is proved on a real show.
  const { pick } = props;
  const { kind } = pick;
  const show = isShow(kind);
  const choices = useChoices();
  const lookup = useLoad<TitleLookupOutput | undefined>(
    `title_lookup:${kind}:${keyOf(pick)}`,
    async () => {
      const ids = idsOf(pick);
      return ids == null ? undefined : call<TitleLookupOutput>("title_lookup", { kind, ...ids });
    },
    false,
  );
  const [profile, setProfile] = useState<string | undefined>(props.profileId);
  const [scope, setScope] = useState<Scope>(props.scope ?? { selection: "all", future: true });
  const [media_path, setMediaPath] = useState<string>();
  const looked = lookup.status === "ready" ? lookup.value : undefined;
  const held = props.held ?? [];
  const episodes: Episode[] = (looked?.title.parts ?? []).flatMap(({ season, number, name }) =>
    season != null && number != null
      ? [{ season, number, name, held: held.some((p) => p.season === season && p.number === number) }]
      : [],
  );
  const { wanted, skipped } = scopeCounts(scope, episodes);
  const chosen = profile ?? (choices.status === "ready" ? choices.value.new_want_profile_id : undefined);
  const choice = looked?.media_path_choice;
  const offered = looked && choice ? mediaPathPick(looked.media_paths, choice) : undefined;
  const filmMinutes = show ? undefined : looked?.title.parts[0]?.running_minutes;
  // Sent only when it differs from title_lookup's choice: left alone, the placement rules choose the Media path.
  const picked = media_path ?? offered?.preselected;
  const mediaPathId = picked !== choice?.media_path_id ? picked : undefined;
  const unwritable = !!offered && offered.preselected === undefined;
  const ready = !!chosen && lookup.status !== "loading" && !adding && !unwritable;
  const form = useRef<HTMLFormElement>(null);
  // The dialog holds the keys from the start, so Enter adds without a click. The page behind
  // stays put while it is open.
  useEffect(() => {
    const opener = document.activeElement;
    const media_path = document.documentElement;
    const overflow = media_path.style.overflow;
    media_path.style.overflow = "hidden";
    form.current?.focus();
    return () => {
      media_path.style.overflow = overflow;
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);
  const verb = props.changing ? "Change" : "Add";

  // In the body: inside the header's stacking context the backdrop could not cover the page.
  return createPortal(
    <div className="dialog-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        ref={form}
        tabIndex={-1}
        className="dialog add-dialog"
        role="dialog"
        aria-modal="true"
        aria-label={`${verb} ${pick.name}`}
        onKeyDown={(e) => {
          const target = e.target as HTMLElement;
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          } else if (e.key === "Enter" && !target.closest("button, select, textarea")) {
            e.preventDefault();
            e.currentTarget.requestSubmit();
          }
        }}
        onSubmit={(e) => {
          e.preventDefault();
          if (ready && chosen) onAdd(pick, chosen, show ? scope : undefined, mediaPathId);
        }}
      >
        <div className="dialog-head">
          <Poster name={pick.name} url={pick.poster} small />
          <div>
            <h2>{pick.name}</h2>
            <p className="meta">
              <KindTag kind={kind} />
              {pick.year != null ? <span className="figure">{pick.year}</span> : "Year unknown"}
            </p>
          </div>
        </div>
        <dl className="facts">
          <dt>
            <label htmlFor="add-profile">Profile</label>
          </dt>
          <dd>{chosen !== undefined && <ProfileSelect id="add-profile" value={chosen} onChange={setProfile} minutes={filmMinutes} />}</dd>
          {offered && (offered.offers.length > 1 || offered.preselected !== choice?.media_path_id) && (
            <>
              <dt>
                <label htmlFor="add-media-path">Media path</label>
              </dt>
              <dd>
                {!offered.fixed && offered.offers.length > 1 ? (
                  <select
                    id="add-media_path"
                    value={picked ?? choice?.media_path_id}
                    disabled={unwritable}
                    onChange={(e) => setMediaPath(e.target.value)}
                  >
                    {offered.offers.map(({ media_path_id: id, read_only }) => (
                      <option key={id} value={id} disabled={read_only}>
                        {read_only ? `${id} · Read-only` : id}
                      </option>
                    ))}
                  </select>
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
        </dl>
        {lookup.status === "failed" && <ErrorBox error={lookup.error} />}
        {show && (
          <>
            {lookup.status === "loading" && <Loading />}
            {lookup.status !== "loading" && (
              <div className="dialog-scroll">
                <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
              </div>
            )}
            {episodes.length > 0 && <ScopePreview wanted={wanted} skipped={skipped} />}
          </>
        )}
        <div className="actions">
          <button type="submit" className="primary" disabled={!ready}>
            {verb}
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          {/* Files already in a read-only Media path: its pill is the reason, though others may be writable. */}
          {unwritable ? (
            !offered?.fixed && <span className="field-error">No writable media_path</span>
          ) : (
            error &&
            !adding && (
              <span className="field-error" role="alert">
                {errorWords(error)}
              </span>
            )
          )}
        </div>
      </form>
    </div>,
    document.body,
  );
}
