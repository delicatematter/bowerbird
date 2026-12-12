import { useState } from "react";
import { call } from "../api";
import { DownloadBar, Empty, ErrorBox, Loading, useLoad } from "../common";
import { Link } from "../router";
import type {
  EventListOutput,
  FeedListOutput,
  JobGetOutput,
  JobListOutput,
  JobSummary,
  LoggedEvent,
  Part,
  RuleDecision,
  StepResult,
  Title,
} from "../types";
import {
  DOWNLOAD_STATE_LABEL,
  JOB_STATE_LABEL,
  STAGE_LABEL,
  episodeCode,
  episodesLabel,
  jobTone,
  partNumbers,
  timeLabel,
} from "../words";

const RECENT = 40;

export function Activity() {
  const loaded = useLoad(
    () =>
      Promise.all([
        call<JobListOutput>("job_list", { limit: RECENT }),
        call<EventListOutput>("event_list", { limit: RECENT }),
      ]),
    [],
    ([{ jobs }]) => jobs.some((job) => job.state === "running"),
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const [{ jobs }, { events }] = loaded.value;

  return (
    <section>
      <div className="page-head">
        <h1>Activity</h1>
      </div>
      <Feeds />
      <h2 className="section-title">Jobs</h2>
      {jobs.length === 0 ? (
        <Empty title="No Jobs yet">A Job starts when a wanted film or episode is out and missing.</Empty>
      ) : (
        <ul className="jobs">
          {jobs.map((job) => (
            <JobRow key={job.id} job={job} />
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

function JobRow({ job }: { job: JobSummary }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="panel job">
      <button type="button" className="job-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className={`pill pill-${jobTone(job.state)}`}>{JOB_STATE_LABEL[job.state]}</span>
        <span className="job-name">
          <TitleName title={job.title} />
          {job.part_numbers.length > 0 && <b> {episodesLabel(job.part_numbers)}</b>}
          <span className="muted"> · {job.release_name ?? "no release chosen"}</span>
        </span>
        <span className="muted job-when">
          {job.state !== "running"
            ? timeLabel(job.updated_at)
            : job.download?.state === "queued"
              ? DOWNLOAD_STATE_LABEL.queued
              : STAGE_LABEL[job.stage]}
        </span>
      </button>
      {job.state === "running" && job.download && job.download.state !== "queued" && (
        <div className="job-download">
          <DownloadBar download={job.download} />
        </div>
      )}
      {job.state === "shadowed" && (
        <p className="notice">
          Shadow mode is on: Bowerbird chose this release but downloaded nothing. Turn{" "}
          <code>engine.shadow</code> off to let it fetch.
        </p>
      )}
      {job.state === "failed" && !open && <GaveUp job={job} />}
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

function Steps({ job }: { job: JobSummary }) {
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
          {ruleRejections(step) ?? <span>{step.reason}</span>}
        </li>
      ))}
    </ol>
  );
}

/** Every Release a failed Job gave up on, from its `refuse` Steps; the head names only the last. */
function GaveUp({ job }: { job: JobSummary }) {
  const loaded = useLoad(() => call<JobGetOutput>("job_get", { job_id: job.id }), [job.id, job.updated_at]);
  if (loaded.status !== "ready") return null;
  const refused = loaded.value.steps.filter((step) => step.step === "refuse");
  if (refused.length === 0) return null;
  return (
    <ul className="gave-up">
      {refused.map((step, index) => (
        <li key={index}>
          Gave up on <code>{step.release_name}</code>: {step.reason}
        </li>
      ))}
    </ul>
  );
}

/** Which Rules rejected a Release and why, from the Decide step's per-Rule decisions. */
function ruleRejections(step: StepResult) {
  // `detail` is per-Step JSON with no schema; Decide's is the list of RuleDecisions.
  if (step.outcome !== "rejected" || !Array.isArray(step.detail)) return null;
  const rejected = (step.detail as RuleDecision[]).filter((rule) => rule.verdict === "reject");
  if (rejected.length === 0) return null;
  return (
    <ul className="rule-rejections">
      {rejected.map((rule) => (
        <li key={rule.rule}>
          Rejected by the <b>{rule.rule}</b> rule: {rule.reason}
        </li>
      ))}
    </ul>
  );
}

/** " S01E01–E03", or nothing for a film. */
function partsOf(parts: Part[]): string {
  const numbers = partNumbers(parts);
  return numbers.length > 0 ? ` ${episodesLabel(numbers)}` : "";
}

function describe(event: LoggedEvent) {
  switch (event.name) {
    case "want_added":
      return <>Wanted <TitleName title={event.want.title} /></>;
    case "want_matched":
      return <>Matched <TitleName title={event.want.title} /> to the metadata source</>;
    case "want_rescoped":
      return (
        <>
          Changed the episodes of <TitleName title={event.want.title} />: {event.unskipped.length} in,{" "}
          {event.skipped.length} out
        </>
      );
    case "want_changed":
      return <>Changed what is wanted of <TitleName title={event.want.title} /></>;
    case "want_fulfilled":
      return <>Got everything wanted of <TitleName title={event.want.title} /></>;
    case "want_cancelled":
      return <>Cancelled <TitleName title={event.want.title} /></>;
    case "title_changed":
      return <>Changed the Profile or following of <TitleName title={event.title} /></>;
    case "title_removed":
      return (
        <>
          Removed <TitleName title={event.title} /> from the library
          {event.files_deleted ? ", its files deleted" : ""}
        </>
      );
    case "warning_raised":
      return <><TitleName title={event.warning.title} />: {event.warning.message}</>;
    case "warning_answered":
      return <>Answered “{event.answer}” for <TitleName title={event.warning.title} /></>;
    case "warning_closed":
      return <>Settled by itself for <TitleName title={event.warning.title} />: {event.warning.message}</>;
    case "release_chosen":
      return (
        <>
          Chose <code>{event.release_name}</code> for <TitleName title={event.title} />
          {partsOf(event.parts)}
        </>
      );
    case "release_grabbed":
      return (
        <>
          Sent <code>{event.release_name}</code> for <TitleName title={event.title} />
          {partsOf(event.parts)} to the download client
        </>
      );
    case "release_placed":
      return <>Placed <TitleName title={event.title} />{partsOf(event.parts)} in the library</>;
    case "release_refused":
      return (
        <>
          Gave up on <code>{event.release_name}</code> for <TitleName title={event.title} />
          {partsOf(event.parts)}: {event.reason}
        </>
      );
    case "part_needs_help":
      return (
        <>
          <TitleName title={event.title} />
          {partsOf([event.part])} needs help: too many releases failed
        </>
      );
    case "part_available":
      return (
        <>
          <TitleName title={event.title} /> {episodeCode(event.part.season, event.part.number)} is in the library
        </>
      );
    case "library_scanned":
      return (
        <>
          Scanned <b>{event.root_id}</b>: {event.adopted} new, {event.known} known,{" "}
          {event.unmatched} not matched{event.gone > 0 ? `, ${event.gone} gone from disk` : ""}
        </>
      );
    case "placement_defaulted":
      return (
        <>
          <TitleName title={event.title} /> went to <b>{event.root_id}</b>, the default: {event.reason}
        </>
      );
    case "config_applied":
      return (
        <>
          {event.by || "someone"} changed Config:{" "}
          {event.changes.map((change) => `${change.action} ${change.kind} ${change.id}`).join(", ")}
        </>
      );
    case "feed_gap":
      return (
        <>
          The feed of indexer <b>{event.indexer_id}</b> moved past where it was left off; searching
          everything missing sooner for a while
        </>
      );
    case "indexer_failing":
      return (
        <>
          Indexer <b>{event.indexer_id}</b> needs attention: {event.reason}. Its downloads wait
        </>
      );
    default: {
      // A new Event fails the typecheck here until it gets words.
      const unknown: never = event;
      return <code>{(unknown as { name: string }).name}</code>;
    }
  }
}

/** Each Indexer's Feed: whether it is followed, its last poll, and a gap being caught up. */
function Feeds() {
  const loaded = useLoad(() => call<FeedListOutput>("feed_list"), []);
  if (loaded.status !== "ready" || loaded.value.feeds.length === 0) return null;
  return (
    <>
      <h2 className="section-title">Feeds</h2>
      <table className="list feeds">
        <tbody>
          {loaded.value.feeds.map((feed) => (
            <tr key={feed.indexer_id}>
              <td>
                <b>{feed.indexer_id}</b>
              </td>
              <td>
                {feed.error ? (
                  <span className="pill pill-trouble">Feed failing</span>
                ) : feed.has_feed ? (
                  <span className="pill pill-done">Following its feed</span>
                ) : (
                  <span className="pill pill-wait">Searched daily</span>
                )}
                {feed.gap_open && <span className="cell-note">Missed releases; looking through everything missing</span>}
                {feed.error && <span className="cell-note">{feed.error}</span>}
                {feed.link_error && <span className="cell-note">Turning down release links: {feed.link_error}</span>}
              </td>
              <td className="muted">
                {feed.polled_at
                  ? `Last read ${timeLabel(feed.polled_at)}: ${feed.seen} new, ${feed.matched} wanted`
                  : "Not read yet"}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
