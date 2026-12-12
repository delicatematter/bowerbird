import { MAX_PAGE, call } from "../api";
import {
  Ago,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  Pager,
  SearchTimes,
  StatePill,
  useChoices,
  useLoad,
} from "../common";
import { liveDownload, useNow } from "../live";
import { useEffect, useRef, useState } from "react";
import { Link, redirect, useLocation } from "../router";
import { SearchLink } from "../search";
import type { DownloadProgress, JobListOutput, WantListOutput } from "../types";
import {
  WANT_STATE_LABEL,
  downloadsLabel,
  isShow,
  missedWords,
  profileWords,
  progressWords,
  scopeLabel,
  wantState,
} from "../words";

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
  // An id alone ("1080p") says little; its description says what it is.
  const choices = useChoices();
  const profileWordsById = new Map<string, string>();
  if (choices.status === "ready") {
    for (const profile of choices.value.profiles) profileWordsById.set(profile.id, profileWords(profile));
  }
  // A film's Want is always the film: the column only says something for shows.
  const shows = loaded.status === "ready" && loaded.value.wants.some((want) => isShow(want.title.kind));

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && (
          <span className="count">
            {loaded.value.total} {name ? "matching" : "pending or on the way"}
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
          <Empty title="Nothing matches">
            <p>No Want by that name is pending or on the way.</p>
          </Empty>
        ) : loaded.value.total === 0 ? (
          <Empty title="Nothing is wanted right now">
            <p>
              <SearchLink>Search for a film or show</SearchLink> to want it.
            </p>
          </Empty>
        ) : (
          <table className="list">
            <thead>
              <tr>
                <th>Name</th>
                <th>Where it stands</th>
                {shows && <th>Episodes</th>}
                <th>Profile</th>
                <th>Added</th>
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <tr key={want.id}>
                  <td>
                    <Link to={`/wants/${want.id}`}>{want.title.name}</Link>
                    {want.title.year != null && <span className="muted"> ({want.title.year})</span>}{" "}
                    <KindTag kind={want.title.kind} />
                  </td>
                  <td>
                    <StatePill state={wantState(want)} label={WANT_STATE_LABEL[wantState(want)]} />
                    <span className="cell-note">
                      {loaded.value.downloads.has(want.id) ? (
                        <Downloading downloads={loaded.value.downloads.get(want.id) ?? []} />
                      ) : want.matched ? (
                        progressWords(want.progress, want.title.kind)
                      ) : undefined}
                    </span>
                    {want.missed[0] && <span className="cell-note">{missedWords(want.missed[0])}</span>}
                    <span className="cell-note">
                      <SearchTimes want={want} />
                    </span>
                  </td>
                  {shows && <td>{scopeLabel(want.scope, want.title.kind)}</td>}
                  <td>
                    {want.profile_id}
                    {profileWordsById.get(want.profile_id) && (
                      <span className="cell-note">{profileWordsById.get(want.profile_id)}</span>
                    )}
                  </td>
                  <td className="muted added">
                    <Ago at={want.added_at} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
      {loaded.status === "ready" && <Pager path="/wants" page={page} pages={Math.ceil(loaded.value.total / PAGE)} />}
    </section>
  );
}

function Downloading({ downloads }: { downloads: DownloadProgress[] }) {
  useNow();
  return <>{downloadsLabel(downloads.map(liveDownload))}</>;
}

