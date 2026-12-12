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
  Title,
  WantGetOutput,
  Warning,
} from "../types";
import { JobStory } from "../job-story";
import {
  CONFIG_ACTION_LABEL,
  WANT_STATE_LABEL,
  WARNING_KIND_LABEL,
  configItemWords,
  countOf,
  episodeCode,
  episodesLabel,
  jobWord,
  partNumbers,
  scanWords,
  timeLabel,
  warningAnswerLabel,
  whenLabel,
} from "../words";

const RECENT = 40;

export function Activity() {
  const jobs = useLoad(
    "activity:jobs",
    () => call<JobListOutput>("job_list", { limit: RECENT }),
    (change, { items: shown }) => {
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
  const fetched = logged.value.items;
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
      {jobs.value.items.length === 0 ? (
        <Empty title="No Jobs yet" />
      ) : (
        <ul className="jobs">
          {jobs.value.items.map((job) => (
            <JobRow key={job.id} job={job} />
          ))}
        </ul>
      )}
      <h2 className="section-title">Events</h2>
      {events.length === 0 ? (
        <Empty title="Nothing has happened yet" />
      ) : (
        <table className="list events stack">
          <tbody>
            {collapse(events).map(({ event, fulfilled }) => (
              <tr key={event.id} className={fresh.has(event.id) ? "arrived" : undefined}>
                <td className="muted when">
                  <Ago at={event.happened_at} />
                </td>
                <td>
                  {describe(event)}
                  {fulfilled && ` · ${WANT_STATE_LABEL.available}`}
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

/** "chooses 14:05", "2 releases refused", "try 2": what a Job waits on or how it ended. */
function jobPhrase(job: JobSummary): string {
  const refused = job.refusals.length;
  if (job.state === "running") {
    const collecting = job.choose_at && (job.stage === "search" || job.stage === "decide");
    return collecting && job.choose_at ? `chooses ${timeLabel(job.choose_at)}` : "";
  }
  if (job.state === "failed" && refused > 0) return `${countOf(refused, "release")} refused`;
  if (job.state === "succeeded" && refused > 0) return `try ${refused + 1}`;
  return "";
}

function JobRow({ job }: { job: JobSummary }) {
  const [open, setOpen] = useState(false);
  useNow();
  const download = job.download && liveDownload(job.download);
  const queued = job.state === "running" && download?.state === "queued";
  const phrase = jobPhrase(job);
  const { word, tone } = jobWord(job, queued);
  return (
    <li className="panel job">
      <button type="button" className="job-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className={`pill pill-${tone}`}>{word}</span>
        <span className="job-name">
          <TitleName title={job.title} />
          {job.part_numbers.length > 0 && <b> {episodesLabel(job.part_numbers)}</b>}
          {phrase && <span className="job-phrase"> · {phrase}</span>}
          {job.release_name && <code className="release muted">{job.release_name}</code>}
        </span>
        <span className="muted job-when">
          <Ago at={job.updated_at} />
        </span>
      </button>
      {job.state === "running" && job.download && !queued && (
        <div className="job-download">
          <DownloadBar download={job.download} />
        </div>
      )}
      {!open && <Refusals job={job} />}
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
  return <Link to="/settings/disk">{warning.root_id}</Link>;
}

function Steps({ job }: { job: JobSummary }) {
  const loaded = useLoad(
    `job_get:${job.id}:${job.updated_at}`,
    async () => {
      const { steps } = await call<JobGetOutput>("job_get", { job_id: job.id });
      // An open Job collecting: its Releases as the Want page lists them.
      if (job.state !== "running" || !job.choose_at || !job.want_id) return { steps };
      const { want } = await call<WantGetOutput>("want_get", { want_id: job.want_id }).catch(() => ({ want: undefined }));
      const collecting = want?.collecting.find((one) => one.job_id === job.id);
      return { steps, choosing: collecting && want ? { collecting, profileId: want.profile_id } : undefined };
    },
    false,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return <JobStory steps={loaded.value.steps} choosing={loaded.value.choosing} />;
}

/** Each Release the Job gave up on, and why. */
function Refusals({ job }: { job: JobSummary }) {
  if (job.refusals.length === 0) return null;
  return (
    <div className="table-scroll">
      <table className="data gave-up stack">
        <thead>
          <tr>
            <th>Refused</th>
            <th>Why</th>
          </tr>
        </thead>
        <tbody>
          {job.refusals.map((refusal, index) => (
            <tr key={index}>
              <td data-label="Refused">
                <code className="release">{refusal.release_name}</code>
              </td>
              <td data-label="Why">{refusal.reason}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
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
      return <>Matched <TitleName title={event.want.title} /></>;
    case "want_rescoped":
      return (
        <>
          Episodes of <TitleName title={event.want.title} />: {event.unskipped.length} in, {event.skipped.length} out
        </>
      );
    case "want_changed":
      return <>Changed the Want of <TitleName title={event.want.title} /></>;
    case "want_fulfilled":
      return <><TitleName title={event.want.title} /> {WANT_STATE_LABEL.available.toLowerCase()}</>;
    case "want_cancelled":
      return <>Cancelled <TitleName title={event.want.title} /></>;
    case "title_changed":
      return <>Updated <TitleName title={event.title} /></>;
    case "tag_added":
      return <>{event.by || "someone"} tagged <TitleName title={event.title} /> <b>{event.tag}</b></>;
    case "tag_removed":
      return <>{event.by || "someone"} untagged <TitleName title={event.title} /> <b>{event.tag}</b></>;
    case "title_removed":
      return (
        <>
          Removed <TitleName title={event.title} />
          {event.files_deleted ? ", files deleted" : ""}
        </>
      );
    case "warning_raised":
      return <><b>{WARNING_KIND_LABEL[event.warning.kind]}</b> <WarningAbout warning={event.warning} /></>;
    case "warning_answered":
      return <>Answered “{warningAnswerLabel(event.warning.kind, event.answer)}” for <WarningAbout warning={event.warning} /></>;
    case "warning_closed":
      return <>Closed <b>{WARNING_KIND_LABEL[event.warning.kind]}</b> <WarningAbout warning={event.warning} /></>;
    case "warning_dismissed":
      return <>Dismissed <b>{WARNING_KIND_LABEL[event.warning.kind]}</b> <WarningAbout warning={event.warning} /></>;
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
          {partsOf(event.parts)}
        </>
      );
    case "release_placed":
      return <>Placed <TitleName title={event.title} />{partsOf(event.parts)}</>;
    case "release_refused":
      return (
        <>
          Refused <code>{event.release_name}</code> for <TitleName title={event.title} />
          {partsOf(event.parts)}: {event.reason}
        </>
      );
    case "part_needs_help":
      return (
        <>
          <TitleName title={event.title} />
          {partsOf([event.part])} needs help: {event.reason}
        </>
      );
    case "refusal_cleared":
      return (
        <>
          {event.by || "someone"} cleared refused releases of <TitleName title={event.title} />
          {partsOf([event.part])}
        </>
      );
    case "part_available":
      return (
        <>
          <TitleName title={event.title} /> {episodeCode(event.part.season, event.part.number)} in library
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
          Adopted <code>{event.path}</code> in <b>{event.root_id}</b>: <TitleName title={event.title} />
        </>
      );
    case "library_ignored":
      return (
        <>
          Ignoring <code>{event.path}</code> in <b>{event.root_id}</b>
        </>
      );
    case "placement_defaulted":
      return (
        <>
          <TitleName title={event.title} /> to <b>{event.root_id}</b> (default): {event.reason}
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
          Feed gap on <b>{event.indexer_id}</b>: catching up
        </>
      );
    case "indexer_failing":
      return (
        <>
          Indexer <b>{event.indexer_id}</b> failing: {event.reason}
        </>
      );
    case "sink_failing":
      return (
        <>
          <b>{configItemWords(event.kind, event.id)}</b> failing: {event.reason}
        </>
      );
    case "history_pruned":
      return (
        <>
          Pruned history: {event.events} events, {event.jobs} Jobs
        </>
      );
    case "import_finished":
      return (
        <>
          {event.by || "someone"} imported:{" "}
          {[
            `${event.titles_added} titles`,
            `${event.files_adopted} files`,
            `${event.wants_added} wanted`,
            `${event.files_outside} outside every Root`,
          ].join(", ")}
        </>
      );
    case "schedule_ran":
      return (
        <>
          <b>{event.schedule}</b> {event.failed ? "failed" : "ran"}: {event.outcome}
        </>
      );
    case "schedule_changed":
      return (
        <>
          <b>{event.schedule}</b> {event.on ? whenLabel(event.when) : "off"}
        </>
      );
    case "onboarding_skipped":
      return <>Onboarding skipped</>;
    case "settings_saved":
      return (
        <>
          Settings saved: <code>{event.keys.join(", ")}</code>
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
      <table className="list feeds stack">
        <tbody>
          {loaded.value.feeds.map((feed) => (
            <tr key={feed.indexer_id}>
              <td>
                <b>{feed.indexer_id}</b>
              </td>
              <td>
                {feed.error ? (
                  <span className="pill pill-trouble">Failing</span>
                ) : feed.has_feed ? (
                  <span className="pill pill-done">Feed</span>
                ) : (
                  <span className="pill pill-wait">Searched daily</span>
                )}
                {feed.gap_open && <span className="cell-note">Gap: catching up</span>}
                {feed.error && <span className="cell-note">{feed.error}</span>}
                {feed.link_error && <span className="cell-note">Links refused: {feed.link_error}</span>}
              </td>
              <td className="muted">
                {feed.polled_at ? (
                  <>
                    Read <Ago at={feed.polled_at} /> · {countOf(feed.seen, "new release")} · {feed.matched} wanted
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
