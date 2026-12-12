// The header's search bar. It never lists the Library: it answers from what Bowerbird
// already knows at every key (`title_search` with `local`), then from the metadata source
// once typing pauses, in one list with each title once. A result Bowerbird holds or wants
// is marked so and opens it; any other is wanted in one step. Every step is an operation an
// agent calls the same way.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { MetadataLine } from "./attribution";
import { ErrorBox, KindTag, Loading, Poster, Tags, announceChange, toOperationError, useChoices, useLoad } from "./common";
import { Link, navigate, useLocation } from "./router";
import { ScopePicker, ScopePreview, inScope, type Episode } from "./scope";
import type {
  ExternalIds,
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
import { KIND_LABEL, isShow, placementWords, profileWords } from "./words";

const FOCUS = "bowerbird:focus-search";
/** #346: the local answer at every key, the metadata source after this pause. */
const PAUSE_MS = 500;
const FOUND = 8;
const SHOW_KINDS: Kind[] = ["show", "daily_show", "anime"];

/** Puts the cursor in the search bar, as `/` does. */
export function focusSearch() {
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

/** A search result, or a name typed by hand that waits to be matched. */
type Pick = { kind: Kind; name: string; year?: number; ids?: ExternalIds; poster?: string | null };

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
  `${isShow(pick.kind) ? "show" : "film"}:${pick.ids?.tmdb_id ?? pick.ids?.tvdb_id ?? pick.ids?.imdb_id ?? pick.name}`;

type Added = { status: "adding" } | { status: "added"; want: Want; note?: string } | { status: "failed"; error: OperationError };

/** The Want is saved even when matching fails: that is a note, and Bowerbird retries. */
async function addWant(pick: Pick, profileId?: string, scope?: Scope): Promise<{ want: Want; note?: string }> {
  const want = await call<Want>("want_add", {
    kind: pick.kind,
    name: pick.name,
    year: pick.year,
    ids: idsOf(pick) ?? {},
    scope: isShow(pick.kind) ? scope : undefined,
    profile_id: profileId,
  });
  const ids = idsOf(pick);
  if (ids == null || want.matched) return { want };
  try {
    const matched = await call<WantMatchOutput>("want_match", { want_id: want.id, ...ids });
    return { want: matched.want };
  } catch (e) {
    return {
      want,
      note: `matching it failed (${toOperationError(e).message}); it waits as not matched yet and Bowerbird tries again`,
    };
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

/** Where a result Bowerbird has opens: the Library's page while held, else its Want. */
function knownPath(known: Known): string {
  if (!known.held && known.want_id) return `/wants/${known.want_id}`;
  return `/titles/${known.title_id}`;
}

function knownWords(known: Known): string {
  if (known.held) return known.want_id ? "In the library, more wanted" : "In the library";
  return known.want_id ? "Already wanted" : "Not on disk";
}

export function SearchBar() {
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [activeKey, setActiveKey] = useState<string>();
  const [added, setAdded] = useState<Record<string, Added>>({});
  const [expanded, setExpanded] = useState<string>();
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
      if (target?.closest("input, textarea, select, [contenteditable]")) return;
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
  const add = (pick: Pick, profileId?: string, scope?: Scope) => {
    const key = keyOf(pick);
    if (added[key]?.status === "adding" || added[key]?.status === "added") return;
    setAdded((now) => ({ ...now, [key]: { status: "adding" } }));
    addWant(pick, profileId, scope).then(
      (done) => {
        setAdded((now) => ({ ...now, [key]: { status: "added", ...done } }));
        setExpanded(undefined);
        announceChange();
      },
      (e: unknown) => setAdded((now) => ({ ...now, [key]: { status: "failed", error: toOperationError(e) } })),
    );
  };
  const choose = ({ result: { title, known } }: Row) => {
    const pick = pickOf(title);
    const done = added[keyOf(pick)];
    if (done?.status === "added") go(`/wants/${done.want.id}`);
    else if (known) go(knownPath(known));
    else add(pick);
  };

  const fresh = found.status === "ready" && found.name === name && found.year === year ? found.value : [];
  const rows = merge(local.value, fresh);
  const index = rows.findIndex((row) => row.key === activeKey);
  const current = index < 0 ? 0 : index;

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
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

  const shown = open && name !== "";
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
                  expanded={expanded === key}
                  onExpand={() => setExpanded(expanded === key ? undefined : key)}
                  onChoose={() => choose(row)}
                  onAdd={add}
                />
              );
            })}
          </ul>
          {name.length < 2 && rows.length === 0 && local.settled && (
            <p className="muted">Type a little more of the name.</p>
          )}
          {asking && <p className="muted search-asking">Searching…</p>}
          {found.status === "failed" && (
            <FoundFailed error={found.error} name={name} year={year} added={added} onAdd={add} />
          )}
          {nothing && <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>}
          <MetadataLine />
        </div>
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

function ResultRow(props: {
  id: string;
  row: Row;
  active: boolean;
  added?: Added;
  expanded: boolean;
  onExpand: () => void;
  onChoose: () => void;
  onAdd: (pick: Pick, profileId?: string, scope?: Scope) => void;
}) {
  const { row, active, added, expanded } = props;
  const { title, known } = row.result;
  const pick = pickOf(title);
  let state: ReactNode;
  if (added?.status === "added") {
    state = <span className="known">Wanted</span>;
  } else if (known) {
    state = <span className="known">{knownWords(known)}</span>;
  } else if (added?.status === "adding") {
    state = <span className="muted">Adding…</span>;
  } else {
    state = <span className="search-add">+ Want</span>;
  }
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
              <span className="card-meta">({title.year ?? "year unknown"})</span> <KindTag kind={title.kind} />
            </span>
            {!known && title.original_name && title.original_name !== title.name && (
              <span className="muted">Originally “{title.original_name}”</span>
            )}
            {!known && title.overview && <span className="overview">{title.overview}</span>}
          </span>
          {state}
        </button>
        {!known && added?.status !== "added" && (
          <button
            type="button"
            className="search-more"
            aria-expanded={expanded}
            aria-label={`Choose the Profile${isShow(title.kind) ? " and episodes" : ""} for ${title.name}`}
            onClick={props.onExpand}
          >
            {expanded ? "▴" : "▾"}
          </button>
        )}
      </div>
      {added?.status === "added" && (
        <p className="notice">
          Wanted {title.name}
          {added.note && `, but ${added.note}`}.{" "}
          <Link to={`/wants/${added.want.id}`}>Open what is wanted</Link>
        </p>
      )}
      {added?.status === "failed" && <ErrorBox error={added.error} />}
      {expanded && !known && added?.status !== "added" && (
        <WantOptions pick={pick} adding={added?.status === "adding"} onAdd={props.onAdd} />
      )}
    </li>
  );
}

