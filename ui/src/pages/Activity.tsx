import { useState } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, useLoad } from "../common";
import { Link } from "../router";
import type {
  EventListOutput,
  Job,
  JobGetOutput,
  JobListOutput,
  LoggedEvent,
  RuleDecision,
  StepResult,
  Title,
  Want,
  WantListOutput,
} from "../types";
import { JOB_STATE_LABEL, STAGE_LABEL, episodeCode, jobTone, timeLabel } from "../words";

const RECENT = 40;

export function Activity() {
  // Jobs carry only their Want's id; the Want names the film or show.
  const loaded = useLoad(
    () =>
      Promise.all([
        call<JobListOutput>("job_list", { limit: RECENT }),
        call<WantListOutput>("want_list"),
        call<EventListOutput>("event_list", { limit: RECENT }),
      ]),
    [],
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const [{ jobs }, { wants }, { events }] = loaded.value;
  const wantsById = new Map(wants.map((want) => [want.id, want]));

  return (
    <section>
      <div className="page-head">
        <h1>Activity</h1>
      </div>
      <h2 className="section-title">Jobs</h2>
      {jobs.length === 0 ? (
        <Empty title="No Jobs yet">A Job starts when a wanted film or episode is out and missing.</Empty>
      ) : (
        <ul className="jobs">
          {jobs.map((job) => (
            <JobRow key={job.id} job={job} want={wantsById.get(job.want_id)} />
          ))}
        </ul>
      )}
      <h2 className="section-title">Events</h2>
      {events.length === 0 ? (
        <Empty title="Nothing has happened yet" />
      ) : (
        <table className="list events">
          <tbody>
            {events.map((event) => (
              <tr key={event.id}>
                <td className="muted when">{timeLabel(event.happened_at)}</td>
                <td>{describe(event)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function JobRow({ job, want }: { job: Job; want?: Want }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="panel job">
      <button type="button" className="job-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className={`pill pill-${jobTone(job.state)}`}>{JOB_STATE_LABEL[job.state]}</span>
        <span className="job-name">
          {want ? <TitleName title={want.title} /> : `Want ${job.want_id}`}
          <span className="muted"> · {job.release_name ?? "no release chosen"}</span>
        </span>
        <span className="muted job-when">
          {job.state === "running" ? STAGE_LABEL[job.stage] : timeLabel(job.updated_at)}
        </span>
      </button>
      {job.state === "shadowed" && (
        <p className="notice">
          Shadow mode is on: Bowerbird chose this release but downloaded nothing. Turn{" "}
          <code>engine.shadow</code> off to let it fetch.
        </p>
      )}
      {open && <Steps job={job} />}
    </li>
  );
}

function TitleName({ title }: { title: Title }) {
  return (
    <Link to={`/titles/${title.id}`}>
      {title.name}
      {title.year != null && ` (${title.year})`}
    </Link>
  );
}

function Steps({ job }: { job: Job }) {
  const loaded = useLoad(() => call<JobGetOutput>("job_get", { job_id: job.id }), [job.id, job.updated_at]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { steps } = loaded.value;
  if (steps.length === 0) return <p className="muted">No step has finished yet.</p>;
  return (
    <ol className="steps">
      {steps.map((step, index) => (
        <li key={index} className={`step step-${step.outcome}`}>
          <span className="step-what">
            {STAGE_LABEL[step.stage]} <span className="muted">· {step.step}</span>
          </span>
          {step.release_name && <code className="step-release">{step.release_name}</code>}
          {refusals(step) ?? <span>{step.reason}</span>}
        </li>
      ))}
    </ol>
  );
}

/** Which Rules refused a Release and why, from the Decide step's per-Rule decisions. */
function refusals(step: StepResult) {
  if (step.outcome !== "rejected" || !Array.isArray(step.detail)) return null;
  const refused = (step.detail as RuleDecision[]).filter((rule) => rule.verdict === "reject");
  if (refused.length === 0) return null;
  return (
    <ul className="refusals">
      {refused.map((rule) => (
        <li key={rule.rule}>
          Refused by the <b>{rule.rule}</b> rule: {rule.reason}
        </li>
      ))}
    </ul>
  );
}

type Snapshot = { want?: Want; title?: Title; part?: { season?: number | null; number?: number | null } };

function describe(event: LoggedEvent) {
  const { want, title, part } = event as unknown as Snapshot;
  const name = want ? <TitleName title={want.title} /> : title ? <TitleName title={title} /> : null;
  switch (event.name) {
    case "want_added":
      return <>Wanted {name}</>;
    case "want_matched":
      return <>Matched {name} to the metadata source</>;
    case "want_rescoped": {
      const moved = event as unknown as { unskipped: unknown[]; skipped: unknown[] };
      return (
        <>
          Changed the episodes of {name}: {moved.unskipped.length} in, {moved.skipped.length} out
        </>
      );
    }
    case "want_paused":
      return <>Paused {name}</>;
    case "want_resumed":
      return <>Resumed {name}</>;
    case "want_cancelled":
      return <>Cancelled {name}</>;
    case "part_available":
      return (
        <>
          {name} {episodeCode(part?.season, part?.number)} is in the library
        </>
      );
    case "library_scanned": {
      const scan = event as unknown as { library_id: string; adopted: number; known: number; unmatched: number };
      return (
        <>
          Scanned library <b>{scan.library_id}</b>: {scan.adopted} new, {scan.known} known, {scan.unmatched} not
          matched
        </>
      );
    }
    case "config_applied":
      return <>Config changed</>;
    default:
      return <code>{event.name}</code>;
  }
}
