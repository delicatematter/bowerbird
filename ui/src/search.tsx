// The header's search bar: what Bowerbird holds or wants, then the metadata source's films and shows,
// each wanted in one step. Every step is an operation an agent calls the same way.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { TmdbLine } from "./attribution";
import { ErrorBox, KindTag, Loading, Poster, Tags, announceChange, toOperationError, useChoices, useLoad } from "./common";
import { Link, navigate, useLocation } from "./router";
import { ScopePicker, ScopePreview, inScope, type Episode } from "./scope";
import type {
  Found,
  Kind,
  Scope,
  TitleListOutput,
  TitleLookupOutput,
  TitleMetadata,
  TitleSearchOutput,
  TitleSummary,
  Want,
  WantMatchOutput,
} from "./types";
import { KIND_LABEL, isShow, placementWords, profileWords } from "./words";

const FOCUS = "bowerbird:focus-search";
const PAUSE_MS = 300;
const HELD = 5;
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
type Pick = { kind: Kind; name: string; year?: number; tmdb_id?: number; poster?: string | null };

const pickOf = (title: TitleMetadata): Pick => ({
  kind: title.kind,
  name: title.name,
  year: title.year ?? undefined,
  tmdb_id: title.ids.tmdb_id ?? undefined,
  poster: title.poster,
});

const keyOf = (pick: Pick) => `${isShow(pick.kind) ? "show" : "film"}:${pick.tmdb_id ?? pick.name}`;

type Added = { status: "adding" } | { status: "added"; want: Want; note?: string } | { status: "failed"; error: OperationError };

/** The Want is saved even when matching fails: that is a note, and Bowerbird retries. */
async function addWant(pick: Pick, profileId?: string, scope?: Scope): Promise<{ want: Want; note?: string }> {
  const want = await call<Want>("want_add", {
    kind: pick.kind,
    name: pick.name,
    year: pick.year,
    ids: pick.tmdb_id != null ? { tmdb_id: pick.tmdb_id } : {},
    scope: isShow(pick.kind) ? scope : undefined,
    profile_id: profileId,
  });
  if (pick.tmdb_id == null || want.matched) return { want };
  try {
    const matched = await call<WantMatchOutput>("want_match", { want_id: want.id, tmdb_id: pick.tmdb_id });
    return { want: matched.want };
  } catch (e) {
    return {
      want,
      note: `matching it failed (${toOperationError(e).message}); it waits as not matched yet and Bowerbird tries again`,
    };
  }
}

type Row = { key: string; choose: () => void };

/**
 * A held Title not matched yet has no tmdb id for `title_search` to know it by: the same kind,
 * name and year is it, so it opens rather than being wanted twice.
 */
function knownFrom(result: Found, held: TitleSummary[]): Found {
  if (result.known) return result;
  const { title } = result;
  const same = held.find(
    ({ title: h }) =>
      (h.ids.tmdb_id != null && h.ids.tmdb_id === title.ids.tmdb_id && isShow(h.kind) === isShow(title.kind)) ||
      (h.ids.tmdb_id == null &&
        isShow(h.kind) === isShow(title.kind) &&
        h.name.toLowerCase() === title.name.toLowerCase() &&
        h.year === title.year),
  );
  if (!same) return result;
  return { ...result, known: { title_id: same.title.id, want_id: null } };
}

type Held = { status: "idle" } | { status: "ready"; value: TitleSummary[]; text: string } | { status: "failed"; error: OperationError };

export function SearchBar() {
  const [text, setText] = useState("");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [added, setAdded] = useState<Record<string, Added>>({});
  const [expanded, setExpanded] = useState<string>();
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const { path } = useLocation();
  const { name, year } = parse(text);
  const held = useHeld(text.trim(), added);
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
  useEffect(() => setActive(0), [text]);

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

  const titles = held.status === "ready" ? held.value : [];
  const results = found.status === "ready" ? found.value.map((result) => knownFrom(result, titles)) : [];
  const rows: Row[] = [
    ...titles.map((summary) => ({ key: summary.title.id, choose: () => go(`/titles/${summary.title.id}`) })),
    ...results.map(({ title, known }) => {
      const pick = pickOf(title);
      const done = added[keyOf(pick)];
      const wanted = done?.status === "added" ? `/wants/${done.want.id}` : undefined;
      const to = wanted ?? (known && (known.want_id ? `/wants/${known.want_id}` : `/titles/${known.title_id}`));
      return { key: keyOf(pick), choose: () => (to ? go(to) : add(pick)) };
    }),
  ];
  const current = Math.min(active, Math.max(rows.length - 1, 0));

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      leave();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setOpen(true);
      if (rows.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((current + step + rows.length) % rows.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      rows[current]?.choose();
    }
  };

  const shown = open && text.trim() !== "";
  const activeKey = shown ? rows[current]?.key : undefined;
  const optionId = (key: string) => `search-${key.replace(/[^A-Za-z0-9_-]/g, "-")}`;

  return (
    <div className="search" ref={box}>
      <input
        ref={input}
        type="search"
        role="combobox"
        aria-label="Search the library and the metadata source"
        aria-expanded={shown}
        aria-controls="search-panel"
        aria-activedescendant={activeKey ? optionId(activeKey) : undefined}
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
          <h3>In Bowerbird</h3>
          {held.status === "failed" && <ErrorBox error={held.error} />}
          {held.status === "ready" && titles.length === 0 && (
            <p className="muted">Nothing in the library or wanted by that name.</p>
          )}
          <ul>
            {titles.map((summary, index) => (
              <HeldRow
                key={summary.title.id}
                id={optionId(summary.title.id)}
                summary={summary}
                active={index === current}
                onChoose={() => go(`/titles/${summary.title.id}`)}
              />
            ))}
          </ul>
          <h3>From the metadata source</h3>
          {name.length < 2 && <p className="muted">Type a little more of the name.</p>}
          {name.length >= 2 && found.status === "loading" && <Loading />}
          {found.status === "failed" && (
            <FoundFailed error={found.error} name={name} year={year} added={added} onAdd={add} />
          )}
          {found.status === "ready" && results.length === 0 && (
            <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>
          )}
          <ul>
            {results.map((result, index) => {
              const pick = pickOf(result.title);
              const key = keyOf(pick);
              return (
                <FoundRow
                  key={key}
                  id={optionId(key)}
                  result={result}
                  ours={titles.find((t) => t.title.id === result.known?.title_id)}
                  active={titles.length + index === current}
                  added={added[key]}
                  expanded={expanded === key}
                  onExpand={() => setExpanded(expanded === key ? undefined : key)}
                  onChoose={() => rows[titles.length + index]?.choose()}
                  onAdd={add}
                />
              );
            })}
          </ul>
          <TmdbLine />
        </div>
      )}
    </div>
  );
}

