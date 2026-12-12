import { useEffect, useRef, useState } from "react";
import mascot from "../../../assets/brand/mascot.svg";
import { MAX_PAGE, call } from "../api";
import {
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Poster,
  remember,
  remembered,
  toOperationError,
  useLoad,
} from "../common";
import { liveDownload, onChange, useNow } from "../live";
import type { OperationError } from "../api";
import { Link } from "../router";
import type { Kind, LibraryUnmatchedOutput, TitleListOutput, TitleSummary } from "../types";
import { PART_STATE_LABEL, UNMATCHABLE_LABEL, downloadsLabel, helpLabel } from "../words";

const PAGE = 60;

const FILTERS: { label: string; kinds: Kind[] }[] = [
  { label: "Everything", kinds: [] },
  { label: "Films", kinds: ["film"] },
  { label: "Shows", kinds: ["series", "daily_show", "anime"] },
];

type Window = { titles: TitleSummary[]; total: number; available: number };

// Kept across visits, so the Library comes back as it was left: filter, name and list.
// Not useLoad: 'Show more' grows the list past one read, which useLoad's cache cannot hold.
let view = { filter: 0, typed: "" };

export function Library() {
  const [filter, setFilterState] = useState(view.filter);
  const [typed, setTypedState] = useState(view.typed);
  const [name, setName] = useState(view.typed.trim());
  const setFilter = (next: number) => {
    view = { ...view, filter: next };
    setFilterState(next);
  };
  const setTyped = (next: string) => {
    view = { ...view, typed: next };
    setTypedState(next);
  };
  const key = `title_list:${filter}:${name}`;
  const [list, setList] = useState<Window | undefined>(() => remembered<Window>(key));
  const [loading, setLoading] = useState(list === undefined);
  const [error, setError] = useState<OperationError>();
  // Bumped when the filter or name changes, so an answer for the old list is dropped.
  const generation = useRef(0);
  const shown = useRef(list?.titles.length ?? 0);
  shown.current = list?.titles.length ?? 0;

  // Wait for a pause in typing so every keystroke is not a request.
  useEffect(() => {
    const timer = setTimeout(() => setName(typed.trim()), 250);
    return () => clearTimeout(timer);
  }, [typed]);

  const page = (offset: number, limit: number) =>
    call<TitleListOutput>("title_list", {
      kinds: FILTERS[filter]?.kinds ?? [],
      name: name || undefined,
      offset,
      limit,
    });

  const keep = (next: Window) => {
    remember(key, next);
    setList(next);
  };

  // Re-reads every Title shown, from the top: a new film lands in its place by name, and
  // a card that changed updates where it is.
  const reread = (started: number) => {
    const limit = Math.min(Math.max(shown.current, PAGE), MAX_PAGE);
    return page(0, limit).then(
      (fresh) => {
        if (generation.current !== started) return;
        setList((before) => {
          // Keep what lies past MAX_PAGE; a short answer means the list ended, so no stale tail.
          const tail = fresh.titles.length === limit ? (before?.titles ?? []).slice(limit) : [];
          const next = {
            titles: [...fresh.titles, ...tail],
            total: fresh.total,
            available: fresh.available,
          };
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
    let timer: ReturnType<typeof setTimeout> | undefined;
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
      clearTimeout(timer);
      timer = setTimeout(() => void reread(generation.current), change.kind === "nudge" ? 1000 : 150);
    });
    return () => {
      clearTimeout(timer);
      off();
    };
    // `page` reads exactly these.
  }, [filter, name]);

  const more = () => {
    const started = ++generation.current;
    const current = () => generation.current === started;
    setLoading(true);
    page(list?.titles.length ?? 0, PAGE)
      .then((next) => {
        if (!current() || !list) return;
        keep({ titles: [...list.titles, ...next.titles], total: next.total, available: next.available });
      })
      .catch((e: unknown) => current() && setError(toOperationError(e)))
      .finally(() => current() && setLoading(false));
  };

  const titles = list?.titles ?? [];
  const total = list?.total;
  const available = list?.available;
  const filtered = filter !== 0 || name !== "";

  return (
    <section>
      <div className="page-head">
        <h1>Library</h1>
        {total !== undefined && available !== undefined && (
          <span className="count">
            {available} {filtered ? "matching in the library" : "in the library"}
            {total > available && ` · ${total - available} wanted, not in it yet`}
          </span>
        )}
      </div>
      <UnmatchedPanel />
      <div className="toolbar">
        <div className="segmented" role="group" aria-label="Show">
          {FILTERS.map((option, index) => (
            <button
              key={option.label}
              className={index === filter ? "on" : undefined}
              onClick={() => setFilter(index)}
            >
              {option.label}
            </button>
          ))}
        </div>
        <input
          type="search"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </div>
      {error && <ErrorBox error={error} />}
      {!error && total === 0 && !loading && (
        filtered ? (
          <Empty title="Nothing matches">Try another name, or show everything.</Empty>
        ) : (
          <Empty title="The library is empty">
            <img className="empty-mascot" src={mascot} alt="" />
            <p>
              Scan the library to adopt the films already on disk (<code>bowerbird library-scan</code>),
              or <Link to="/add">add a film or show</Link>.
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

function TitleCard({ summary }: { summary: TitleSummary }) {
  return summary.downloads.length > 0 ? <DownloadingCard summary={summary} /> : <Card summary={summary} />;
}

/** Re-draws as the Live stream brings each Download's progress. */
function DownloadingCard({ summary }: { summary: TitleSummary }) {
  useNow();
  return <Card summary={{ ...summary, downloads: summary.downloads.map(liveDownload) }} />;
}

function Card({ summary }: { summary: TitleSummary }) {
  const { title, parts_wanted: wanted, parts_available: available, downloads } = summary;
  const ratio = wanted === 0 ? 0 : available / wanted;
  // The share of wanted Parts the running Downloads have fetched so far.
  const fetching =
    wanted === 0
      ? 0
      : downloads.reduce((sum, d) => sum + (d.state === "queued" ? 0 : d.progress * d.part_ids.length), 0) / wanted;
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
  const { title, parts_wanted: wanted, parts_available: available, parts_unreleased: unreleased } = summary;
  const downloading = downloadsLabel(summary.downloads);
  if (wanted === 0 && unreleased === 0) {
    // A Want without Parts is not matched yet; the metadata source adds them.
    return <span className="card-state">{summary.want_count > 0 ? "Not matched yet" : "Not wanted"}</span>;
  }
  const help = summary.parts_needs_help;
  if (title.kind === "film") {
    if (help > 0) return <span className="card-state trouble">{PART_STATE_LABEL.needs_help}</span>;
    const state = downloading ?? (wanted === 0 ? "Not out yet" : available >= wanted ? "In library" : "Missing");
    return <span className="card-state">{state}</span>;
  }
  return (
    <>
      {wanted > 0 && (
        <span className="card-state">
          {available} of {wanted} {wanted === 1 ? "episode" : "episodes"}
          {downloading && ` · ${downloading}`}
        </span>
      )}
      {help > 0 && <span className="card-state trouble">{helpLabel(help)}</span>}
      {unreleased > 0 && <span className="card-state">{unreleased} not out yet</span>}
    </>
  );
}

/** What each Root's last scan left alone, so a film missing from the grid has a reason. */
function UnmatchedPanel() {
  const loaded = useLoad(
    "library_unmatched",
    () => call<LibraryUnmatchedOutput>("library_unmatched"),
    (change) => change.kind === "event" && change.event.name === "library_scanned",
  );
  if (loaded.status !== "ready") return null;
  const { roots } = loaded.value;
  const shown = Object.keys(roots)
    .filter((id) => roots[id].length > 0)
    .sort();
  if (shown.length === 0) return null;
  return (
    <div className="panel unmatched">
      {shown.map((id) => (
        <details key={id}>
          <summary>
            {roots[id].length} in <b>{id}</b> not matched at the last scan
          </summary>
          <ul>
            {roots[id].map((file) => (
              <li key={file.path}>
                <code>{file.path}</code> <span className="muted">{UNMATCHABLE_LABEL[file.reason]}</span>
              </li>
            ))}
          </ul>
        </details>
      ))}
    </div>
  );
}
