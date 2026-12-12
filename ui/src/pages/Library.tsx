import { useEffect, useRef, useState } from "react";
import mascot from "../../../assets/brand/mascot.svg";
import { MAX_PAGE, call } from "../api";
import {
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  Tags,
  remember,
  remembered,
  rereader,
  toOperationError,
  useLoad,
} from "../common";
import { liveDownload, onChange, useNow } from "../live";
import type { OperationError } from "../api";
import { Link, redirect, useLocation } from "../router";
import type { Kind, Resolution, RootListOutput, TitleListOutput, TitleSummary } from "../types";
import { SearchLink } from "../search";
import { useOnDiskWaiting } from "./OnDisk";
import { WarningLines } from "./Warnings";
import { PART_STATE_LABEL, downloadsLabel, helpLabel, inLibraryWords, notOutWords } from "../words";

const PAGE = 60;

const KINDS: { label: string; value: string; kinds: Kind[] }[] = [
  { label: "Everything", value: "", kinds: [] },
  { label: "Films", value: "film", kinds: ["film"] },
  { label: "Shows", value: "show", kinds: ["show", "daily_show", "anime"] },
];

const QUALITIES: { label: string; value: Resolution | "" }[] = [
  { label: "Any quality", value: "" },
  { label: "720p or better", value: "720p" },
  { label: "1080p or better", value: "1080p" },
  { label: "2160p", value: "2160p" },
];

/** The Library's filters, as its address holds them (`/?kind=film&tag=documentary`). */
type Filters = { name: string; kind: string; tags: string[]; root: string; quality: Resolution | "" };

function filtersOf(query: URLSearchParams): Filters {
  const quality = query.get("quality") ?? "";
  return {
    name: query.get("name") ?? "",
    kind: KINDS.some((k) => k.value === query.get("kind")) ? (query.get("kind") ?? "") : "",
    tags: query.getAll("tag"),
    root: query.get("root") ?? "",
    quality: QUALITIES.some((q) => q.value === quality) ? (quality as Resolution | "") : "",
  };
}

function addressOf(filters: Filters): string {
  const query = new URLSearchParams();
  if (filters.name) query.set("name", filters.name);
  if (filters.kind) query.set("kind", filters.kind);
  for (const tag of filters.tags) query.append("tag", tag);
  if (filters.root) query.set("root", filters.root);
  if (filters.quality) query.set("quality", filters.quality);
  const search = query.toString();
  return search ? `/?${search}` : "/";
}

/** As the server spells a Tag: lowercase, words joined by `-`. */
const tagOf = (typed: string) => typed.trim().toLowerCase().replace(/\s+/g, "-");

type Window = { titles: TitleSummary[]; total: number };

