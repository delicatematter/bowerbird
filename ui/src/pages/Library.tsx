import { useEffect, useRef, useState } from "react";
import mascot from "../../../assets/brand/mascot.svg";
import { call } from "../api";
import { Empty, ErrorBox, KindTag, Loading, Poster, toOperationError, useLoad } from "../common";
import type { OperationError } from "../api";
import { Link } from "../router";
import type { Kind, LibraryUnmatchedOutput, TitleListOutput, TitleSummary } from "../types";
import { UNMATCHABLE_LABEL } from "../words";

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
    const started = generation.current;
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
              Scan a Library to adopt the films already on disk (<code>bowerbird library-scan</code>),
              or add a Want.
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
  const { title, parts_wanted: wanted, parts_available: available, want_count: wants } = summary;
  const ratio = wanted === 0 ? 0 : available / wanted;
  return (
    <li>
      <Link to={`/titles/${title.id}`} className="card">
        <Poster name={title.name} url={title.poster} />
        <div className="card-body">
          <span className="card-name">{title.name}</span>
          <span className="card-meta">
            {title.year ?? "Year unknown"} · <KindTag kind={title.kind} />
          </span>
          <Completeness kind={title.kind} wanted={wanted} available={available} wants={wants} />
          <div className="bar" aria-hidden="true">
            <div className={ratio >= 1 ? "bar-fill done" : "bar-fill"} style={{ width: `${ratio * 100}%` }} />
          </div>
        </div>
      </Link>
    </li>
  );
}

function Completeness(props: { kind: Kind; wanted: number; available: number; wants: number }) {
  const { kind, wanted, available, wants } = props;
  if (wanted === 0) {
    // A Want without Parts is not matched yet; the metadata source adds them.
    return <span className="card-state">{wants > 0 ? "Not matched yet" : "Not wanted"}</span>;
  }
  if (kind === "film") {
    return <span className="card-state">{available >= wanted ? "In library" : "Missing"}</span>;
  }
  return (
    <span className="card-state">
      {available} of {wanted} episodes
    </span>
  );
}

/** What each Library's last scan left alone, so a film missing from the grid has a reason. */
function UnmatchedPanel() {
  const loaded = useLoad(() => call<LibraryUnmatchedOutput>("library_unmatched"), []);
  if (loaded.status !== "ready") return null;
  const { libraries } = loaded.value;
  const shown = Object.keys(libraries)
    .filter((id) => libraries[id].length > 0)
    .sort();
  if (shown.length === 0) return null;
  return (
    <div className="panel unmatched">
      {shown.map((id) => (
        <details key={id}>
          <summary>
            {libraries[id].length} in library <b>{id}</b> not matched at the last scan
          </summary>
          <ul>
            {libraries[id].map((file) => (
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