/** Titles in the Library or wanted whose name holds the text, held or not: at once, from Bowerbird. */
function useHeld(text: string, added: Record<string, Added>): Held {
  const [state, setState] = useState<Held>({ status: "idle" });
  const wanted = Object.values(added).filter((a) => a.status === "added").length;
  useEffect(() => {
    if (!text) {
      setState({ status: "idle" });
      return;
    }
    const abort = new AbortController();
    call<TitleListOutput>("title_list", { name: text, held: null, limit: HELD }, abort.signal).then(
      (listed) => setState({ status: "ready", value: listed.items, text }),
      (e: unknown) => !abort.signal.aborted && setState({ status: "failed", error: toOperationError(e) }),
    );
    return () => abort.abort();
  }, [text, wanted]);
  // Until title_list answers for the new text, the last answer is stale: Enter must not open it.
  return state.status === "ready" && state.text !== text ? { status: "idle" } : state;
}

type FoundState = { status: "idle" | "loading" } | { status: "ready"; value: Found[] } | { status: "failed"; error: OperationError };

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
        setState({ status: "ready", value: merged });
      });
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [name, year]);
  return state;
}

function HeldRow(props: { id: string; summary: TitleSummary; active: boolean; onChoose: () => void }) {
  const { summary, active, onChoose } = props;
  const { title } = summary;
  return (
    <li id={props.id} role="option" aria-selected={active} className={active ? "search-row on" : "search-row"}>
      <a
        href={`/titles/${title.id}`}
        className="search-main"
        onClick={(event) => {
          if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
          event.preventDefault();
          onChoose();
        }}
      >
        <Poster name={title.name} url={title.poster} small />
        <span className="result-words">
          <span>
            <span className="card-name">{title.name}</span>{" "}
            <span className="card-meta">({title.year ?? "year unknown"})</span> <KindTag kind={title.kind} />
          </span>
          <span className="muted">{heldWords(summary)}</span>
        </span>
      </a>
    </li>
  );
}

/** The Library is what is held: a Title wanted with nothing on disk is only wanted. */
function heldWords(summary: TitleSummary): string {
  if (!summary.held) return summary.want_count > 0 ? "Wanted" : "Not on disk";
  return summary.want_count > 0 ? "In the library, more wanted" : "In the library";
}

function FoundRow(props: {
  id: string;
  result: Found;
  /** The same Title among Bowerbird's, when the search listed it. */
  ours?: TitleSummary;
  active: boolean;
  added?: Added;
  expanded: boolean;
  onExpand: () => void;
  onChoose: () => void;
  onAdd: (pick: Pick, profileId?: string, scope?: Scope) => void;
}) {
  const { result, active, added, expanded } = props;
  const { title, known } = result;
  const pick = pickOf(title);
  let state: ReactNode;
  if (added?.status === "added") {
    state = <span className="known">Wanted</span>;
  } else if (known) {
    const wanted = known.want_id != null || (props.ours?.want_count ?? 0) > 0;
    state = (
      <span className="known">
        {props.ours?.held ? "Already in the library" : wanted ? "Already wanted" : props.ours ? "Not on disk" : "Already known"}
      </span>
    );
  } else if (added?.status === "adding") {
    state = <span className="muted">Adding…</span>;
  } else {
    state = <span className="search-add">+ Want</span>;
  }
  return (
    <li id={props.id} role="option" aria-selected={active} className={active ? "search-row on" : "search-row"}>
      <div className="search-line">
        <button type="button" className="search-main" disabled={added?.status === "adding"} onClick={props.onChoose}>
          <Poster name={title.name} url={title.poster} small />
          <span className="result-words">
            <span>
              <span className="card-name">{title.name}</span>{" "}
              <span className="card-meta">({title.year ?? "year unknown"})</span> <KindTag kind={title.kind} />
            </span>
            {title.original_name && title.original_name !== title.name && (
              <span className="muted">Originally “{title.original_name}”</span>
            )}
            {title.overview && <span className="overview">{title.overview}</span>}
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
      TMDB calls this {what}: its episodes are known by the day they air, so it may be better wanted as a {label}.{" "}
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
    `title_lookup:${kind}:${pick.tmdb_id}`,
    async () => (pick.tmdb_id == null ? undefined : call<TitleLookupOutput>("title_lookup", { kind, tmdb_id: pick.tmdb_id })),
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
