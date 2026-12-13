import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { MAX_PAGE, call } from "../api";
import {
  Bar,
  Empty,
  Frames,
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
  useRoots,
} from "../common";
import { liveDownload, onChange, useNow } from "../live";
import type { OperationError } from "../api";
import { Link, redirect, useLocation } from "../router";
import type { Kind, Resolution, TitleListOutput, TitleSort, TitleSummary } from "../types";
import { useOnDiskWaiting } from "./OnDisk";
import { ONBOARDING_PATH, loadOnboarding, onboardingChanged } from "./Onboarding";
import { WarningLines } from "./Warnings";
import { countOf, helpLabel, sizeLabel, titleState } from "../words";
import { countedFrames } from "../frames";

const PAGE = 60;

const KINDS: { label: string; value: string; kinds: Kind[] }[] = [
  { label: "Everything", value: "", kinds: [] },
  { label: "Films", value: "film", kinds: ["film"] },
  { label: "Shows", value: "show", kinds: ["show", "daily_show", "anime"] },
];

/** The address's `quality`, and what it asks `title_list` for. */
const QUALITIES: {
  label: string;
  value: string;
  ask: { min_resolution?: Resolution; below_resolution?: Resolution; resolution_unknown?: boolean };
}[] = [
  { label: "Any quality", value: "", ask: {} },
  { label: "720p or better", value: "720p", ask: { min_resolution: "720p" } },
  { label: "1080p or better", value: "1080p", ask: { min_resolution: "1080p" } },
  { label: "2160p", value: "2160p", ask: { min_resolution: "2160p" } },
  { label: "Below 1080p", value: "below-1080p", ask: { below_resolution: "1080p" } },
  { label: "Below 2160p", value: "below-2160p", ask: { below_resolution: "2160p" } },
  { label: "Quality unknown", value: "unknown", ask: { resolution_unknown: true } },
];

const SORTS: { label: string; value: TitleSort }[] = [
  { label: "By name", value: "name" },
  { label: "By year", value: "year" },
  { label: "Recently added", value: "added" },
  { label: "Largest", value: "size" },
];

/** The Library's filters and sort, as its address holds them (`/?kind=film&sort=added`). */
type Filters = { name: string; kind: string; tags: string[]; root: string; quality: string; sort: TitleSort };

function filtersOf(query: URLSearchParams): Filters {
  const quality = query.get("quality") ?? "";
  return {
    name: query.get("name") ?? "",
    kind: KINDS.some((k) => k.value === query.get("kind")) ? (query.get("kind") ?? "") : "",
    tags: query.getAll("tag"),
    root: query.get("root") ?? "",
    quality: QUALITIES.some((q) => q.value === quality) ? quality : "",
    sort: SORTS.find((s) => s.value === query.get("sort"))?.value ?? "name",
  };
}

function addressOf(filters: Filters): string {
  const query = new URLSearchParams();
  if (filters.name) query.set("name", filters.name);
  if (filters.kind) query.set("kind", filters.kind);
  for (const tag of filters.tags) query.append("tag", tag);
  if (filters.root) query.set("root", filters.root);
  if (filters.quality) query.set("quality", filters.quality);
  if (filters.sort !== "name") query.set("sort", filters.sort);
  const search = query.toString();
  return search ? `/?${search}` : "/";
}

/** As the server spells a Tag: lowercase, words joined by `-`. */
const tagOf = (typed: string) => typed.trim().toLowerCase().replace(/\s+/g, "-");

/** `all`: the whole Library's count, read beside a filtered list. */
type Window = { titles: TitleSummary[]; total: number; all?: number };

