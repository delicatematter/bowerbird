import { useEffect, useState } from "react";
import { call } from "../api";
import { Ago, DownloadBar, Empty, ErrorBox, Loading, useLoad } from "../common";
import { liveDownload, named, onChange, useNow } from "../live";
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
  Warning,
} from "../types";
import {
  CONFIG_ACTION_LABEL,
  DOWNLOAD_STATE_LABEL,
  JOB_STATE_LABEL,
  STAGE_LABEL,
  configItemWords,
  episodeCode,
  episodesLabel,
  jobTone,
  partNumbers,
  scanWords,
  sizeLabel,
  warningAnswerLabel,
} from "../words";

const RECENT = 40;

export function Activity() {
  const jobs = useLoad(
    "activity:jobs",
    () => call<JobListOutput>("job_list", { limit: RECENT }),
    (change, { jobs: shown }) => {
      if (change.kind === "event") return named(change.event).jobs.length > 0;
      if (change.kind !== "nudge") return false;
      if (change.nudge.name === "job") return true;
      // A Download shown moves by itself; a new one belongs to a Job to re-read.
      const id = change.nudge.name === "download" ? change.nudge.download.client_download_id : undefined;
      return id !== undefined && !shown.some((job) => job.download?.client_download_id === id);
    },
  );
  // Not re-read on each Event: the stream's own are prepended as they come.
  const logged = useLoad("activity:events", () => call<EventListOutput>("event_list", { limit: RECENT }), () => false);
  const [arrived, setArrived] = useState<LoggedEvent[]>([]);
  useEffect(
    () =>
      onChange((change) => {
        if (change.kind === "event") setArrived((before) => [change.event, ...before].slice(0, RECENT));
      }),
    [],
  );
  if (jobs.status === "loading" || logged.status === "loading") return <Loading />;
  if (jobs.status === "failed") return <ErrorBox error={jobs.error} />;
  if (logged.status === "failed") return <ErrorBox error={logged.error} />;
  const fetched = logged.value.events;
  const known = new Set(fetched.map((event) => event.id));
  const fresh = new Set(arrived.map((event) => event.id));
  const events = [...arrived.filter((event) => !known.has(event.id)), ...fetched];

  return (
    <section>
      <div className="page-head">
        <h1>Activity</h1>
      </div>
      <Feeds />
      <h2 className="section-title">Jobs</h2>
      {jobs.value.jobs.length === 0 ? (
        <Empty title="No Jobs yet">A Job starts when a wanted film or episode is out and missing.</Empty>
      ) : (
        <ul className="jobs">
          {jobs.value.jobs.map((job) => (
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
            {collapse(events).map(({ event, fulfilled }) => (
              <tr key={event.id} className={fresh.has(event.id) ? "arrived" : undefined}>
                <td className="muted when">
                  <Ago at={event.happened_at} />
                </td>
                <td>
                  {describe(event)}
                  {fulfilled && "; everything wanted is in"}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/**
 * One line per completion: Place also writes `part_available` for each Part and, for the last
 * one, `want_fulfilled`. Those fold into their `release_placed` when it is in the list.
 */
function collapse(events: LoggedEvent[]): { event: LoggedEvent; fulfilled: boolean }[] {
  const placedParts = new Set<string>();
  const placedWants = new Set<string>();
  for (const event of events) {
    if (event.name !== "release_placed") continue;
    for (const part of event.parts) placedParts.add(part.id);
    if (event.want_id) placedWants.add(event.want_id);
  }
  const fulfilled = new Set<string>();
  for (const event of events) {
    if (event.name === "want_fulfilled" && placedWants.has(event.want.id)) fulfilled.add(event.want.id);
  }
  return events.flatMap((event) => {
    if (event.name === "part_available" && placedParts.has(event.part.id)) return [];
    if (event.name === "want_fulfilled" && fulfilled.has(event.want.id)) return [];
    const done = event.name === "release_placed" && !!event.want_id && fulfilled.has(event.want_id);
    return [{ event, fulfilled: done }];
  });
}

function JobRow({ job }: { job: JobSummary }) {
  const [open, setOpen] = useState(false);
  useNow();
  const download = job.download && liveDownload(job.download);
  // Running, but only waiting in the client's queue: not Working yet.
  const queued = job.state === "running" && download?.state === "queued";
  return (
    <li className="panel job">
      <button type="button" className="job-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className={`pill pill-${queued ? "wait" : jobTone(job.state)}`}>
          {queued ? DOWNLOAD_STATE_LABEL.queued : JOB_STATE_LABEL[job.state]}
        </span>
        <span className="job-name">
          <TitleName title={job.title} />
          {job.part_numbers.length > 0 && <b> {episodesLabel(job.part_numbers)}</b>}
          <span className="muted"> · {job.release_name ?? "no release chosen"}</span>
        </span>
        <span className="muted job-when">
          {job.state !== "running" ? <Ago at={job.updated_at} /> : queued ? "" : STAGE_LABEL[job.stage]}
        </span>
      </button>
      {job.state === "running" && job.download && !queued && (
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

/** A Warning names a Title, or for a refused scan the place on disk. */
function WarningAbout({ warning }: { warning: Warning }) {
  if (warning.title) return <TitleName title={warning.title} />;
  return <Link to="/disk">{warning.root_id}</Link>;
}

function Steps({ job }: { job: JobSummary }) {
  const loaded = useLoad(`job_get:${job.id}:${job.updated_at}`, () => call<JobGetOutput>("job_get", { job_id: job.id }), false);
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
  const loaded = useLoad(`job_get:${job.id}:${job.updated_at}`, () => call<JobGetOutput>("job_get", { job_id: job.id }), false);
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
      return <>Updated <TitleName title={event.title} />: its details, Profile or following</>;
    case "tag_added":
      return <>{event.by || "someone"} tagged <TitleName title={event.title} /> <b>{event.tag}</b></>;
    case "tag_removed":
      return <>{event.by || "someone"} took the tag <b>{event.tag}</b> off <TitleName title={event.title} /></>;
    case "title_removed":
      return (
        <>
          Removed <TitleName title={event.title} /> from the library
          {event.files_deleted ? ", its files deleted" : ""}
        </>
      );
    case "warning_raised":
      return <><WarningAbout warning={event.warning} />: {event.warning.message}</>;
    case "warning_answered":
      return <>Answered “{warningAnswerLabel(event.warning.kind, event.answer)}” for <WarningAbout warning={event.warning} /></>;
    case "warning_closed":
      return <>Settled by itself for <WarningAbout warning={event.warning} />: {event.warning.message}</>;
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
    case "refusal_cleared":
      return (
        <>
          {event.by || "someone"} cleared the given-up releases of <TitleName title={event.title} />
          {partsOf([event.part])}, so it is searched again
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
          Scanned <b>{event.root_id}</b>: {scanWords(event)}
        </>
      );
    case "library_adopted":
      return (
        <>
          <code>{event.path}</code> in <b>{event.root_id}</b> is <TitleName title={event.title} />
        </>
      );
    case "library_ignored":
      return (
        <>
          Ignoring <code>{event.path}</code> in <b>{event.root_id}</b> from now on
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
          {event.changes
            .map((change) => `${CONFIG_ACTION_LABEL[change.action]} ${configItemWords(change.kind, change.id)}`)
            .join(", ")}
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
    case "sink_failing":
      return (
        <>
          The <b>{configItemWords(event.kind, event.id)}</b> cannot be told: {event.reason}
        </>
      );
    case "backup_created":
      return (
        <>
          {event.by ?? "The schedule"} made backup <b>{event.backup}</b> ({sizeLabel(event.size_bytes)})
        </>
      );
    case "backup_failed":
      return <>The scheduled backup failed: {event.reason}</>;
    case "backup_removed":
      return (
        <>
          {event.by ?? "The schedule"} removed backup <b>{event.backup}</b>
        </>
      );
    case "history_pruned":
      return (
        <>
          Deleted old history: {event.events} events and {event.jobs} finished jobs
        </>
      );
    case "takeover_applied":
      return (
        <>
          {event.by || "someone"} took over: {event.wants_added} wanted,{" "}
          {event.wants_changed} changed, {event.titles_set} given a Profile, {event.unchanged} unchanged,{" "}
          {event.skipped} skipped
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
  const loaded = useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "feed") ||
      (change.kind === "event" && ["feed_gap", "indexer_failing", "config_applied"].includes(change.event.name)),
  );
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
                {feed.polled_at ? (
                  <>
                    Last read <Ago at={feed.polled_at} />: {feed.seen} new, {feed.matched} wanted
                  </>
                ) : (
                  "Not read yet"
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
