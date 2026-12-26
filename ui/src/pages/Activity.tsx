import { type ReactNode, useEffect, useState } from "react";
import { MAX_PAGE, type OperationError, call } from "../api";
import { PageHead } from "../page-head";
import { Segment, Segmented } from "../segmented";
import { When, DownloadBar, Empty, ErrorBox, Joined, Loading, NoMatches, QuotaSpent, toOperationError, useLoad, ReleaseName, StatePill, Waiting } from "../common";
import { liveDownload, named, onChange, useNow } from "../live";
import { unsent } from "../live-downloads";
import { Link, redirect, useLocation } from "../router";
import { STATES } from "../states";
import type {
  ChangedValue,
  ConfigChange,
  EventListOutput,
  FeedListOutput,
  JobGetOutput,
  JobListOutput,
  JobSummary,
  LoggedEvent,
  Part,
  Title,
  TitleReadOutput,
  Want,
} from "../types";
import { CancelDownload } from "../cancel-download";
import { ChosenReason } from "../chosen-why";
import { FilterBar, FilterChips, MoreOnScroll } from "../paged-list";
import { eventList } from "../event-list";
import { Help } from "../help";
import { JobStory } from "../job-story";
import { runsOf } from "../runs";
import { TrackerName, useNames, useTrackerList } from "../tracker-names";
import { ColumnTable, type Columns } from "../columns";
import { TableRow } from "../table-row";
import { Tasks, useTaskRun } from "../task-bar";
import { rulesOf, TIDY_RULE } from "../tidy";
import { useTidyRules } from "../tidy-rule-dialog";
import { Replaced } from "./TitleHistory";
import { WarningPill, WarningSubject } from "./Warnings";
import {
  BOWERBIRD,
  CONFIG_ACTION_LABEL,
  HOSTS_ADDED_LABEL,
  FEED_GAP_LABEL,
  failedRunWords,
  feedTroubleWord,
  changedValueWords,
  warningClosedWords,
  canceledByLabel,
  configItemWords,
  capitalized,
  countOf,
  dotJoined,
  endedReason,
  episodeCode,
  episodesLabel,
  isShow,
  jobReleaseName,
  jobWord,
  MOVED_LABEL,
  nameAndYear,
  noRoom,
  RUN_CAUSE_LABEL,
  SCANNED_LABEL,
  partNumbers,
  scopeLabel,
  scanWords,
  momentLabel,
  takenOverLabel,
  titleRunLabel,
  triesLabel,
  warningAnswerLabel,
  whenLabel,
  reasonWords,
  SHADOWED_LABEL,
  shownError,
  priorityWords,
} from "../words";

const RECENT = 40;