// The Library is what is held (`title_list`'s default): a Want with nothing on disk is on
// Wants only, and joins the grid when its first file is placed. The filters live in the
// address, replaced rather than pushed, so a reload keeps them and Back from a Title
// returns to them.
// Not useLoad: 'Show more' grows the list past one read, which useLoad's cache cannot hold.
export function Library() {
  const { query } = useLocation();
  const filters = filtersOf(query);
  const address = addressOf(filters);
  const filtered = Boolean(filters.name || filters.kind || filters.tags.length || filters.root || filters.quality);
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
      held: true,
      kinds: KINDS.find((k) => k.value === filters.kind)?.kinds ?? [],
      name: filters.name || undefined,
      tags: filters.tags,
      root_id: filters.root || undefined,
      ...QUALITIES.find((q) => q.value === filters.quality)?.ask,
      sort: filters.sort,
      offset,
      limit,
    });

  const keep = (next: Window) => {
    remember(key, next);
    setList(next);
  };

  // Re-reads every Title shown, from the top: a new film lands in its place, a card that
  // changed updates where it is, and one that no longer matches leaves.
  const reread = (started: number) => {
    const limit = Math.min(Math.max(shown.current, PAGE), MAX_PAGE);
    const every = filtered
      ? call<TitleListOutput>("title_list", { held: true, limit: 1 }).then((library) => library.total)
      : Promise.resolve(undefined);
    return Promise.all([page(0, limit), every]).then(
      ([fresh, all]) => {
        if (generation.current !== started) return;
        setList((before) => {
          // Keep what lies past MAX_PAGE; a short answer means the list ended, so no stale tail.
          const tail = fresh.items.length === limit ? (before?.titles ?? []).slice(limit) : [];
          const next = { titles: [...fresh.items, ...tail], total: fresh.total, all };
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
        keep({ ...list, titles: [...list.titles, ...next.items], total: next.total });
      })
      .catch((e: unknown) => current() && setError(toOperationError(e)))
      .finally(() => current() && setLoading(false));
  };

  const onboarding = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const titles = list?.titles ?? [];
  const total = list?.total;
  const all = list?.all;
  const noRoot = onboarding.status === "ready" && onboarding.value.roots === 0 && total === 0 && !filtered;
  const clear = () => {
    written.current = "";
    setTyped("");
    redirect(addressOf({ ...filtersOf(new URLSearchParams()), sort: filters.sort }));
  };

  return (
    <section>
      <div className="page-head">
        <h1>Library</h1>
        {total !== undefined && (
          <span className="count">
            {filtered && all !== undefined ? `${total} of ${countOf(all, "title")}` : countOf(total, "title")}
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
              aria-pressed={option.value === filters.kind}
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
          onChange={(event) => setFilters({ quality: event.target.value })}
        >
          {QUALITIES.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        <select
          aria-label="Sort"
          value={filters.sort}
          onChange={(event) => setFilters({ sort: event.target.value as TitleSort })}
        >
          {SORTS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        {filtered && total !== 0 && (
          <button type="button" className="link clear-filters" onClick={clear}>
            Clear filters
          </button>
        )}
      </div>
      {error && <ErrorBox error={error} />}
      {noRoot && (
        <p className="no-root">
          No media path · <Link to={ONBOARDING_PATH}>Add one</Link>
        </p>
      )}
      {!error && !noRoot && total === 0 && !loading && (
        filtered ? (
          <Empty title="No matches">
            <button type="button" onClick={clear}>
              Clear filters
            </button>
          </Empty>
        ) : (
          <Empty title="Library empty">
            <Link to="/settings/disk" className="button">
              Scan disk
            </Link>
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
  const roots = useRoots();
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
  const { title, parts_available: available, downloads } = summary;
  const film = title.kind === "film";
  const base = film ? summary.parts_out : summary.parts_out_all;
  const ratio = base === 0 ? 0 : available / base;
  // Parts the running Downloads carry, and how many of them they have fetched, as the client last
  // reported; a `processing` Part's Download is done and no longer on it.
  const running = downloads.filter((d) => d.state !== "queued");
  const processing = summary.parts_processing;
  const fetchingParts = running.reduce((sum, d) => sum + d.part_ids.length, processing);
  const fetched = running.reduce((sum, d) => sum + d.progress * d.part_ids.length, processing);
  const frames = countedFrames(base, available, fetchingParts, summary.want_state != null ? "wanted" : "empty");
  const state = titleState(summary);
  // A held film's "In library" says nothing its file does not.
  const pill = !(film && state.tone === "done");
  return (
    <li>
      <Link to={`/titles/${title.id}`} className="card">
        <div className="gate">
          <Poster name={title.name} url={title.poster} />
        </div>
        <div className="card-body">
          <span className="card-name">{title.name}</span>
          <span className="card-meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
          </span>
          <span className="card-state">
            {pill && <span className={`pill pill-${state.tone}`}>{state.word}</span>}
            {film
              ? summary.bytes > 0 && <FileLine summary={summary} />
              : base > 0 && (
                  <HeldOf key={`${available}/${base}/${summary.bytes}`} held={available} total={base} bytes={summary.bytes} />
                )}
          </span>
          {!film && summary.parts_needs_help > 0 && (
            <span className="card-note trouble">{helpLabel(summary.parts_needs_help)}</span>
          )}
          {!film && summary.parts_unreleased > 0 && (
            <span className="card-note">{summary.parts_unreleased} not out yet</span>
          )}
          {base > 0 &&
            (available < base || fetchingParts > 0) &&
            (frames ? (
              <Frames frames={frames} done={fetchingParts > 0 ? fetched / fetchingParts : undefined} />
            ) : (
              <Bar held={ratio} fetching={fetched / base} />
            ))}
        </div>
      </Link>
    </li>
  );
}

/** "2160p · 2.7 GB"; the size alone when the line is short or the resolution unknown. */
function FileLine({ summary }: { summary: TitleSummary }) {
  const size = sizeLabel(summary.bytes);
  const forms = summary.resolution ? [`${summary.resolution} · ${size}`, size] : [size];
  return <Fitted key={forms[0]} forms={forms} />;
}

/** Longest first: "7 of 120 episodes · 41.2 GB", "7 of 120 · 41.2 GB", "7/120 · 41.2 GB", "7/120". */
function HeldOf({ held, total, bytes }: { held: number; total: number; bytes: number }) {
  const size = bytes > 0 ? ` · ${sizeLabel(bytes)}` : "";
  const count = (joint: string, of: ReactNode) => (
    <>
      <span className="figure">{held}</span>
      {joint}
      {of}
    </>
  );
  const forms = [
    <>
      {count(" of ", countOf(total, "episode"))}
      {size}
    </>,
    <>
      {count(" of ", total)}
      {size}
    </>,
    <>
      {count("/", total)}
      {size}
    </>,
    ...(size ? [count("/", total)] : []),
  ];
  return <Fitted forms={forms} />;
}

/** Beside the state, the longest of `forms` its line has room for, so the line never wraps. */
function Fitted({ forms }: { forms: ReactNode[] }) {
  const [at, setAt] = useState(0);
  const [resized, setResized] = useState(0);
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (line && at < forms.length && line.scrollWidth > line.clientWidth) setAt(at + 1);
  }, [at, resized]);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (!line) return;
    // A resize, or a web font loading after the first measure, starts over from the longest.
    let live = true;
    const restart = () => {
      if (!live) return;
      setAt(0);
      setResized((n) => n + 1);
    };
    const observer = new ResizeObserver(restart);
    observer.observe(line);
    void document.fonts?.ready.then(restart);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, []);
  return (
    <span ref={ref} className="held-of">
      {forms[at]}
    </span>
  );
}

/** A film missing from the grid, or without a poster, may be waiting on a person. */
function UnmatchedPanel() {
  const { files, picks, notFound } = useOnDiskWaiting();
  if (files + picks + notFound === 0) return null;
  const words = [
    files > 0 && `${files} not recognised`,
    picks > 0 && `${picks} to pick`,
    notFound > 0 && `${notFound} not found`,
  ].filter(Boolean);
  // One width and look with the Warning lines above it.
  return (
    <ul className="warning-lines waiting-lines" aria-label="Waiting on disk">
      <li className="warning-line">
        <Link to="/settings/disk">
          <b>On disk</b> {words.join(" · ")}
        </Link>
        <Link to="/settings/disk" className="line-action">
          Review
        </Link>
      </li>
    </ul>
  );
}