// The Library is what is held (`title_list`'s default): a Want with nothing on disk is on
// Wants only, and joins the grid when its first file is placed. The filters live in the
// address, replaced rather than pushed, so a reload keeps them and Back from a Title
// returns to them.
// Not useLoad: 'Show more' grows the list past one read, which useLoad's cache cannot hold.
export function Library() {
  const { query } = useLocation();
  const filters = filtersOf(query);
  const address = addressOf(filters);
  const setFilters = (next: Partial<Filters>) => redirect(addressOf({ ...filters, ...next }));
  const [typed, setTyped] = useState(filters.name);
  // The name this page last wrote: any other change to the address (Back, Clear) is typed over.
  const written = useRef(filters.name);
  useEffect(() => {
    if (filters.name === written.current) return;
    written.current = filters.name;
    setTyped(filters.name);
  }, [filters.name]);
  // The timer reads the filters live, so a filter changed while it waits is kept.
  const live = useRef(filters);
  live.current = filters;
  // Wait for a pause in typing so every keystroke is not a request.
  useEffect(() => {
    const timer = setTimeout(() => {
      const name = typed.trim();
      if (name === live.current.name) return;
      written.current = name;
      redirect(addressOf({ ...live.current, name }));
    }, 250);
    return () => clearTimeout(timer);
  }, [typed]);

  const key = `title_list:${address}`;
  const [list, setList] = useState<Window | undefined>(() => remembered<Window>(key));
  const [loading, setLoading] = useState(list === undefined);
  const [error, setError] = useState<OperationError>();
  // Bumped when the filters change, so an answer for the old list is dropped.
  const generation = useRef(0);
  const shown = useRef(list?.titles.length ?? 0);
  shown.current = list?.titles.length ?? 0;

  const page = (offset: number, limit: number) =>
    call<TitleListOutput>("title_list", {
      kinds: KINDS.find((k) => k.value === filters.kind)?.kinds ?? [],
      name: filters.name || undefined,
      tags: filters.tags,
      root_id: filters.root || undefined,
      min_resolution: filters.quality || undefined,
      offset,
      limit,
    });

  const keep = (next: Window) => {
    remember(key, next);
    setList(next);
  };

  // Re-reads every Title shown, from the top: a new film lands in its place by name, a
  // card that changed updates where it is, and one that no longer matches leaves.
  const reread = (started: number) => {
    const limit = Math.min(Math.max(shown.current, PAGE), MAX_PAGE);
    return page(0, limit).then(
      (fresh) => {
        if (generation.current !== started) return;
        setList((before) => {
          // Keep what lies past MAX_PAGE; a short answer means the list ended, so no stale tail.
          const tail = fresh.items.length === limit ? (before?.titles ?? []).slice(limit) : [];
          const next = { titles: [...fresh.items, ...tail], total: fresh.total };
          remember(key, next);
          return next;
        });
        setError(undefined);
      },
      (e: unknown) => {
        if (generation.current === started) setError(toOperationError(e));
      },
    );
  };

  useEffect(() => {
    const started = ++generation.current;
    const cached = remembered<Window>(key);
    setList(cached);
    setLoading(cached === undefined);
    setError(undefined);
    void reread(started).finally(() => generation.current === started && setLoading(false));
    const again = rereader(() => void reread(generation.current));
    const off = onChange((change) => {
      if (change.kind === "nudge" && change.nudge.name === "feed") return;
      // The cards draw a known Download's progress from the stream themselves.
      if (change.kind === "nudge" && change.nudge.name === "download") {
        const id = change.nudge.download.client_download_id;
        const known = remembered<Window>(key)?.titles.some((t) => t.downloads.some((d) => d.client_download_id === id));
        if (known) return;
      }
      if (change.kind === "event" && ["config_applied", "feed_gap", "warning_raised"].includes(change.event.name)) {
        return;
      }
      again.soon(change.kind === "nudge" ? 1000 : undefined);
    });
    return () => {
      again.stop();
      off();
    };
    // `page` reads exactly what `key` names.
  }, [key]);

  const more = () => {
    const started = ++generation.current;
    const current = () => generation.current === started;
    setLoading(true);
    page(list?.titles.length ?? 0, PAGE)
      .then((next) => {
        if (!current() || !list) return;
        keep({ titles: [...list.titles, ...next.items], total: next.total });
      })
      .catch((e: unknown) => current() && setError(toOperationError(e)))
      .finally(() => current() && setLoading(false));
  };

  const titles = list?.titles ?? [];
  const total = list?.total;
  const filtered = address !== "/";
  const clear = () => {
    written.current = "";
    setTyped("");
    redirect("/");
  };

  return (
    <section>
      <div className="page-head">
        <h1>Library</h1>
        {total !== undefined && (
          <span className="count">
            {total} {filtered ? "matching in the library" : "in the library"}
          </span>
        )}
      </div>
      <WarningLines />
      <UnmatchedPanel />
      <div className="toolbar library-filters">
        <div className="segmented" role="group" aria-label="Kind">
          {KINDS.map((option) => (
            <button
              key={option.label}
              className={option.value === filters.kind ? "on" : undefined}
              onClick={() => setFilters({ kind: option.value })}
            >
              {option.label}
            </button>
          ))}
        </div>
        <input
          type="search"
          aria-label="Filter by name"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <TagFilter
          tags={filters.tags}
          seen={titles.flatMap((summary) => summary.title.tags)}
          onChange={(tags) => setFilters({ tags })}
        />
        <RootFilter root={filters.root} onChange={(root) => setFilters({ root })} />
        <select
          aria-label="Quality held"
          value={filters.quality}
          onChange={(event) => setFilters({ quality: event.target.value as Resolution | "" })}
        >
          {QUALITIES.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        {filtered && (
          <button type="button" className="link clear-filters" onClick={clear}>
            Clear
          </button>
        )}
      </div>
      {error && <ErrorBox error={error} />}
      {!error && total === 0 && !loading && (
        filtered ? (
          <Empty title="Nothing matches">
            <p>
              Try another name or Tag, or{" "}
              <button type="button" className="link" onClick={clear}>
                clear the filters
              </button>
              .
            </p>
          </Empty>
        ) : (
          <Empty title="The library is empty">
            <img className="empty-mascot" src={mascot} alt="" />
            <p>
              <Link to="/settings/disk">Scan what is on disk</Link> to take in the films and shows already there, or{" "}
              <SearchLink>search for a film or show</SearchLink> to want it. What is wanted waits on{" "}
              <Link to="/wants">Wants</Link> until its first file arrives.
            </p>
          </Empty>
        )
      )}
      <ul className="grid">
        {titles.map((summary) => (
          <TitleCard key={summary.title.id} summary={summary} />
        ))}
      </ul>
      {loading && titles.length === 0 && <Loading />}
      {!loading && total !== undefined && titles.length < total && (
        <div className="more">
          <button onClick={more}>
            Show more ({total - titles.length} left)
          </button>
        </div>
      )}
    </section>
  );
}

/** Tags chosen, each removable, and a field offering the Tags on the cards shown. */
function TagFilter(props: { tags: string[]; seen: string[]; onChange: (tags: string[]) => void }) {
  const { tags, onChange } = props;
  const [typed, setTyped] = useState("");
  const offered = [...new Set(props.seen)].filter((tag) => !tags.includes(tag)).sort();
  const add = (text: string) => {
    const tag = tagOf(text);
    setTyped("");
    if (tag && !tags.includes(tag)) onChange([...tags, tag]);
  };
  return (
    <div className="tag-filter">
      {tags.length > 0 && (
        <Tags tags={tags} onRemove={(tag) => onChange(tags.filter((t) => t !== tag))} />
      )}
      <input
        type="search"
        aria-label="Filter by Tag"
        placeholder="Tag"
        list="library-tags"
        value={typed}
        onChange={(event) => {
          const text = event.target.value;
          // Picked from the list: a whole Tag at once, not typed letter by letter.
          if (offered.includes(text)) add(text);
          else setTyped(text);
        }}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          add(typed);
        }}
      />
      <datalist id="library-tags">
        {offered.map((tag) => (
          <option key={tag} value={tag} />
        ))}
      </datalist>
    </div>
  );
}