export function Activity() {
  const { query } = useLocation();
  const titleId = query.get("title") ?? undefined;
  const filter = filterOf(query);
  const tab = query.get("tab") ?? "jobs";
  const names = namesOf(filter);
  const tasks = useTaskRun();
  const jobsKey = `activity:jobs:${titleId ?? ""}`;
  const jobs = useLoad(
    jobsKey,
    async () => {
      const [running, recent] = await Promise.all([
        call<JobListOutput>("job_list", { state: "running", title_id: titleId, limit: MAX_PAGE }),
        call<JobListOutput>("job_list", { title_id: titleId, limit: RECENT }),
      ]);
      return {
        running: running.items,
        ended: recent.items.filter((job) => job.state !== "running"),
        endedTotal: recent.total - running.total,
      };
    },
    (change, { running: shown }) => {
      if (change.kind === "event") return named(change.event).jobs.length > 0;
      if (change.kind !== "nudge") return false;
      if (change.nudge.name === "job") return true;
      // A Download shown moves by itself; a new one belongs to a Job to re-read.
      const id = change.nudge.name === "download" ? change.nudge.download.client_download_id : undefined;
      return id !== undefined && !shown.some((job) => job.download?.client_download_id === id);
    },
  );
  // The stream's Events are prepended as they come; the list is re-read only to name a new `by`.
  const eventsKey = `activity:events:${titleId ?? ""}:${filter}`;
  const read = useLoad(
    eventsKey,
    async () => {
      const [page, title] = await Promise.all([
        call<EventListOutput>("event_list", { limit: RECENT, title_id: titleId, names }),
        titleId ? call<TitleReadOutput>("title_read", { title_id: titleId }).then((got) => got.title) : undefined,
      ]);
      return { ...page, title };
    },
    (change, { callers }) => {
      if (change.kind !== "event") return false;
      const by = byOf(change.event);
      return !!by && !(by in callers);
    },
  );
  const [arrived, setArrived] = useState<LoggedEvent[]>([]);
  useEffect(() => {
    setArrived([]);
    return onChange((change) => {
      if (change.kind !== "event" || (titleId && titleIdOf(change.event) !== titleId)) return;
      if (filter && !namesOf(filter).includes(change.event.name)) return;
      setArrived((before) => [change.event, ...before].slice(0, RECENT));
    });
  }, [titleId, filter]);
  const [older, setOlder] = useState<Older>();
  const [olderJobs, setOlderJobs] = useState<OlderJobs>();
  const [reading, setReading] = useState(false);
  const [readError, setReadError] = useState<OperationError>();
  const [readingJobs, setReadingJobs] = useState(false);
  const [jobsError, setJobsError] = useState<OperationError>();
  if (jobs.status === "loading" || read.status === "loading") return <Loading />;
  if (jobs.status === "failed") return <ErrorBox error={jobs.error} />;
  if (read.status === "failed") return <ErrorBox error={read.error} />;
  const fetched = read.value.items;
  const oldestFetched = fetched[fetched.length - 1];
  // Older pages hang off the list as it stood when they were read. A re-read first page that
  // no longer reaches them (more Events arrived than it holds) would leave a gap: drop them.
  const below =
    older?.key === eventsKey && (!oldestFetched || older.events.some((event) => event.id === oldestFetched.id))
      ? older
      : undefined;
  const fresh = new Set(arrived.map((event) => event.id));
  const { events, left, total } = eventList(arrived, read.value, below);
  const callers = { ...below?.callers, ...read.value.callers };
  const readOlder = () => {
    const last = events[events.length - 1];
    if (!last) return;
    setReading(true);
    setReadError(undefined);
    call<EventListOutput>("event_list", { limit: RECENT, title_id: titleId, names, before: last.id })
      .then((page) =>
        setOlder({
          key: eventsKey,
          events: [...events, ...page.items],
          callers: { ...callers, ...page.callers },
          left: page.total - page.items.length,
        }),
      )
      .catch((error: unknown) => setReadError(toOperationError(error)))
      .finally(() => setReading(false));
  };
  // Offsets count running Jobs too; a Job that moved up meanwhile comes twice, so ids dedupe.
  const runningIds = new Set(jobs.value.running.map((job) => job.id));
  const jobsBelow = olderJobs?.key === jobsKey ? olderJobs : undefined;
  const endedIds = new Set<string>();
  const ended = [...jobs.value.ended, ...(jobsBelow?.jobs ?? [])].filter((job) => {
    if (runningIds.has(job.id) || endedIds.has(job.id)) return false;
    endedIds.add(job.id);
    return true;
  });
  // A Job started meanwhile shifts the offsets, so one ended Job may never be read: the
  // server's end of the list, not the counts, says when to stop.
  const jobsLeft = jobsBelow?.end ? 0 : Math.max(0, jobs.value.endedTotal - ended.length);
  const readOlderJobs = () => {
    const offset = jobsBelow?.offset ?? RECENT;
    setReadingJobs(true);
    setJobsError(undefined);
    call<JobListOutput>("job_list", { title_id: titleId, offset, limit: RECENT })
      .then((page) =>
        setOlderJobs({
          key: jobsKey,
          jobs: [...(jobsBelow?.jobs ?? []), ...page.items.filter((job) => job.state !== "running")],
          offset: offset + RECENT,
          end: page.next_offset === null || page.items.length === 0,
        }),
      )
      .catch((error: unknown) => setJobsError(toOperationError(error)))
      .finally(() => setReadingJobs(false));
  };
  const who = (by: string | null | undefined): ReactNode => {
    if (!by) return BOWERBIRD;
    const caller = callers[by];
    if (!caller) return by;
    return (
      <>
        <span title={by}>{caller.name}</span>
        {caller.removed && (
          <>
            {" "}
            <span className="pill pill-trouble">removed</span>
          </>
        )}
      </>
    );
  };
  const title = read.value.title;

  const kept = read.value.oldest_at && (
    <span className="muted">
      Kept since <When at={read.value.oldest_at} />
      <Help tip="activity.kept_since" about="Kept since" />
    </span>
  );
  const pick = (
    <select aria-label="Event" value={filter} onChange={(e) => redirect(addressOf(tab, titleId, e.target.value as Filter))}>
      <option value="">Every Event</option>
      {GROUPS.map(([group, label]) => (
        <optgroup key={group} label={label}>
          <option value={group}>All {label}</option>
          {inGroup(group).map(([name, event]) => (
            <option key={name} value={name}>
              {event.label}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
  const eventRows = (
    <>
      {events.length === 0 ? (
        filter || titleId ? (
          <NoMatches clear={() => redirect(addressOf(tab, undefined, ""))} />
        ) : (
          <Empty title="No Events" />
        )
      ) : (
        <table className="events stack">
          <tbody>
            {runsOf(collapse(events), runKey, RUN_MIN).map((run) =>
              run.length === 1 && run[0] ? (
                <EventRow key={run[0].id} event={run[0]} fresh={fresh} who={who} />
              ) : (
                <EventRun key={run[run.length - 1]?.id} run={run} fresh={fresh} who={who} />
              ),
            )}
          </tbody>
        </table>
      )}
      {readError && <ErrorBox error={readError} />}
    </>
  );
  const chips = <FilterChips chips={title ? [{ key: "title", label: title.name, remove: () => redirect(addressOf(tab, undefined, filter)) }] : []} />;
  const jobList = [...jobs.value.running, ...ended];
  const jobsAll = jobList.length === 0 ? <Empty title="No Jobs" /> : <Jobs jobs={jobList} />;
  const moreJobs = { count: ended.length, left: jobsLeft, loading: readingJobs, error: jobsError, more: readOlderJobs };
  const moreEvents = { count: events.length, left, loading: reading, error: readError, more: readOlder };
  const tabs: [string, string, number | undefined][] = [
    ["jobs", "Jobs", jobs.value.running.length + jobs.value.endedTotal],
    ["events", "Events", total],
    ...(titleId ? [] : ([
          ["tasks", "Tasks", tasks.status === "ready" ? tasks.value.total : undefined],
          ["feeds", "Feeds", undefined],
        ] as [string, string, number | undefined][])),
  ];
  return (
    <section>
      <PageHead
        title="Activity"
        actions={kept}
        tabs={
          <Segmented label="Show">
            {tabs.map(([id, label, count]) => (
              <Segment key={id} on={tab === id} count={count} onClick={() => redirect(addressOf(id, titleId, filter))}>
                {label}
              </Segment>
            ))}
          </Segmented>
        }
      />
      {chips}
      {tab === "jobs" && (
        <>
          {jobsAll}
          {jobsError && <ErrorBox error={jobsError} />}
          <MoreOnScroll list={moreJobs} />
        </>
      )}
      {tab === "events" && (
        <>
          <FilterBar>{pick}</FilterBar>
          {eventRows}
          <MoreOnScroll list={moreEvents} />
        </>
      )}
      {tab === "tasks" && <Tasks />}
      {tab === "feeds" && <Feeds />}
    </section>
  );
}

/** Events read past the first page, after the list as it stood when they were read. */
type Older = { key: string; events: LoggedEvent[]; callers: EventListOutput["callers"]; left: number };

/** Ended Jobs read past the first page; `offset` is where the next page starts, `end` that none is left. */
type OlderJobs = { key: string; jobs: JobSummary[]; offset: number; end: boolean };

type EventName = LoggedEvent["name"];

/** The Event filter's groups, by what a person looks for, in the filter's order. */
const GROUP_LABEL = {
  wants: "Wants",
  downloads: "Downloads",
  library: "Library",
  warnings: "Warnings",
  trackers: "Trackers",
  settings: "Settings",
} as const;

type EventGroup = keyof typeof GROUP_LABEL;

const GROUPS = Object.entries(GROUP_LABEL) as [EventGroup, string][];

type Described = { label: string; group: EventGroup };

/** Each Event name as the page words it, and its group: a new Event fails the typecheck until it has both. */
const EVENTS: Record<EventName, Described> = {
  want_added: { label: "Wanted", group: "wants" },
  want_matched: { label: "Matched", group: "wants" },
  want_rescoped: { label: "Want widened or narrowed", group: "wants" },
  want_changed: { label: "Want changed", group: "wants" },
  want_fulfilled: { label: `Want ${STATES.available.word}`, group: "wants" },
  want_canceled: { label: "Canceled", group: "wants" },
  title_changed: { label: "Updated", group: "library" },
  tag_added: { label: "Tagged", group: "library" },
  tag_removed: { label: "Untagged", group: "library" },
  title_removed: { label: "Removed", group: "library" },
  title_moved: { label: MOVED_LABEL, group: "library" },
  warning_raised: { label: "Warning raised", group: "warnings" },
  warning_answered: { label: "Warning answered", group: "warnings" },
  warning_closed: { label: "Warning closed", group: "warnings" },
  warning_dismissed: { label: "Warning dismissed", group: "warnings" },
  warning_restored: { label: "Warning restored", group: "warnings" },
  config_applied: { label: "Config saved", group: "settings" },
  release_chosen: { label: "Chose", group: "downloads" },
  release_shadowed: { label: SHADOWED_LABEL, group: "downloads" },
  release_grabbed: { label: "Sent", group: "downloads" },
  release_placed: { label: "Placed", group: "downloads" },
  release_refused: { label: "Refused", group: "downloads" },
  download_replaced: { label: "Replaced", group: "downloads" },
  part_needs_help: { label: "Needs help", group: "downloads" },
  refusal_cleared: { label: "Refusals cleared", group: "downloads" },
  part_available: { label: "In Library", group: "downloads" },
  library_scanned: { label: SCANNED_LABEL, group: "library" },
  library_adopted: { label: "File matched", group: "library" },
  library_ignored: { label: "Dismissed", group: "library" },
  library_unignored: { label: "Restored", group: "library" },
  file_kept: { label: "Kept", group: "library" },
  seasons_deleted: { label: "Season deleted", group: "library" },
  feed_gap: { label: "Releases missed", group: "trackers" },
  indexer_tested: { label: "Tested", group: "trackers" },
  sign_in_hold_cleared: { label: "Sign-in hold cleared", group: "trackers" },
  sink_failing: { label: "Connection failing", group: "settings" },
  history_pruned: { label: "Pruned history", group: "settings" },
  import_finished: { label: "Imported", group: "library" },
  shows_refreshed: { label: "Shows refreshed", group: "library" },
  schedule_ran: { label: "Schedule ran", group: "settings" },
  schedule_changed: { label: "Schedule set", group: "settings" },
  onboarding_skipped: { label: "Setup ended", group: "settings" },
  settings_saved: { label: "Settings saved", group: "settings" },
  secret_saved: { label: "Secret set", group: "settings" },
  secret_removed: { label: "Secret removed", group: "settings" },
  token_added: { label: "Token allowed", group: "settings" },
  token_revoked: { label: "Token revoked", group: "settings" },
  user_added: { label: "User added", group: "settings" },
  user_changed: { label: "User changed", group: "settings" },
  user_removed: { label: "User removed", group: "settings" },
};

/** A group's Event names, by their words. */
function inGroup(group: EventGroup): [EventName, Described][] {
  return (Object.entries(EVENTS) as [EventName, Described][])
    .filter(([, event]) => event.group === group)
    .sort(([, a], [, b]) => a.label.localeCompare(b.label));
}

type Filter = EventName | EventGroup | "";

/** The address's `event`: an Event name, a group, or "" for every Event. */
function filterOf(query: URLSearchParams): Filter {
  const value = query.get("event") ?? "";
  return Object.hasOwn(EVENTS, value) || Object.hasOwn(GROUP_LABEL, value) ? (value as Filter) : "";
}

/** The names `event_list` reads; none for every Event. */
function namesOf(filter: Filter): EventName[] {
  if (filter === "") return [];
  return Object.hasOwn(GROUP_LABEL, filter) ? inGroup(filter as EventGroup).map(([name]) => name) : [filter as EventName];
}

/** Activity on a tab, filtered to a Title and an Event name or group, either left out. */
function addressOf(tab: string, titleId: string | undefined, filter: Filter): string {
  const query = new URLSearchParams();
  if (tab !== "jobs") query.set("tab", tab);
  if (titleId) query.set("title", titleId);
  if (filter) query.set("event", filter);
  const search = query.toString();
  return search ? `/activity?${search}` : "/activity";
}

/** Where `event_list`'s `title_id` finds an Event's Title: `event_log::TITLE_ID` and tables.sql's `event_title` read the same paths. */
function titleIdOf(event: LoggedEvent): string | undefined {
  if ("title" in event) return event.title.id;
  if ("want" in event) return event.want.title.id;
  if ("warning" in event) return event.warning.title?.id;
  return undefined;
}

type Who = (by: string | null | undefined) => ReactNode;

function EventRow({ event, fresh, who }: { event: LoggedEvent; fresh: Set<string>; who: Who }) {
  return (
    <TableRow rowStyle={fresh.has(event.id) ? "arrived" : "plain"} opens>
      <td className="muted when">
        <When at={event.happened_at} />
      </td>
      <td>{describe(event, who)}</td>
    </TableRow>
  );
}

/** From this many in a row, Events of one kind by one Caller fold into one line. */
const RUN_MIN = 3;

/** Events that fold; a run reads with its name's label as the verb. */
const FOLDS = new Set<EventName>(["title_changed", "title_removed", "want_added", "want_matched", "want_canceled"]);

function foldTitle(event: LoggedEvent): Title | undefined {
  switch (event.name) {
    case "title_changed":
    case "title_removed":
    case "file_kept":
    case "seasons_deleted":
      return event.title;
    case "want_added":
    case "want_matched":
    case "want_canceled":
      return event.want.title;
    default:
      return undefined;
  }
}

function titleChange(event: LoggedEvent): { id: string; change: string }[] {
  return event.name === "title_changed" ? [{ id: event.title.id, change: event.change }] : [];
}

function runKey(event: LoggedEvent): string | undefined {
  return FOLDS.has(event.name) ? `${event.name} ${byOf(event) ?? ""}` : undefined;
}

/** "Updated 17 Titles" at the newest one's time, opening to each; one Title reads as its line and a count. */
function EventRun({ run, fresh, who }: { run: LoggedEvent[]; fresh: Set<string>; who: Who }) {
  const [open, setOpen] = useState(false);
  const [newest] = run;
  if (!newest) return null;
  const titles = new Set(run.map((event) => foldTitle(event)?.id));
  return (
    <>
      <TableRow rowStyle={run.some((event) => fresh.has(event.id)) ? "arrived" : "plain"} opens>
        <td className="muted when">
          <When at={newest.happened_at} />
        </td>
        <td>
          <button type="button" className="link fold" aria-expanded={open} onClick={() => setOpen(!open)}>
            <span className="caret" aria-hidden="true" />
            {/* One item beside the caret: loose words would each take its gap. */}
            <span>
              {titles.size === 1 ? (
                <>
                  {describe(newest, who)} · {countOf(run.length, "time")}
                </>
              ) : newest.name === "title_changed" ? (
                lead(byOf(newest), titleRunLabel(run.flatMap(titleChange)), who)
              ) : (
                <>
                  {lead(byOf(newest), EVENTS[newest.name].label, who)} {countOf(titles.size, "Title")}
                </>
              )}
            </span>
          </button>
        </td>
      </TableRow>
      {open && run.map((event) => <EventRow key={event.id} event={event} fresh={fresh} who={who} />)}
    </>
  );
}

/**
 * One line per completion: Place also writes `part_available` for each Part and, for the last
 * one, `want_fulfilled`. Those fold into their `release_placed` when it is in the list. The
 * Add dialog matches the Want it just added: a `want_matched` whose Want's next older Event is
 * its `want_added` by the same Caller folds into it; a later match keeps its line.
 */
function collapse(events: LoggedEvent[]): LoggedEvent[] {
  const placedParts = new Set<string>();
  const placedWants = new Set<string>();
  const folded = new Set<string>();
  const lastOfWant = new Map<string, LoggedEvent>();
  for (const event of [...events].reverse()) {
    if (event.name === "release_placed") {
      for (const part of event.parts) placedParts.add(part.id);
      if (event.want_id) placedWants.add(event.want_id);
    }
    const wantId = "want" in event ? event.want.id : "want_id" in event ? event.want_id : null;
    if (!wantId) continue;
    const before = lastOfWant.get(wantId);
    if (event.name === "want_matched" && event.by && before?.name === "want_added" && before.by === event.by) {
      folded.add(event.id);
    }
    lastOfWant.set(wantId, event);
  }
  return events.filter(
    (event) =>
      !folded.has(event.id) &&
      !(event.name === "part_available" && placedParts.has(event.part.id)) &&
      !(event.name === "want_fulfilled" && placedWants.has(event.want.id)),
  );
}

/** "chooses 14:05", "No room on Media path films: …", "No Tracker", "try 2": what a Job waits on or how it ended. */
function jobPhrase(job: JobSummary, tracker: (id: string) => string): string {
  if (job.state === "running") {
    const waits = noRoom(job);
    if (waits) return waits;
    const choosing = job.choose_at && (job.stage === "search" || job.stage === "decide");
    return choosing && job.choose_at ? `chooses ${momentLabel(job.choose_at, Date.now(), true)}` : "";
  }
  const last = job.last_step;
  if (job.state === "failed" && last) return dotJoined([canceledByLabel(job), endedReason(last, tracker)]);
  return takenOverLabel(job) || triesLabel(job);
}

/** One look for every Job: a row, its story under it once opened. */
const JOB_COLUMNS: Columns = { name: "jobs", widths: ["130px", "36%", null, "150px"] };

function Jobs({ jobs }: { jobs: JobSummary[] }) {
  return (
    <ColumnTable columns={JOB_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>State</th>
          <th>Title</th>
          <th>Release</th>
          <th className="num">When</th>
        </TableRow>
      </thead>
      <tbody>
        {jobs.map((job) => (
          <JobRow key={job.id} job={job} />
        ))}
      </tbody>
    </ColumnTable>
  );
}

function JobRow({ job }: { job: JobSummary }) {
  const [open, setOpen] = useState(false);
  useNow();
  const download = job.download && liveDownload(job.download);
  const phrase = jobPhrase(job, useNames().tracker);
  const release = jobReleaseName(job);
  const running = job.state === "running" && download && download.state !== "queued";
  const waits = job.state === "running" && unsent(job);
  return (
    <>
      <TableRow rowStyle="plain" opens>
        <td data-label="State">
          <StatePill state={jobWord(job, job.state === "running" ? download : undefined)} />
        </td>
        <td className="row-name">
          <div className="compare-title">
            <button type="button" className="link fold" aria-expanded={open} aria-label="Open" onClick={() => setOpen(!open)}>
              <span className="caret" aria-hidden="true" />
            </button>
            <span>
              <TitleName title={job.title} />
              {job.part_numbers.length > 0 && <span className="muted"> {episodesLabel(job.part_numbers)}</span>}
            </span>
          </div>
        </td>
        <td data-label="Release">
          <div className="cell-lines">
            {phrase && <span className="muted">{phrase}</span>}
            {release && <ReleaseName name={release} />}
          </div>
        </td>
        <td className="muted nowrap num" data-label="When">
          <When at={job.updated_at} />
        </td>
      </TableRow>
      {(open || running) && (
        <TableRow rowStyle="more">
          <td colSpan={4}>
            {(running || waits) && (
              <div className="job-download">
                {running && <DownloadBar download={download} />}
                <CancelDownload jobId={job.id} titleId={job.title.id} download={running ? download : undefined} />
              </div>
            )}
            {open && <Refusals job={job} />}
            {open && <Steps job={job} />}
          </td>
        </TableRow>
      )}
    </>
  );
}

function TitleName({ title }: { title: Title }) {
  return <Link to={`/titles/${title.id}`}>{nameAndYear(title.name, title.year)}</Link>;
}

function Steps({ job }: { job: JobSummary }) {
  const loaded = useLoad(
    `job_get:${job.id}:${job.updated_at}`,
    async () => {
      const { steps, held } = await call<JobGetOutput>("job_get", { job_id: job.id });
      // An open Job choosing: its Releases as the Want page lists them.
      if (job.state !== "running" || !job.choose_at || !job.want_id) return { steps, held };
      const { want } = await call<TitleReadOutput>("title_read", { want_id: job.want_id, seasons: [] }).catch(() => ({ want: null }));
      const found = want?.choosing.find((one) => one.job_id === job.id);
      return { steps, held, choosing: found && want ? { ...found, profileId: want.title.profile_id } : undefined };
    },
    false,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return <JobStory steps={loaded.value.steps} held={loaded.value.held} choosing={loaded.value.choosing} />;
}

/** Each Release the Job refused, and why; a forgotten one no longer refuses. */
function Refusals({ job }: { job: JobSummary }) {
  const refused = job.refusals.filter((refusal) => !refusal.forgotten);
  if (refused.length === 0) return null;
  return (
    <div className="table-scroll">
      <table className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Refused</th>
            <th>Why</th>
          </TableRow>
        </thead>
        <tbody>
          {refused.map((refusal, index) => (
            <TableRow rowStyle="plain" key={index}>
              <td data-label="Refused">
                <ReleaseName name={refusal.release_name} />
              </td>
              <td data-label="Why">{capitalized(reasonWords(refusal.reason))}</td>
            </TableRow>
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

/**
 * A re-scope by its Title's kind: a film is wanted again; a show counts the episodes its Want
 * gained and lost, or names its Scope when only new episodes or specials changed.
 */
function rescopedWords(want: Want, more: number, fewer: number): [string, string] {
  if (!isShow(want.title.kind)) return ["wanted", " again"];
  if (more + fewer === 0) return ["changed the episodes of", ` to ${scopeLabel(want.scope, want.title.kind)}`];
  if (more === 0) return [`removed ${countOf(fewer, "episode")} of`, " from its Want"];
  return [`added ${countOf(more, "episode")} of`, ` to its Want${fewer > 0 ? ` and removed ${fewer}` : ""}`];
}

/** Who caused the Event, as stored; `null` when Bowerbird did it itself. */
function byOf(event: LoggedEvent): string | null | undefined {
  return "by" in event ? event.by : undefined;
}

/** "root wanted", "Bowerbird chose": every line that does something says who did it. */
function lead(by: string | null | undefined, verb: string, who: Who): ReactNode {
  const lower = verb.charAt(0).toLowerCase() + verb.slice(1);
  return (
    <>
      {who(by)} {lower}
    </>
  );
}

function describe(event: LoggedEvent, who: Who) {
  switch (event.name) {
    case "want_added":
      return <>{lead(event.by, "Wanted", who)} <TitleName title={event.want.title} /></>;
    case "want_matched":
      return <>{lead(event.by, "Matched", who)} <TitleName title={event.want.title} /></>;
    case "want_rescoped": {
      const [verb, after] = rescopedWords(event.want, event.unskipped.length, event.skipped.length);
      return (
        <>
          {who(event.by)} {verb} <TitleName title={event.want.title} />
          {after}
        </>
      );
    }
    case "want_changed":
      return (
        <>
          {lead(event.by, "Changed the Want of", who)} <TitleName title={event.want.title} />: {event.change}
        </>
      );
    case "want_fulfilled":
      return <><TitleName title={event.want.title} /> {STATES.available.word}</>;
    case "want_canceled":
      return <>{who(event.by)} canceled <TitleName title={event.want.title} /></>;
    case "title_changed":
      if (event.change === "matched") return <>{lead(event.by, "Matched", who)} <TitleName title={event.title} /></>;
      return (
        <>
          {lead(event.by, "Updated", who)} <TitleName title={event.title} />: {event.change}
        </>
      );
    case "tag_added":
      return <>{who(event.by)} tagged <TitleName title={event.title} /> <b>{event.tag}</b></>;
    case "tag_removed":
      return <>{who(event.by)} untagged <TitleName title={event.title} /> <b>{event.tag}</b></>;
    case "title_removed":
      return (
        <>
          {who(event.by)} {event.rule ? "deleted" : "removed"} <TitleName title={event.title} />
          {event.rule ? `, rule ${event.rule}` : event.files_deleted ? ", files deleted" : ""}
        </>
      );
    case "seasons_deleted":
      return (
        <>
          {who(event.by)} deleted {event.seasons.length === 1 ? "season" : "seasons"} {event.seasons.join(", ")} of{" "}
          <TitleName title={event.title} />
        </>
      );
    case "title_moved":
      return (
        <>
          {who(event.by)} moved <TitleName title={event.title} /> from <b>{event.from}</b> to <b>{event.to}</b>
        </>
      );
    case "warning_raised":
      return <><WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} /></>;
    case "warning_answered": {
      const answer = warningAnswerLabel(event.warning.kind, event.answer);
      return (
        <>
          {who(event.by)} answered <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} /> “
          {answer}”
        </>
      );
    }
    case "warning_closed":
      return <><WarningSubject warning={event.warning} />{warningClosedWords(event.warning)}</>;
    case "warning_dismissed":
      return <>{who(event.by)} dismissed <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} /></>;
    case "warning_restored":
      return <>{who(event.by)} restored <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} /></>;
    case "release_chosen":
      return (
        <>
          {lead(event.by, "Chose", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.why && <> <ChosenReason why={event.why} /></>}
        </>
      );
    case "release_shadowed":
      return (
        <>
          {lead(null, SHADOWED_LABEL, who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.level_name && <> · {priorityWords(event.level_name)}</>}
        </>
      );
    case "release_grabbed":
      return (
        <>
          {lead(null, "Sent", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
        </>
      );
    case "release_placed":
      return (
        <>
          {lead(null, "Placed", who)} <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.replaced && event.replaced.length > 0 && (
            <>
              {" "}
              · replaced <Replaced files={event.replaced} />
            </>
          )}
        </>
      );
    case "release_refused":
      return (
        <>
          {lead(event.by, event.cause === "canceled" ? "Canceled" : "Refused", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}: {reasonWords(event.reason)}
        </>
      );
    case "download_replaced":
      return (
        <>
          {lead(null, "Replaced", who)} <ReleaseName name={event.release_name} className="inline" /> with <ReleaseName name={event.replacement} className="inline" /> for{" "}
          <TitleName title={event.title} />
          {partsOf(event.parts)}: {reasonWords(event.reason)}
        </>
      );
    case "part_needs_help":
      return (
        <>
          <TitleName title={event.title} />
          {partsOf([event.part])} needs help: {reasonWords(event.reason)}
        </>
      );
    case "refusal_cleared":
      // An older build logged it with none cleared when a Part only left needs help.
      return event.cleared > 0 ? (
        <>
          {who(event.by)} cleared {event.cleared} refused {event.cleared === 1 ? "Release" : "Releases"} of{" "}
          <TitleName title={event.title} />
          {partsOf([event.part])}
        </>
      ) : (
        <>
          {who(event.by)} asked to search <TitleName title={event.title} />
          {partsOf([event.part])} again
        </>
      );
    case "part_available":
      return (
        <>
          <TitleName title={event.title} /> {episodeCode(event.part.season, event.part.number)} {STATES.available.word}
        </>
      );
    case "library_scanned":
      return (
        <>
          {lead(event.by, SCANNED_LABEL, who)} <b>{event.media_path_id}</b>
          {scanWords(event) && `: ${scanWords(event)}`}
        </>
      );
    case "library_adopted":
      return (
        <>
          {who(event.by)} matched <code>{event.path}</code> in <b>{event.media_path_id}</b> to <TitleName title={event.title} />
        </>
      );
    case "library_ignored":
      return (
        <>
          {who(event.by)} dismissed <code>{event.path}</code> in <b>{event.media_path_id}</b>
        </>
      );
    case "file_kept":
      return (
        <>
          {who(event.by)} kept <code>{event.path}</code> for <TitleName title={event.title} />
          {event.files_deleted ? ", other deleted" : ", other dismissed"}
        </>
      );
    case "library_unignored":
      return (
        <>
          {who(event.by)} restored <code>{event.path}</code> in <b>{event.media_path_id}</b>
        </>
      );
    case "config_applied":
      return (
        <>
          {who(event.by)} <ConfigChanges changes={event.changes} />
        </>
      );
    case "feed_gap":
      return (
        <>
          <b>
            <TrackerName id={event.indexer_id} />
          </b>{" "}
          {FEED_GAP_LABEL}
        </>
      );
    case "indexer_tested":
      return (
        <>
          {who(event.by)} tested {event.unsaved && "an unsaved change to "}
          <b>
            <TrackerName id={event.indexer_id} />
          </b>{" "}
          with its Secrets, on {event.hosts.join(", ")}
        </>
      );
    case "sign_in_hold_cleared":
      return (
        <>
          {who(event.by)} cleared the sign-in hold on{" "}
          <b>
            <TrackerName id={event.indexer_id} />
          </b>
        </>
      );
    case "sink_failing":
      return (
        <>
          <b>
            <Link to="/settings/connections">{configItemWords(event.kind, event.sink_id)}</Link>
          </b>{" "}
          failing: {shownError(event.reason)}
        </>
      );
    case "history_pruned":
      return (
        <>
          {lead(null, "Pruned", who)} history: {countOf(event.events, "Event")}, {countOf(event.jobs, "Job")}
        </>
      );
    case "import_finished":
      return (
        <>
          {who(event.by)} imported:{" "}
          {[
            countOf(event.titles_added, "Title"),
            `${event.wants_added} wanted`,
            event.files_outside > 0 && "some files outside every Media path",
          ]
            .filter(Boolean)
            .join(", ")}
        </>
      );
    case "shows_refreshed": {
      const found = [
        event.added > 0 && "new episodes",
        event.redated > 0 && "new dates",
        event.failed.length > 0 && `failed: ${event.failed.map((show) => show.name).join(", ")}`,
      ].filter(Boolean);
      return (
        <>
          {who(event.by)} refreshed {event.refreshed > 0 ? countOf(event.refreshed, "show") : "shows"}
          {found.length > 0 && `: ${found.join(", ")}`}
        </>
      );
    }
    case "schedule_ran":
      return (
        <>
          {who(event.by)} ran <code>{event.schedule}</code>
          {event.cause && <> · {RUN_CAUSE_LABEL[event.cause]}</>}: {event.failed ? "failed, " : ""}
          {event.failed ? shownError(failedRunWords(event.outcome)) : event.outcome}
        </>
      );
    case "schedule_changed":
      return (
        <>
          {who(event.by)} set <code>{event.schedule}</code> {event.enabled ? whenLabel(event.when) : "off"}
        </>
      );
    case "onboarding_skipped":
      return <>{who(event.by)} ended setup</>;
    case "settings_saved":
      return (
        <>
          {who(event.by)} saved <ChangedValues keys={event.keys} values={event.values} />
        </>
      );
    case "secret_saved":
      return (
        <>
          {who(event.by)} set Secret <code>{event.secret}</code>
        </>
      );
    case "secret_removed":
      return (
        <>
          {who(event.by)} removed Secret <code>{event.secret}</code>
        </>
      );
    case "token_added":
      return (
        <>
          {who(event.by)} allowed Token <b>{event.token}</b>
        </>
      );
    case "token_revoked":
      return (
        <>
          {who(event.by)} revoked Token <b>{event.token}</b>
        </>
      );
    case "user_removed":
      return (
        <>
          {who(event.by)} removed User <b>{event.user_name}</b>
        </>
      );
    case "user_added":
      if (event.by === event.user_id) {
        return (
          <>
            OIDC added User <b>{event.user_name ?? event.user}</b>
          </>
        );
      }
      return (
        <>
          {who(event.by)} added User <b>{event.user_name ?? event.user}</b>
        </>
      );
    case "user_changed": {
      const what = [event.password && "password", event.display_name !== null && "name"].filter(Boolean).join(" and ");
      // Named as when written: `who` gives today's name and a removed mark, which garble a rename of oneself.
      const name = event.user_name ?? event.user;
      const self = event.by === event.user_id;
      return (
        <>
          {self ? <span title={event.by}>{name}</span> : who(event.by)} changed{" "}
          {self ? "their" : <>User <b>{name}</b>'s</>} {what}
          {event.display_name !== null && (
            <>
              {" "}
              to <b>{event.display_name}</b>
            </>
          )}
        </>
      );
    }
    default: {
      // A new Event fails the typecheck here until it gets words.
      const unknown: never = event;
      return <code>{(unknown as { name: string }).name}</code>;
    }
  }
}

/** "added Tracker Juniper Bay · changed Tracker Juniper Bay: `film_points` 100 → 200". */
function ConfigChanges({ changes }: { changes: ConfigChange[] }) {
  const names = useNames();
  const tidyRules = useTidyRules();
  const nameOf = ({ kind, id }: ConfigChange) => (kind === TIDY_RULE && tidyRules.status === "ready" && rulesOf(tidyRules.value).find((one) => one.id === id)?.rule.name) || names.item(kind, id);
  return changes.map((change, index) => {
    const added = hostsAdded(change);
    return (
      <span key={`${change.kind} ${change.id}`}>
        {index > 0 && " · "}
        {CONFIG_ACTION_LABEL[change.action]} {configItemWords(change.kind, change.id, nameOf(change))}
        {change.changed && change.changed.length > 0 && (
          <>
            : <ChangedValues keys={change.changed} values={change.values} />
          </>
        )}
        {added.length > 0 && (
          <>
            {" · "}
            {HOSTS_ADDED_LABEL}{" "}
            {added.map((host, at) => (
              <span key={host}>
                {at > 0 && ", "}
                <code>{host}</code>
              </span>
            ))}
          </>
        )}
      </span>
    );
  });
}

/** An Adapter's hosts a save added: where its Trackers may now send their keys. */
function hostsAdded(change: ConfigChange): string[] {
  if (change.kind !== "adapter") return [];
  const hosts = (value: unknown) => (Array.isArray(value) ? value.filter((host) => typeof host === "string") : []);
  if (change.action === "create") return hosts((change.item as { hosts?: unknown } | null)?.hosts);
  const value = change.values.find((value) => value.key === "hosts");
  if (!value) return [];
  const before = hosts(value.from);
  return hosts(value.to).filter((host) => !before.includes(host));
}

/**
 * Each changed key, whole, with its value before and after: "`engine.languages` english → english, german".
 * A Secret, or a group, reads by key alone. An Event logged by an older build holds no values, so its keys read alone.
 */
function ChangedValues(props: { keys: string[]; values: ChangedValue[] | undefined }) {
  const told: Partial<ChangedValue>[] = props.values?.length ? props.values : props.keys.map((key) => ({ key }));
  return told.map((value, index) => {
    const shown = !value.secret && "from" in value;
    const from = shown ? changedValueWords(value.from) : undefined;
    const to = shown ? changedValueWords(value.to) : undefined;
    return (
      <span key={index}>
        {index > 0 && ", "}
        <code>{value.key}</code>
        {from !== undefined && to !== undefined && ` ${from} → ${to}`}
      </span>
    );
  });
}

/** Each followed Feed: its last poll and whether it may have missed Releases. */
function Feeds() {
  const loaded = useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "feed") ||
      (change.kind === "event" && ["feed_gap", "config_applied"].includes(change.event.name)),
  );
  const trackers = useTrackerList();
  if (loaded.status === "loading" || trackers.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (trackers.status === "failed") return <ErrorBox error={trackers.error} />;
  const feeds = loaded.value.feeds.filter((feed) => feed.has_feed);
  if (feeds.length === 0) return <Empty title="No Feeds" />;
  return (
    <ColumnTable columns={FEED_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Tracker</th>
          <th>Last read</th>
        </TableRow>
      </thead>
      <tbody>
        {feeds.map((feed) => (
          <TableRow rowStyle="plain" key={feed.indexer_id}>
            <td>
              <b>
                <TrackerName id={feed.indexer_id} />
              </b>
            </td>
            <td className="muted" data-label="Last read">
              <div className="cell-lines">
                <span>
                  {feed.error && <span className="pill pill-trouble">{feedTroubleWord(trackers.value.trackers.find((one) => one.id === feed.indexer_id), feed)}</span>}{" "}
                  {feed.polled_at && feed.error ? (
                    <span>
                      Tried <When at={feed.polled_at} />
                    </span>
                  ) : feed.quota_resets_at ? (
                    <QuotaSpent resetsAt={feed.quota_resets_at} />
                  ) : feed.waits_until ? (
                    <Waiting until={feed.waits_until} />
                  ) : (
                    feed.polled_at && (
                      <Joined
                        parts={[
                          <When at={feed.polled_at} />,
                          countOf(feed.seen, "new Release"),
                          `${feed.matched} wanted`,
                        ]}
                      />
                    )
                  )}
                </span>
                {feed.gap_open && (
                  <span className="cell-note">
                    {capitalized(FEED_GAP_LABEL)}
                  </span>
                )}
                {feed.error && <span className="cell-note">{shownError(feed.error)}</span>}
                {feed.failing && feed.failing !== feed.error && <span className="cell-note">{shownError(feed.failing)}</span>}
              </div>
            </td>
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** The name, then its state with any gap or failure under it, taking the rest. */
const FEED_COLUMNS: Columns = { name: "feeds", widths: ["12rem", null] };
