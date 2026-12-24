import { MAX_PAGE, call } from "../api";
import { useLoad, ReleaseName, StatePill, When } from "../common";
import { Help } from "../help";
import { type LiveMessage, named } from "../live";
import { TableRow } from "../table-row";
import { TrackerName, useNames } from "../tracker-names";
import { STATES } from "../states";
import type { JobListOutput, JobSummary, ReplacedFile, Title } from "../types";
import {
  canceledByLabel,
  closestRelease,
  countOf,
  endedReason,
  episodesLabel,
  jobReleaseName,
  jobWord,
  qualityLabel,
  sizeLabel,
  sizeTextLabel,
  takenOverLabel,
  triesLabel,
  shownError,
} from "../words";

function refreshes(title: Title) {
  return (change: LiveMessage) =>
    change.kind === "event"
      ? named(change.event).titles.includes(title.id)
      : change.kind === "nudge" && change.nudge.name === "job";
}

/** The Title's ended Jobs, newest first, folded at the page's foot; absent while it has none. */
export function History({ title }: { title: Title }) {
  const loaded = useLoad(
    `job_list:title:${title.id}`,
    () => call<JobListOutput>("job_list", { title_id: title.id, limit: MAX_PAGE }),
    refreshes(title),
  );
  if (loaded.status !== "ready") return null;
  const jobs = loaded.value.items.filter((job) => job.state !== "running");
  if (jobs.length === 0) return null;
  return (
    <details className="season">
      <summary>
        <h2>History</h2>
        <span className="count">{countOf(jobs.length, "Job")}</span>
      </summary>
      <div className="table-scroll">
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>When</th>
              <th>State</th>
              <th>Release</th>
              <th>Quality</th>
              <th className="num">Release size</th>
              <th>Tracker</th>
              <th>Replaced file</th>
            </TableRow>
          </thead>
          <tbody>
            {jobs.map((job) => (
              <Row key={job.id} job={job} />
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}

function Row({ job }: { job: JobSummary }) {
  const said = jobWord(job);
  const release = jobReleaseName(job);
  const closest = closestRelease(job);
  const names = useNames();
  const lead = job.last_step && endedReason(job.last_step, names.tracker);
  // With no Release to name, the reason stands in its place.
  const why = job.state === "failed" && (closest || release) ? lead : "";
  const raw = job.last_step?.detail?.name === "not_placed" ? job.last_step.detail.error : undefined;
  const phrase = canceledByLabel(job) || takenOverLabel(job) || triesLabel(job) || why;
  const parts = Math.max(job.part_ids.length, 1);
  return (
    <TableRow rowStyle="plain">
      <td data-label="When">
        <When at={job.updated_at} />
      </td>
      <td data-label="State">
        <StatePill state={said} />
        {said.tip && !raw && <Help tip={said.tip} about={said.word} />}
        {phrase && <span className="job-phrase"> · {phrase}</span>}
        {raw && <Help details about={said.word} text={shownError(raw)} />}
      </td>
      <td data-label="Release">
        {job.part_numbers.length > 0 && <b>{episodesLabel(job.part_numbers)} </b>}
        {release ? <ReleaseName name={release} /> : closest ? (
          <>
            <ReleaseName name={closest.release_name} className="muted" />
            {closest.held && <> <span className="pill">{STATES.available.word}</span></>}
          </>
        ) : <span className="muted">{lead}</span>}
      </td>
      <td data-label="Quality">
        {job.release_quality && qualityLabel(job.release_quality)}
        {closest && <span className="muted">{qualityLabel({ ...closest.quality, size: null })}</span>}
      </td>
      <td data-label="Release size" className="num">
        {sizeTextLabel(job.release_size)}
        {closest?.quality.size != null && <span className="muted">{sizeLabel(closest.quality.size * parts)}</span>}
      </td>
      <td data-label="Tracker">{job.indexer_id && <TrackerName id={job.indexer_id} />}</td>
      <td data-label="Replaced file">
        <Replaced files={job.replaced} />
      </td>
    </TableRow>
  );
}

/** One file as its Quality and size; several as a count, each behind a question mark. */
export function Replaced({ files }: { files: ReplacedFile[] }) {
  const label = (file: (typeof files)[number]) => qualityLabel({ ...file.quality, size: file.bytes });
  if (files.length === 0) return null;
  if (files.length === 1) return <>{label(files[0])}</>;
  const count = countOf(files.length, "file");
  return (
    <>
      {count}
      <Help
        text={files.map((file) => (
          <span key={`${file.media_path_id}:${file.path}`} className="file">{`${file.path} · ${label(file)}`}</span>
        ))}
        about={count}
      />
    </>
  );
}
