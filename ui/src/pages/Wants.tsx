import { MAX_PAGE, call } from "../api";
import { Empty, ErrorBox, KindTag, Loading, StatePill, useChanged, useChoices, useLoad } from "../common";
import { Link } from "../router";
import type { DownloadProgress, JobListOutput, WantListOutput } from "../types";
import {
  WANT_STATE_LABEL,
  dateLabel,
  downloadsLabel,
  profileWords,
  progressWords,
  scopeLabel,
  wantState,
} from "../words";

/** The queue: what is pending or on its way. A fulfilled Want is gone, so this is never the library. */
export function Wants() {
  const changed = useChanged();
  const loaded = useLoad(
    async () => {
      const [{ wants }, { jobs }] = await Promise.all([
        call<WantListOutput>("want_list", {}),
        call<JobListOutput>("job_list", { state: "running", limit: MAX_PAGE }),
      ]);
      const downloads = new Map<string, DownloadProgress[]>();
      for (const job of jobs) {
        if (job.download && job.want_id) {
          downloads.set(job.want_id, [...(downloads.get(job.want_id) ?? []), job.download]);
        }
      }
      return { wants, downloads, running: jobs.length > 0 };
    },
    [changed],
    (value) => value.running,
  );
  // An id alone ("1080p") says little; its Tiers say what it is.
  const choices = useChoices();
  const profileWordsById = new Map<string, string>();
  if (choices.status === "ready") {
    for (const profile of choices.value.profiles) profileWordsById.set(profile.id, profileWords(profile));
  }

  return (
    <section>
      <div className="page-head">
        <h1>Wants</h1>
        {loaded.status === "ready" && <span className="count">{loaded.value.wants.length} pending or on the way</span>}
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.wants.length === 0 ? (
          <Empty title="Nothing is wanted right now">
            <p>
              Everything asked for is in the <Link to="/">library</Link>. <Link to="/add">Add a film or show</Link>.
            </p>
          </Empty>
        ) : (
          <table className="list">
            <thead>
              <tr>
                <th>Name</th>
                <th>Where it stands</th>
                <th>What</th>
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
                    <span className="cell-note">
                      <Link to={`/titles/${want.title.id}`}>Library page</Link>
                    </span>
                  </td>
                  <td>
                    <StatePill state={wantState(want)} label={WANT_STATE_LABEL[wantState(want)]} />
                    <span className="cell-note">
                      {downloadsLabel(loaded.value.downloads.get(want.id) ?? []) ??
                        (want.matched ? progressWords(want.progress, want.title.kind) : undefined)}
                    </span>
                  </td>
                  <td>{scopeLabel(want.scope, want.title.kind)}</td>
                  <td>
                    {want.profile_id}
                    {profileWordsById.get(want.profile_id) && (
                      <span className="cell-note">{profileWordsById.get(want.profile_id)}</span>
                    )}
                  </td>
                  <td className="muted">{dateLabel(want.added_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
    </section>
  );
}