/** Only with more than one Root to tell apart. */
function RootFilter({ root, onChange }: { root: string; onChange: (root: string) => void }) {
  const roots = useLoad(
    "root_list",
    () => call<RootListOutput>("root_list"),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  const ids = roots.status === "ready" ? Object.keys(roots.value.roots).sort() : [];
  if (ids.length < 2 && !root) return null;
  return (
    <select aria-label="Root" value={root} onChange={(event) => onChange(event.target.value)}>
      <option value="">Every Root</option>
      {ids.map((id) => (
        <option key={id} value={id}>
          {id}
        </option>
      ))}
    </select>
  );
}

function TitleCard({ summary }: { summary: TitleSummary }) {
  return summary.downloads.length > 0 ? <DownloadingCard summary={summary} /> : <Card summary={summary} />;
}

/** Re-draws as the Live stream brings each Download's progress. */
function DownloadingCard({ summary }: { summary: TitleSummary }) {
  useNow();
  return <Card summary={{ ...summary, downloads: summary.downloads.map(liveDownload) }} />;
}

function Card({ summary }: { summary: TitleSummary }) {
  const { title, parts_out: out, parts_available: available, downloads } = summary;
  const ratio = out === 0 ? 0 : available / out;
  // The share of the Parts out that the running Downloads have fetched so far.
  const fetching =
    out === 0
      ? 0
      : downloads.reduce((sum, d) => sum + (d.state === "queued" ? 0 : d.progress * d.part_ids.length), 0) / out;
  return (
    <li>
      <Link to={`/titles/${title.id}`} className="card">
        <Poster name={title.name} url={title.poster} />
        <div className="card-body">
          <span className="card-name">{title.name}</span>
          <span className="card-meta">
            {title.year ?? "Year unknown"} · <KindTag kind={title.kind} />
          </span>
          <Completeness summary={summary} />
          <div className="bar" aria-hidden="true">
            <div className={ratio >= 1 ? "bar-fill done" : "bar-fill"} style={{ width: `${ratio * 100}%` }} />
            {fetching > 0 && (
              <div className="bar-fill moving" style={{ width: `${Math.min(fetching, 1 - ratio) * 100}%` }} />
            )}
          </div>
        </div>
      </Link>
    </li>
  );
}

function Completeness({ summary }: { summary: TitleSummary }) {
  const { title, parts_out: out, parts_available: available, parts_unreleased: unreleased } = summary;
  const downloading = downloadsLabel(summary.downloads);
  if (out === 0 && unreleased === 0) {
    // A Want without Parts is not matched yet; the metadata source adds them.
    return <span className="card-state">{summary.want_count > 0 ? "Not matched yet" : "Not wanted"}</span>;
  }
  const help = summary.parts_needs_help;
  if (title.kind === "film") {
    if (help > 0) return <span className="card-state trouble">{PART_STATE_LABEL.needs_help}</span>;
    const state = downloading ?? (out === 0 ? "Not out yet" : available >= out ? "In library" : "Missing");
    return <span className="card-state">{state}</span>;
  }
  return (
    <>
      {out > 0 && (
        <span className="card-state">
          {inLibraryWords(available, out)}
          {downloading && ` · ${downloading}`}
        </span>
      )}
      {help > 0 && <span className="card-state trouble">{helpLabel(help)}</span>}
      {unreleased > 0 && <span className="card-state">{notOutWords(unreleased, out)}</span>}
    </>
  );
}

/** A film missing from the grid, or without a poster, may be waiting on a person. */
function UnmatchedPanel() {
  const { files, picks, notFound } = useOnDiskWaiting();
  if (files + picks + notFound === 0) return null;
  const words = [
    files > 0 && `${files} ${files === 1 ? "file" : "files"} on disk not recognised at the last scan`,
    picks > 0 && `${picks} ${picks === 1 ? "film or show" : "films and shows"} from disk to pick the right one for`,
    notFound > 0 &&
      `${notFound} ${notFound === 1 ? "film or show" : "films and shows"} from disk whose details were not found`,
  ].filter(Boolean);
  // One width and look with the Warning lines above it.
  return (
    <ul className="warning-lines waiting-lines" aria-label="Waiting on disk">
      <li className="warning-line">
        <Link to="/settings/disk">
          <b>On disk</b> {words.join("; ")}
        </Link>
        <Link to="/settings/disk" className="line-action">
          Say what they are
        </Link>
      </li>
    </ul>
  );
}
