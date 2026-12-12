import { useEffect, useRef, useState } from "react";
import mascot from "../../../assets/brand/mascot.svg";
import { MAX_PAGE, call } from "../api";
import { Empty, ErrorBox, KindTag, Loading, Poster, toOperationError, useLoad, useRefresh } from "../common";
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

export function Library() {
  const [filter, setFilter] = useState(0);
  const [typed, setTyped] = useState("");
  const [name, setName] = useState("");
  const [titles, setTitles] = useState<TitleSummary[]>([]);
  const [total, setTotal] = useState<number>();
  const [available, setAvailable] = useState<number>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<OperationError>();
  // Bumped when the filter or name changes, so a "Show more" for the old list is dropped.
  const generation = useRef(0);

  // Wait for a pause in typing so every keystroke is not a request.
  useEffect(() => {
    const timer = setTimeout(() => setName(typed.trim()), 250);
    return () => clearTimeout(timer);
  }, [typed]);

  const page = (offset: number) =>
    call<TitleListOutput>("title_list", {
      kinds: FILTERS[filter]?.kinds ?? [],
      name: name || undefined,
      offset,
      limit: PAGE,
    });

  useEffect(() => {
    let current = true;
    generation.current += 1;
    setLoading(true);
    setError(undefined);
    page(0)
      .then((first) => {
        if (!current) return;
        setTitles(first.titles);
        setTotal(first.total);
        setAvailable(first.available);
      })
      .catch((e: unknown) => current && setError(toOperationError(e)))
      .finally(() => current && setLoading(false));
    return () => {
      current = false;
    };
    // `page` reads exactly these.
  }, [filter, name]);

  const more = () => {
    const started = ++generation.current;
    const current = () => generation.current === started;
    setLoading(true);
    page(titles.length)
      .then((next) => {
        if (!current()) return;
        setTitles((before) => [...before, ...next.titles]);
        setTotal(next.total);
        setAvailable(next.available);
      })
      .catch((e: unknown) => current() && setError(toOperationError(e)))
      .finally(() => current() && setLoading(false));
  };

  // Reread the Titles shown while any is downloading. Not useLoad's `running`: "Show more"
  // appends to this list, which useLoad would replace.
  const refresh = useRefresh(titles.some((summary) => summary.downloads.length > 0));
  useEffect(() => {
    if (refresh === 0) return;
    const started = generation.current;
    call<TitleListOutput>("title_list", {
      kinds: FILTERS[filter]?.kinds ?? [],
      name: name || undefined,
      offset: 0,
      limit: Math.min(Math.max(titles.length, PAGE), MAX_PAGE),
    }).then(
      (fresh) => {
        if (generation.current !== started) return;
        // Keep what lies past the reread: a page "Show more" landed meanwhile, or past MAX_PAGE.
        setTitles((before) => [...fresh.titles, ...before.slice(fresh.titles.length)]);
        setTotal(fresh.total);
        setAvailable(fresh.available);
      },
      // The next refresh tries again.
      () => undefined,
    );
  }, [refresh]);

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
      {loading && <Loading />}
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
  const loaded = useLoad(() => call<LibraryUnmatchedOutput>("library_unmatched"), []);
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