/** `title_lookup`'s suggestion, said and offered; never applied by itself. */
function Suggested({ kind, title, onTake }: { kind: Kind; title: TitleMetadata; onTake: (kind: Kind) => void }) {
  const what = title.facts.show_type === "news" ? "a news show" : "a talk show";
  const label = KIND_LABEL[kind].toLowerCase();
  return (
    <p className="notice">
      The metadata source calls this {what}: its episodes are known by the day they air, so it may be better wanted as a {label}.{" "}
      <button type="button" className="link" onClick={() => onTake(kind)}>
        Want it as a {label}
      </button>
    </p>
  );
}

/** The metadata source failed: say so, and offer to want it by name, matched later. */
function FoundFailed(props: {
  error: OperationError;
  name: string;
  year?: number;
  added: Record<string, Added>;
  onAdd: (pick: Pick) => void;
}) {
  const { error, name, year, added } = props;
  return (
    <div className="search-failed">
      <p>The metadata source could not be searched: {error.message}</p>
      {error.hint && <p className="muted">{error.hint}</p>}
      <p className="muted">You can still want it by name: it waits as not matched yet until the source finds it.</p>
      <div className="actions">
        {(["film", "show"] as Kind[]).map((kind) => {
          const pick: Pick = { kind, name, year };
          const done = added[keyOf(pick)];
          return done?.status === "added" ? (
            <Link key={kind} to={`/wants/${done.want.id}`}>
              Wanted “{name}” as a {KIND_LABEL[kind].toLowerCase()}
            </Link>
          ) : (
            <button key={kind} type="button" disabled={done?.status === "adding"} onClick={() => props.onAdd(pick)}>
              Want “{name}”{year ? ` (${year})` : ""} as a {KIND_LABEL[kind].toLowerCase()}
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** Before wanting: the Profile, for a show its kind and episodes, and where it would go. */
function WantOptions(props: { pick: Pick; adding: boolean; onAdd: (pick: Pick, profileId?: string, scope?: Scope) => void }) {
  const [kind, setKind] = useState(props.pick.kind);
  const pick = { ...props.pick, kind };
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
  const [profile, setProfile] = useState<string>();
  const [scope, setScope] = useState<Scope>({ selection: "all", future: true });
  const looked = lookup.status === "ready" ? lookup.value : undefined;
  const episodes: Episode[] = (looked?.title.parts ?? []).flatMap((part) =>
    part.season != null && part.number != null ? [{ season: part.season, number: part.number, name: part.name }] : [],
  );
  const wanted = episodes.filter((episode) => inScope(scope, episode)).length;
  const chosen =
    profile ?? (choices.status === "ready" ? choices.value.defaultProfileId : undefined);

  return (
    <div className="search-options">
      {show && (
        <div className="segmented" role="group" aria-label="Kind of show">
          {SHOW_KINDS.map((k) => (
            <button key={k} type="button" className={kind === k ? "on" : undefined} onClick={() => setKind(k)}>
              {KIND_LABEL[k]}
            </button>
          ))}
        </div>
      )}
      {lookup.status === "failed" && <ErrorBox error={lookup.error} />}
      {looked && (
        <p className="muted">
          {looked.placement ? placementWords(looked.placement) : "No library is set up yet."}
        </p>
      )}
      {looked && looked.tags.length > 0 && <Tags tags={looked.tags} />}
      {looked?.suggested_kind && <Suggested kind={looked.suggested_kind} title={looked.title} onTake={setKind} />}
      {choices.status === "loading" && <Loading />}
      {choices.status === "failed" && <ErrorBox error={choices.error} />}
      {choices.status === "ready" && (
        <div className="choices" role="radiogroup" aria-label="Profile">
          {choices.value.profiles.map((p) => (
            <label key={p.id} className={p.id === chosen ? "choice on" : "choice"}>
              <input type="radio" checked={p.id === chosen} onChange={() => setProfile(p.id)} />
              <span className="choice-name">
                {p.id}
                {p.origin === "config" && <span className="muted"> · yours</span>}
              </span>
              <span className="choice-words">{profileWords(p)}</span>
            </label>
          ))}
        </div>
      )}
      {show && (
        <>
          {lookup.status === "loading" && <Loading />}
          {lookup.status !== "loading" && <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />}
          {episodes.length > 0 && <ScopePreview wanted={wanted} skipped={episodes.length - wanted} />}
        </>
      )}
      <div className="actions">
        <button
          type="button"
          className="primary"
          disabled={props.adding || !chosen}
          onClick={() => props.onAdd(pick, chosen, show ? scope : undefined)}
        >
          {props.adding ? "Adding…" : show ? "Want this show" : "Want this film"}
        </button>
      </div>
    </div>
  );
}
