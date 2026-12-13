import { MAX_PAGE, call } from "../api";
import { Ago, DownloadBar, Empty, ErrorBox, KindTag, Loading, Pager, ReadOnlyMediaPathLink, WantPill, useLoad } from "../common";
import { useEffect, useRef, useState } from "react";
import { Link, redirect, useLocation } from "../router";
import { SearchLink } from "../search";
import type { DownloadProgress, IndexerListOutput, JobListOutput, WantDetail, WantListOutput, WantSort } from "../types";
import { countsWords, dateLabel, isShow, missedLead } from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

const SORTS: { label: string; value: WantSort }[] = [
  { label: "By state", value: "state" },
  { label: "By out date", value: "out" },
];

/** `/wants?name=…&sort=out`, the first page. */
function addressOf(name: string, sort: WantSort): string {
  const query = new URLSearchParams();
  if (name) query.set("name", name);
  if (sort !== "state") query.set("sort", sort);
  const search = query.toString();
  return search ? `/wants?${search}` : "/wants";
}

export function Wants() {
  const { query } = useLocation();
  const page = Math.max(0, Number(query.get("page") ?? 1) - 1) || 0;
  const name = query.get("name") ?? "";
  const sort = SORTS.find((s) => s.value === query.get("sort"))?.value ?? "state";
  const [typed, setTyped] = useState(name);
  // As the Library's name filter: the address holds it, and Back or a link types over it.
  const written = useRef(name);
  useEffect(() => {
    if (name === written.current) return;
    written.current = name;
    setTyped(name);
  }, [name]);
  // The timer reads the address live, so a sort changed while it waits is kept.
  const live = useRef({ name, sort });
  live.current = { name, sort };
  useEffect(() => {
    const timer = setTimeout(() => {
      const next = typed.trim();
      if (next === live.current.name) return;
      written.current = next;
      redirect(addressOf(next, live.current.sort));
    }, 250);
    return () => clearTimeout(timer);
  }, [typed]);
  const loaded = useLoad(
    `wants:${name}:${sort}:${page}`,
    async () => {
      const [{ items: wants, total }, { items: jobs }, { indexers }] = await Promise.all([
        call<WantListOutput>("want_list", { name: name || undefined, sort, offset: page * PAGE, limit: PAGE }),
        call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE }),
        call<IndexerListOutput>("indexer_list"),
      ]);
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      return { wants, total, downloads, hasIndexers: indexers.length > 0 };
    },
    (change, { downloads }) => {
      if (change.kind === "event") return change.event.name !== "feed_gap";
      if (change.kind !== "nudge") return false;
      if (change.nudge.name === "job") return true;
      // A Download not shown yet; a shown one moves by itself.
      const id = change.nudge.name === "download" ? change.nudge.download.client_download_id : undefined;
      return id !== undefined && ![...downloads.values()].flat().some((d) => d.client_download_id === id);
    },
  );

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && (
          <span className="count">
            {loaded.value.total} {name ? "matching" : "open"}
          </span>
        )}
      </div>
      <div className="toolbar">
        <input
          type="search"
          aria-label="Filter by name"
          placeholder="Filter by name"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <select aria-label="Sort" value={sort} onChange={(event) => redirect(addressOf(name, event.target.value as WantSort))}>
          {SORTS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        {name && (
          <button type="button" className="link clear-filters" onClick={() => setTyped("")}>
            Clear
          </button>
        )}
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.total === 0 && name ? (
          <Empty title="Nothing matches" />
        ) : loaded.value.total === 0 ? (
          <Empty title="Nothing wanted">
            <SearchLink>Search</SearchLink>
          </Empty>
        ) : (
          <table className="list wants stack">
            <thead>
              <tr>
                <th>Name</th>
                <th>State</th>
                <th>Out</th>
                <th>Profile</th>
                <th>Added</th>
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <WantRow
                  key={want.id}
                  want={want}
                  downloads={loaded.value.downloads.get(want.id) ?? []}
                  hasIndexers={loaded.value.hasIndexers}
                />
              ))}
            </tbody>
          </table>
        ))}
      {loaded.status === "ready" && <Pager path="/wants" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />}
    </section>
  );
}

function WantRow({ want, downloads, hasIndexers }: { want: WantDetail; downloads: DownloadProgress[]; hasIndexers: boolean }) {
  const { title, progress } = want;
  // The pill already says Queued; a show's many season Downloads would crowd the row, so one bar.
  const moving = downloads.filter((download) => download.state !== "queued").slice(0, 1);
  return (
    <tr>
      <td className="name">
        <Link to={`/wants/${want.id}`}>{title.name}</Link>{" "}
        <span className="name-year">
          {title.year != null && <span className="muted">({title.year}) </span>}
          <KindTag kind={title.kind} />
        </span>
      </td>
      <td className="state" data-label="State">
        <div className="state-lines">
          <span>
            <WantPill state={want.state} />
            <ReadOnlyMediaPathLink media_path={want.read_only_media_path} />
            <MissingReason want={want} hasIndexers={hasIndexers} />
          </span>
          {moving.map((download) => (
            <DownloadBar key={download.client_download_id} download={download} compact />
          ))}
          {isShow(title.kind) && want.matched && progress.parts > 0 && (
            <span className="cell-note">{countsWords({ parts: progress.parts, available: progress.available })}</span>
          )}
        </div>
      </td>
      <td className="muted out" data-label="Out">
        {want.out_date && dateLabel(want.out_date)}
      </td>
      <td className="profile" data-label="Profile">
        {want.title.profile_id}
      </td>
      <td className="muted added" data-label="Added">
        <Ago at={want.added_at} />
      </td>
    </tr>
  );
}

/** The Want page's reason for Missing, lead words only: the page holds the rest. */
function MissingReason({ want, hasIndexers }: { want: WantDetail; hasIndexers: boolean }) {
  if (want.state !== "missing" || !want.matched) return null;
  if (!hasIndexers) {
    return (
      <>
        {" · "}
        <Link to="/settings/indexers">No Indexer</Link>
      </>
    );
  }
  const last = want.missed[0];
  return last ? <> · {missedLead(last)}</> : null;
}
