import { useState } from "react";
import { MAX_PAGE, call } from "../api";
import { WantActions } from "../actions";
import { Empty, ErrorBox, KindTag, Loading, StatePill, useChoices, useLoad } from "../common";
import { Link, navigate } from "../router";
import type { DownloadProgress, JobListOutput, WantListOutput } from "../types";
import { WANT_STATE_LABEL, type WantState, dateLabel, downloadsLabel, profileWords, scopeLabel, wantState } from "../words";

const STATES: WantState[] = ["pending", "active", "waiting", "stuck"];

/** `state` comes from the query string, so the header's count can link to the stuck ones. */
export function Wants({ state: asked }: { state: string | null }) {
  const state = STATES.find((known) => known === asked) ?? "";
  const [version, setVersion] = useState(0);
  const loaded = useLoad(
    async () => {
      const [{ wants: all }, { jobs }] = await Promise.all([
        call<WantListOutput>("want_list", {}),
        call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE }),
      ]);
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      const wants = state ? all.filter((want) => wantState(want) === state) : all;
      return { wants, downloads, running: jobs.length > 0 };
    },
    [state, version],
    (value) => value.running,
  );
  // Ids alone ("1080p", "films") say little; their bounds and path say what they are.
  const choices = useChoices();
  const profileWordsById = new Map<string, string>();
  const libraryPathById = new Map<string, string>();
  if (choices.status === "ready") {
    for (const profile of choices.value.profiles) profileWordsById.set(profile.id, profileWords(profile));
    for (const library of choices.value.libraries) {
      if (library.path) libraryPathById.set(library.id, library.path);
    }
  }

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && <span className="count">{loaded.value.wants.length}</span>}
      </div>
      <div className="toolbar">
        <select value={state} onChange={(event) => navigate(event.target.value ? `/wants?state=${event.target.value}` : "/wants")}>
          <option value="">Every state</option>
          {STATES.map((s) => (
            <option key={s} value={s}>
              {WANT_STATE_LABEL[s]}
            </option>
          ))}
        </select>
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.wants.length === 0 ? (
          state ? (
            <Empty title={`No Wants are ${WANT_STATE_LABEL[state].toLowerCase()}`} />
          ) : (
            <Empty title="Nothing is wanted yet">
              <p>
                A Want asks Bowerbird to get a film or a show and keep it.{" "}
                <Link to="/add">Add a Want</Link>.
              </p>
            </Empty>
          )
        ) : (
          <table className="list">
            <thead>
              <tr>
                <th>Name</th>
                <th>State</th>
                <th>What</th>
                <th>Profile</th>
                <th>Library</th>
                <th>Added</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {loaded.value.wants.map((want) => (
                <tr key={want.id}>
                  <td>
                    <Link to={`/titles/${want.title.id}`}>{want.title.name}</Link>
                    {want.title.year != null && <span className="muted"> ({want.title.year})</span>}{" "}
                    <KindTag kind={want.title.kind} />
                  </td>
                  <td>
                    <StatePill state={wantState(want)} label={WANT_STATE_LABEL[wantState(want)]} />
                    <span className="cell-note">{downloadsLabel(loaded.value.downloads.get(want.id) ?? [])}</span>
                  </td>
                  <td>{scopeLabel(want.scope, want.title.kind)}</td>
                  <td>
                    {want.profile_id}
                    {profileWordsById.get(want.profile_id) && (
                      <span className="cell-note">{profileWordsById.get(want.profile_id)}</span>
                    )}
                  </td>
                  <td>
                    {want.library_id}
                    {libraryPathById.get(want.library_id) && (
                      <span className="cell-note">{libraryPathById.get(want.library_id)}</span>
                    )}
                  </td>
                  <td className="muted">{dateLabel(want.added_at)}</td>
                  <td className="row-actions">
                    <WantActions want={want} onChanged={() => setVersion((v) => v + 1)} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
    </section>
  );
}
