import { MAX_PAGE, call } from "../api";
import { Ago, DownloadBar, Empty, ErrorBox, KindTag, Loading, Next, Pager, WantPill, useLoad } from "../common";
import { useEffect, useRef, useState } from "react";
import { Link, redirect, useLocation } from "../router";
import { SearchLink } from "../search";
import type { DownloadProgress, JobListOutput, RefusalListOutput, Want, WantListOutput } from "../types";
import { failedWords, isShow, missedWords } from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

export function Wants() {
  const { query } = useLocation();
  const page = Math.max(0, Number(query.get("page") ?? 1) - 1) || 0;
  const name = query.get("name") ?? "";
  const [typed, setTyped] = useState(name);
  // As the Library's name filter: the address holds it, and Back or a link types over it.
  const written = useRef(name);
  useEffect(() => {
    if (name === written.current) return;
    written.current = name;
    setTyped(name);
  }, [name]);
  useEffect(() => {
    const timer = setTimeout(() => {
      const next = typed.trim();
      if (next === name) return;
      written.current = next;
      redirect(next ? `/wants?${new URLSearchParams({ name: next }).toString()}` : "/wants");
    }, 250);
    return () => clearTimeout(timer);
  }, [typed]);
  const loaded = useLoad(
    `wants:${name}:${page}`,
    async () => {
      const [{ items: wants, total }, { items: jobs }] = await Promise.all([
        call<WantListOutput>("want_list", { name: name || undefined, offset: page * PAGE, limit: PAGE }),
        call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE }),
      ]);
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      return { wants, total, downloads };
    },
    (change, { downloads }) => {
      if (change.kind === "event") return change.event.name !== "config_applied" && change.event.name !== "feed_gap";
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
          <table className="list wants">
            <thead>
              <tr>
                <th>Name</th>
                <th>State</th>
                <th>Progress</th>
                <th>Next</th>
                <th>Reason</th>
                <th>Profile</th>
                <th>Added</th>
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <WantRow key={want.id} want={want} downloads={loaded.value.downloads.get(want.id) ?? []} />
              ))}
            </tbody>
          </table>
        ))}
      {loaded.status === "ready" && <Pager path="/wants" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />}
    </section>
  );
}

function WantRow({ want, downloads }: { want: Want; downloads: DownloadProgress[] }) {
  const { title, progress } = want;
  // The pill already says Queued; a show's many season Downloads would crowd the row, so one bar.
  const moving = downloads.filter((download) => download.state !== "queued").slice(0, 1);
  return (
    <tr>
      <td className="name">
        <Link to={`/wants/${want.id}`}>{title.name}</Link>
        {title.year != null && <span className="muted"> ({title.year})</span>} <KindTag kind={title.kind} />
      </td>
      <td className="state" data-label="State">
        <WantPill state={want.state} />
      </td>
      <td className="progress" data-label="Progress">
        {moving.map((download) => (
          <DownloadBar key={download.client_download_id} download={download} compact />
        ))}
        {isShow(title.kind) && want.matched && progress.parts > 0 && (
          <span className="cell-note">
            {progress.available} of {progress.parts} in library
          </span>
        )}
      </td>
      <td className="next" data-label="Next">
        <Next want={want} />
      </td>
      <td className="reason" data-label="Reason">
        {want.state === "missing" && want.missed[0] && missedWords(want.missed[0])}
        {want.state === "needs_help" && <FailedReason want={want} />}
      </td>
      <td className="profile" data-label="Profile">
        {want.profile_id}
      </td>
      <td className="muted added" data-label="Added">
        <Ago at={want.added_at} />
      </td>
    </tr>
  );
}

/** "3 failed: encrypted archive · 1 not tried", from the Want's Refusals. */
function FailedReason({ want }: { want: Want }) {
  const loaded = useLoad(
    `refusal_list:want:${want.id}`,
    () => call<RefusalListOutput>("refusal_list", { want_id: want.id }),
    (change) => change.kind === "event" && ["release_refused", "refusal_cleared"].includes(change.event.name),
  );
  if (loaded.status !== "ready") return null;
  const untried = loaded.value.untried.reduce((sum, one) => sum + one.release_names.length, 0);
  return <>{failedWords(loaded.value.refusals, untried)}</>;
}
