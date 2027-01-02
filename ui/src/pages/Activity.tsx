import { Fragment, type ReactNode, useEffect, useState } from "react";
import { MAX_PAGE, call } from "../api";
import { freeText, readToday, shownError } from "../free-text";
import { PageHead } from "../page-head";
import { Segment, Segmented } from "../segmented";
import { When, DownloadBar, Empty, ErrorBox, type FailedRead, Joined, Loading, NoMatches, toOperationError, useLoad, ReleaseName, StatePill, Waiting } from "../common";
import { liveDownload, named, onChange, useNow } from "../live";
import { unsent } from "../live-downloads";
import { Link, redirect, useLocation } from "../router";
import { STATES } from "../states";
import { type DiffBlock, fieldDiff, valueLines, valuesDiff } from "../diff";
import { Diff } from "../diff-view";
import type {
  ConfigChange,
  EventListOutput,
  Feed,
  FeedListOutput,
  HeldBack,
  JobListOutput,
  JobSummary,
  LoggedEvent,
  Part,
  Title,
  TitleReadOutput,
  TokenScope,
  Want,
  WarningDetail,
} from "../types";
import { CancelDownload } from "../cancel-download";
import { ChosenReason } from "../chosen-why";
import { FilterBar, FilterChips, type MoreList, MoreOnScroll, retrying } from "../paged-list";
import { eventList } from "../event-list";
import { wholeJob } from "../job-steps";
import { JobStory } from "../job-story";
import { runsOf } from "../runs";
import { TrackerName, useNames, useTrackerList } from "../tracker-names";
import { ColumnTable, type Columns, WHEN_WIDTH } from "../columns";
import { TableRow } from "../table-row";
import { openTasks, Tasks, useTaskRun } from "../task-bar";
import { useItemName } from "./Automations";
import { Cleanup, useCleanupWaiting } from "./Cleanup";
import { Replaced } from "./TitleHistory";
import { WARNINGS_PATH, WarningPill, WarningSubject } from "./Warnings";
import {
  BOWERBIRD,
  unnamedCaller,
  CONFIG_ACTION_LABEL,
  HOSTS_ADDED_LABEL,
  FEED_GAP_LABEL,
  failedRunWords,
  feedTroubleWord,
  warningClosedWords,
  canceledByLabel,
  configItemWords,
  capitalized,
  cleanedUpWhy,
  cleanupLeft,
  filesNotDeleted,
  lowerFirst,
  countOf,
  dotJoined,
  endedReason,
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
  seasonLabel,
  scanWords,
  momentLabel,
  takenOverLabel,
  titleRunLabel,
  triesLabel,
  warningAnswerLabel,
  whenLabel,
  reasonWords,
  SHADOWED_LABEL,
  sizeLabel,
  priorityWords,
  NOT_YET,
} from "../words";

const RECENT = 40;

export function Activity() {
  const { query } = useLocation();
  const titleId = query.get("title") ?? undefined;
  const tab = query.get("tab") ?? "jobs";
  const filter = filterOf(query, tab);
  const tasks = useTaskRun();
  const cleanupWaiting = useCleanupWaiting();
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
  const list = useEvents(namesOf(EVENT_GROUPS, tab === "events" ? filter : ""), titleId);
  const system = useEvents(namesOf(SYSTEM_GROUPS, tab === "system" ? filter : ""));
  const title = useLoad(`activity:title:${titleId ?? ""}`, async () => titleId && (await call<TitleReadOutput>("title_read", { title_id: titleId })).title, false);
  const [olderJobs, setOlderJobs] = useState<OlderJobs>();
  const [readingJobs, setReadingJobs] = useState(false);
  const [jobsError, setJobsError] = useState<MoreList["error"]>();
  if (jobs.status === "loading" || list.status === "loading" || system.status === "loading" || title.status === "loading") return <Loading />;
  for (const read of [jobs, list, system, title]) if (read.status === "failed") return <ErrorBox error={read.error} />;
  if (jobs.status === "failed" || list.status === "failed" || system.status === "failed" || title.status === "failed") return null;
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
    setJobsError(retrying);
    call<JobListOutput>("job_list", { title_id: titleId, offset, limit: RECENT })
      .then((page) => {
        setJobsError(undefined);
        setOlderJobs({
          key: jobsKey,
          jobs: [...(jobsBelow?.jobs ?? []), ...page.items.filter((job) => job.state !== "running")],
          offset: offset + RECENT,
          end: page.next_offset === null || page.items.length === 0,
        });
      })
      .catch((error: unknown) => setJobsError(toOperationError(error)))
      .finally(() => setReadingJobs(false));
  };
  const ofTitle = title.value || undefined;
  const clear = () => redirect(addressOf(tab, undefined, ""));
  const chips = <FilterChips chips={ofTitle ? [{ key: "title", label: ofTitle.name, remove: () => redirect(addressOf(tab, undefined, filter)) }] : []} />;
  const jobList = [...jobs.value.running, ...ended];
  const jobsAll = jobList.length === 0 ? <Empty title="No jobs" /> : <Jobs jobs={jobList} />;
  const moreJobs = { count: ended.length, left: jobsLeft, loading: readingJobs, error: jobsError, more: readOlderJobs };
  const tabs: [string, string, number | undefined][] = [
    ["jobs", "Jobs", jobs.value.running.length + jobs.value.endedTotal],
    ["events", "Events", list.total],
    ...(titleId ? [] : ([
          ["tasks", "Tasks", tasks.status === "ready" ? openTasks(tasks.value) || undefined : undefined],
          ["feeds", "Feeds", undefined],
          ["cleanup", "Cleanup", cleanupWaiting || undefined],
          ["system", "System", system.total],
        ] as [string, string, number | undefined][])),
  ];
  return (
    <section>
      <PageHead
        title="Activity"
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
          <MoreOnScroll list={moreJobs} />
        </>
      )}
      {tab === "events" && (
        <>
          <FilterBar>
            <EventPick groups={EVENT_GROUPS} filter={filter} onPick={(event) => redirect(addressOf(tab, titleId, event))} />
          </FilterBar>
          <Events list={list} clear={filter || titleId ? clear : undefined} />
        </>
      )}
      {tab === "tasks" && <Tasks />}
      {tab === "feeds" && <Feeds />}
      {tab === "cleanup" && <Cleanup />}
      {tab === "system" && (
        <>
          <FilterBar>
            <EventPick groups={SYSTEM_GROUPS} filter={filter} onPick={(event) => redirect(addressOf(tab, undefined, event))} />
          </FilterBar>
          <Events list={system} clear={filter ? clear : undefined} />
        </>
      )}
    </section>
  );
}

type EventsShown = { events: LoggedEvent[]; total: number; fresh: Set<string>; who: Who; scroll: MoreList };

/** The Events of `names`, of one Title or of all, newest first and live. */
function useEvents(names: EventName[], titleId?: string): { status: "loading" } | { status: "failed"; error: FailedRead } | ({ status: "ready" } & EventsShown) {
  // The stream's Events are prepended as they come; the list is re-read only to name a new `by`.
  const key = `activity:events:${titleId ?? ""}:${names.join()}`;
  const read = useLoad(
    key,
    () => call<EventListOutput>("event_list", { limit: RECENT, title_id: titleId, names }),
    (change, { callers }) => {
      if (change.kind !== "event" || !names.includes(change.event.name)) return false;
      const by = byOf(change.event);
      return !!by && !(by in callers);
    },
  );
  const [arrived, setArrived] = useState<LoggedEvent[]>([]);
  useEffect(() => {
    setArrived([]);
    return onChange((change) => {
      if (change.kind !== "event" || (titleId && titleIdOf(change.event) !== titleId)) return;
      if (!names.includes(change.event.name)) return;
      setArrived((before) => [change.event, ...before]);
    });
  }, [key]);
  const [older, setOlder] = useState<Older>();
  const [reading, setReading] = useState(false);
  const [readError, setReadError] = useState<MoreList["error"]>();
  if (read.status !== "ready") return read;
  const fetched = read.value.items;
  const oldestFetched = fetched[fetched.length - 1];
  // Older pages hang off the list as it stood when they were read. A re-read first page that
  // no longer reaches them (more Events arrived than it holds) would leave a gap: drop them.
  const below =
    older?.key === key && (!oldestFetched || older.events.some((event) => event.id === oldestFetched.id))
      ? older
      : undefined;
  const { events, left, total } = eventList(arrived, read.value, below);
  const callers = { ...below?.callers, ...read.value.callers };
  const readOlder = () => {
    const last = events[events.length - 1];
    if (!last) return;
    setReading(true);
    setReadError(retrying);
    call<EventListOutput>("event_list", { limit: RECENT, title_id: titleId, names, before: last.id })
      .then((page) => {
        setReadError(undefined);
        setOlder({
          key,
          events: [...events, ...page.items],
          callers: { ...callers, ...page.callers },
          left: page.total - page.items.length,
        });
      })
      .catch((error: unknown) => setReadError(toOperationError(error)))
      .finally(() => setReading(false));
  };
  const who = (by: string | null | undefined): ReactNode => {
    if (!by) return BOWERBIRD;
    const caller = callers[by];
    if (!caller) return unnamedCaller(by);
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
  return {
    status: "ready",
    events,
    total,
    fresh: new Set(arrived.map((event) => event.id)),
    who,
    scroll: { count: events.length, left, loading: reading, error: readError, more: readOlder },
  };
}

/** The Event filter of a tab: its groups, each with its Events. */
function EventPick({ groups, filter, onPick }: { groups: EventGroup[]; filter: Filter; onPick: (filter: Filter) => void }) {
  const named = (group: EventGroup) =>
    inGroup(group).map(([name, event]) => (
      <option key={name} value={name}>
        {event.label}
      </option>
    ));
  return (
    <select aria-label="Event" value={filter} onChange={(e) => onPick(e.target.value as Filter)}>
      <option value="">{groups.length === 1 ? GROUP_WORDS[groups[0]].every : "Every event"}</option>
      {groups.map((group) =>
        groups.length === 1 ? (
          named(group)
        ) : (
          <optgroup key={group} label={GROUP_WORDS[group].label}>
            <option value={group}>{GROUP_WORDS[group].every}</option>
            {named(group)}
          </optgroup>
        ),
      )}
    </select>
  );
}

/** `clear` takes off what narrows the list, when something does. */
function Events({ list: { events, fresh, who, scroll }, clear }: { list: EventsShown; clear?: () => void }) {
  return (
    <>
      {events.length === 0 ? (
        clear ? (
          <NoMatches clear={clear} />
        ) : (
          <Empty title="No events" />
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
      <MoreOnScroll list={scroll} />
    </>
  );
}

/** Events read past the first page, after the list as it stood when they were read. */
type Older = { key: string; events: LoggedEvent[]; callers: EventListOutput["callers"]; left: number };

/** Ended Jobs read past the first page; `offset` is where the next page starts, `end` that none is left. */
type OlderJobs = { key: string; jobs: JobSummary[]; offset: number; end: boolean };

type EventName = LoggedEvent["name"];

/** The Event filter's groups, by what a person looks for, in the filter's order. */
const GROUP_WORDS = {
  wants: { label: "Wants", every: "Every want event" },
  downloads: { label: "Downloads", every: "Every download event" },
  library: { label: "Library", every: "Every library event" },
  warnings: { label: "Warnings", every: "Every warning event" },
  trackers: { label: "Trackers", every: "Every tracker event" },
  system: { label: "System", every: "Every system event" },
} as const;

type EventGroup = keyof typeof GROUP_WORDS;

/** The System tab's Events, and the Events tab's: every other. */
const SYSTEM_GROUPS: EventGroup[] = ["system"];
const EVENT_GROUPS = (Object.keys(GROUP_WORDS) as EventGroup[]).filter((group) => !SYSTEM_GROUPS.includes(group));

type Described = { label: string; group: EventGroup };

/** Each Event name as the page words it, and its group: a new Event fails the typecheck until it has both. */
const EVENTS: Record<EventName, Described> = {
  "title.requested": { label: "Wanted", group: "wants" },
  "title.identified": { label: "Matched", group: "wants" },
  "title.scope_updated": { label: "Want widened or narrowed", group: "wants" },
  "title.reopened": { label: "Wanted again", group: "wants" },
  "title.completed": { label: `Want ${STATES.available.word.toLowerCase()}`, group: "wants" },
  "title.request_canceled": { label: "Canceled", group: "wants" },
  "title.profile_updated": { label: "Profile changed", group: "library" },
  "title.tags_updated": { label: "Tags changed", group: "library" },
  "title.metadata_refreshed": { label: "Metadata refreshed", group: "library" },
  "title.match_updated": { label: "Match changed", group: "library" },
  "title.media_path_updated": { label: "Media path changed", group: "library" },
  "title.locked": { label: "Locked", group: "library" },
  "title.unlocked": { label: "Unlocked", group: "library" },
  "title.removed": { label: "Removed", group: "library" },
  "title.moved": { label: MOVED_LABEL, group: "library" },
  "warning.raised": { label: "Warning raised", group: "warnings" },
  "warning.answered": { label: "Warning answered", group: "warnings" },
  "warning.closed": { label: "Warning closed", group: "warnings" },
  "warning.dismissed": { label: "Warning dismissed", group: "warnings" },
  "warning.restored": { label: "Warning restored", group: "warnings" },
  "title.matched": { label: "Chose", group: "downloads" },
  "title.shadow_matched": { label: SHADOWED_LABEL, group: "downloads" },
  "title.download_started": { label: "Sent", group: "downloads" },
  "title.placed": { label: "Placed", group: "downloads" },
  "title.refused": { label: "Refused", group: "downloads" },
  "title.download_replaced": { label: "Replaced", group: "downloads" },
  "title.refusal_cleared": { label: "Refusals cleared", group: "downloads" },
  "media_path.scanned": { label: SCANNED_LABEL, group: "library" },
  "title.file_matched": { label: "File matched", group: "library" },
  "library.ignored": { label: "Dismissed", group: "library" },
  "library.unignored": { label: "Restored", group: "library" },
  "title.deduplicated": { label: "Kept", group: "library" },
  "season.deleted": { label: "Season deleted", group: "library" },
  "title.cleanup_marked": { label: "Marked for cleanup", group: "library" },
  "season.cleanup_marked": { label: "Season marked for cleanup", group: "library" },
  "title.cleanup_approved": { label: "Approved for cleanup", group: "library" },
  "season.cleanup_approved": { label: "Season approved for cleanup", group: "library" },
  "title.cleaned_up": { label: "Cleaned up", group: "library" },
  "season.cleaned_up": { label: "Season cleaned up", group: "library" },
  "title.kept": { label: "Kept from cleanup", group: "library" },
  "season.kept": { label: "Season kept from cleanup", group: "library" },
  "tracker.auth_hold_cleared": { label: "Sign-in hold cleared", group: "trackers" },
  "sink.failed": { label: "Connection failing", group: "system" },
  "history.pruned": { label: "Pruned history", group: "system" },
  "import.finished": { label: "Imported", group: "library" },
  "schedule.ran": { label: "Schedule ran", group: "system" },
  "schedule.changed": { label: "Schedule set", group: "system" },
  "onboarding.skipped": { label: "Setup ended", group: "system" },
  "config.updated": { label: "Config changed", group: "system" },
  "secret.saved": { label: "Secret set", group: "system" },
  "secret.removed": { label: "Secret removed", group: "system" },
  "token.added": { label: "Token added", group: "system" },
  "token.changed": { label: "Token changed", group: "system" },
  "token.refused": { label: "Token refused", group: "system" },
  "token.removed": { label: "Token revoked", group: "system" },
  "user.added": { label: "User added", group: "system" },
  "user.changed": { label: "User changed", group: "system" },
  "user.removed": { label: "User removed", group: "system" },
};

/** A group's Event names, by their words. */
function inGroup(group: EventGroup): [EventName, Described][] {
  return (Object.entries(EVENTS) as [EventName, Described][])
    .filter(([, event]) => event.group === group)
    .sort(([, a], [, b]) => a.label.localeCompare(b.label));
}

type Filter = EventName | EventGroup | "";

/** The address's `event` on `tab`: an Event name or a group of that tab, or "" for every Event. */
function filterOf(query: URLSearchParams, tab: string): Filter {
  const value = query.get("event") ?? "";
  const groups = tab === "system" ? SYSTEM_GROUPS : EVENT_GROUPS;
  const known = Object.hasOwn(EVENTS, value) ? groups.includes(EVENTS[value as EventName].group) : groups.includes(value as EventGroup);
  return known ? (value as Filter) : "";
}

/** The names `event_list` reads: those of `groups` that `filter` takes. */
function namesOf(groups: EventGroup[], filter: Filter): EventName[] {
  if (Object.hasOwn(EVENTS, filter)) return [filter as EventName];
  return (filter ? [filter as EventGroup] : groups).flatMap(inGroup).map(([name]) => name);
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

type ConfigUpdated = Extract<LoggedEvent, { name: "config.updated" }>;
type RefusedCall = Extract<LoggedEvent, { name: "token.refused" }>;

type Who = (by: string | null | undefined) => ReactNode;

function EventRow({ event, fresh, who }: { event: LoggedEvent; fresh: Set<string>; who: Who }) {
  return (
    <TableRow rowStyle={fresh.has(event.id) ? "arrived" : "plain"} opens>
      <td className="muted when">
        <When at={event.happened_at} />
      </td>
      <td>
        {describe(event, who)}
        {event.name === "config.updated" && <ConfigDiff event={event} />}
        {event.name === "schedule.changed" && <Diff blocks={valuesDiff([], event.values)} />}
      </td>
    </TableRow>
  );
}

/** From this many in a row, Events of one kind by one Caller fold into one line. */
const RUN_MIN = 3;

/** Events that fold, each with a run's verb. */
const FOLDS: Partial<Record<EventName, string>> = {
  "title.profile_updated": "Updated",
  "title.tags_updated": "Updated",
  "title.metadata_refreshed": "Updated",
  "title.match_updated": "Updated",
  "title.media_path_updated": "Updated",
  "title.locked": "Locked",
  "title.unlocked": "Unlocked",
  "title.reopened": "Wanted",
  "title.removed": "Removed",
  "title.requested": "Wanted",
  "title.identified": "Matched",
  "title.request_canceled": "Canceled",
  "title.cleanup_marked": "marked",
  "season.cleanup_marked": "marked",
  "title.cleanup_approved": "approved",
  "season.cleanup_approved": "approved",
  "token.refused": "was refused",
};

function titleChange(event: LoggedEvent): { id: string; change: string }[] {
  return event.name === "title.match_updated" ? [{ id: event.title.id, change: readToday(event.change) }] : [];
}

function runKey(event: LoggedEvent): string | undefined {
  return FOLDS[event.name] ? `${event.name} ${automationOf(event) ?? byOf(event) ?? ""}` : undefined;
}

/** "Updated 17 Titles" at the newest one's time, opening to each; one Title reads as its line and a count. */
function EventRun({ run, fresh, who }: { run: LoggedEvent[]; fresh: Set<string>; who: Who }) {
  const [open, setOpen] = useState(false);
  const [newest] = run;
  if (!newest) return null;
  const titles = new Set(run.map((event) => titleIdOf(event)));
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
              {/\.cleanup_/.test(newest.name) ? (
                <CleanupRun newest={newest} titles={titles.size} who={who} />
              ) : newest.name === "token.refused" ? (
                <RefusedRun newest={newest} run={run} who={who} />
              ) : titles.size === 1 ? (
                <>
                  {describe(newest, who)} · {countOf(run.length, "time")}
                </>
              ) : newest.name === "title.match_updated" ? (
                lead(byOf(newest), titleRunLabel(run.flatMap(titleChange)), who)
              ) : (
                <>
                  {lead(byOf(newest), FOLDS[newest.name] ?? EVENTS[newest.name].label, doerOf(newest, who))} {countOf(titles.size, "title")}
                  {newest.name === "title.reopened" && " again"}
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
 * One line per completion: Place also writes `title.completed` for the last Part, which folds
 * into its `title.placed` when that is in the list. The Add dialog matches the Want it just
 * added: a `title.identified` whose Title's next older Event is its `title.requested` by the same Caller folds into it; a later match keeps its line.
 */
function collapse(events: LoggedEvent[]): LoggedEvent[] {
  const placedWants = new Set<string>();
  const folded = new Set<string>();
  const lastOfTitle = new Map<string, LoggedEvent>();
  for (const event of [...events].reverse()) {
    if (event.name === "title.placed" && event.want_id) placedWants.add(event.want_id);
    const titleId = titleIdOf(event);
    if (!titleId) continue;
    const before = lastOfTitle.get(titleId);
    if (event.name === "title.identified" && event.by && before?.name === "title.requested" && before.by === event.by) {
      folded.add(event.id);
    }
    lastOfTitle.set(titleId, event);
  }
  return events.filter((event) => !folded.has(event.id) && !(event.name === "title.completed" && placedWants.has(event.want.id)));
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
const JOB_COLUMNS: Columns = { name: "jobs", widths: ["130px", "34%", null, WHEN_WIDTH] };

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
      const { steps, held } = await wholeJob(job.id);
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
              <td data-label="Why">{capitalized(reasonWords(readToday(refusal.reason)))}</td>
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
  if (more === 0) return [`stopped wanting ${countOf(fewer, "episode")} of`, ""];
  return [`wanted ${countOf(more, "more episode")} of`, fewer > 0 ? ` and stopped wanting ${fewer}` : ""];
}

/** Who caused the Event, as stored; `null` when Bowerbird did it itself. */
function byOf(event: LoggedEvent): string | null | undefined {
  return "by" in event ? event.by : undefined;
}

/** The name of the Automation that did it, or of several. */
const automationOf = (event: LoggedEvent): string | null | undefined => ("automation" in event ? event.automation : undefined);

/** `who`, but an Automation by its name. */
function doerOf(event: LoggedEvent, who: Who): Who {
  const automation = automationOf(event);
  return automation ? () => <b>{automation}</b> : who;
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

function describe(event: LoggedEvent, caller: Who) {
  const who = doerOf(event, caller);
  switch (event.name) {
    case "title.requested":
      return <>{lead(event.by, "Wanted", who)} <TitleName title={event.want.title} /></>;
    case "title.identified":
      return <>{lead(event.by, "Matched", who)} <TitleName title={event.want.title} /></>;
    case "title.scope_updated": {
      const [verb, after] = rescopedWords(event.want, event.unskipped.length, event.skipped.length);
      return (
        <>
          {who(event.by)} {verb} <TitleName title={event.want.title} />
          {after}
        </>
      );
    }
    case "title.completed":
      return <><TitleName title={event.want.title} /> {STATES.available.word.toLowerCase()}</>;
    case "title.request_canceled":
      return <>{who(event.by)} canceled <TitleName title={event.want.title} /></>;
    case "title.reopened":
      return (
        <>
          {lead(event.by, "Wanted", who)} <TitleName title={event.title} /> again
          {readToday(event.change) === "back in the library" && <>: {event.change}</>}
        </>
      );
    case "title.locked":
      return <>{lead(event.by, "Locked", who)} <TitleName title={event.title} /></>;
    case "title.unlocked":
      return (
        <>
          {lead(event.by, "Unlocked", who)} <TitleName title={event.title} />
          {event.change && <>: {event.change}</>}
        </>
      );
    case "title.profile_updated":
    case "title.tags_updated":
    case "title.metadata_refreshed":
    case "title.match_updated":
    case "title.media_path_updated":
      if (readToday(event.change) === "matched") return <>{lead(event.by, "Matched", who)} <TitleName title={event.title} /></>;
      return (
        <>
          {lead(event.by, "Updated", who)} <TitleName title={event.title} />: {event.change}
        </>
      );
    case "title.removed":
      return (
        <>
          {who(event.by)} removed <TitleName title={event.title} />
          {event.files.length > 0 && event.kept.length === 0 ? ", files deleted" : ""}
          {event.kept.length > 0 && `, ${filesNotDeleted(event)}`}
        </>
      );
    case "season.deleted":
      return (
        <>
          {who(event.by)} {event.files.length === 0 && event.kept.length > 0 ? "tried to delete" : "deleted"} {event.seasons.length === 1 ? "season" : "seasons"} {event.seasons.join(", ")} of{" "}
          <TitleName title={event.title} />
          {event.kept.length > 0 && `, ${filesNotDeleted(event)}`}
        </>
      );
    case "title.cleanup_marked":
    case "season.cleanup_marked":
      return (
        <>
          {who(event.by)} marked <CleanupOf event={event} /> for cleanup
        </>
      );
    case "title.cleanup_approved":
    case "season.cleanup_approved":
      return <>{lead(event.by, "Approved", who)} <CleanupOf event={event} /> for cleanup</>;
    case "title.cleaned_up":
    case "season.cleaned_up":
      return (
        <>
          {event.files.length > 0 ? (
            <>
              {lead(null, "Cleaned up", who)} <CleanupOf event={event} />, {sizeLabel(event.bytes)}: {lowerFirst(cleanedUpWhy(event))}
            </>
          ) : (
            <>
              {lead(null, "Tried to clean up", who)} <CleanupOf event={event} />, {cleanupLeft(event)}
            </>
          )}
        </>
      );
    case "title.kept":
    case "season.kept":
      return <>{lead(event.by, "Kept", who)} <CleanupOf event={event} /> from cleanup</>;
    case "title.moved":
      return (
        <>
          {who(event.by)} moved <TitleName title={event.title} /> from <b>{event.from}</b> to <b>{event.to}</b>
        </>
      );
    case "warning.raised":
      return <><WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} alone /></>;
    case "warning.answered": {
      const answer = warningAnswerLabel(event.warning.kind, event.answer);
      return (
        <>
          {who(event.by)} answered <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} alone /> “
          {answer}”
        </>
      );
    }
    case "warning.closed":
      return <><WarningSubject warning={event.warning} />{warningClosedWords(event.warning, event.saved)}</>;
    case "warning.dismissed":
      return <>{who(event.by)} dismissed <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} alone /></>;
    case "warning.restored":
      return <>{who(event.by)} restored <WarningSubject warning={event.warning} /> <WarningPill warning={event.warning} alone /></>;
    case "title.matched":
      return (
        <>
          {lead(event.by, "Chose", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.why && <> <ChosenReason why={event.why} /></>}
        </>
      );
    case "title.shadow_matched":
      return (
        <>
          {lead(null, SHADOWED_LABEL, who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.level_name && <> · {priorityWords(readToday(event.level_name))}</>}
        </>
      );
    case "title.download_started":
      return (
        <>
          {lead(null, "Sent", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}
        </>
      );
    case "title.placed":
      return (
        <>
          {lead(null, "Placed", who)} <TitleName title={event.title} />
          {partsOf(event.parts)}
          {event.replaced.length > 0 && (
            <>
              {" "}
              · replaced <Replaced files={event.replaced} />
            </>
          )}
        </>
      );
    case "title.refused":
      return (
        <>
          {lead(event.by, event.cause === "canceled" ? "Canceled" : "Refused", who)} <ReleaseName name={event.release_name} className="inline" /> for <TitleName title={event.title} />
          {partsOf(event.parts)}: {reasonWords(readToday(event.reason))}
        </>
      );
    case "title.download_replaced":
      return (
        <>
          {lead(null, "Replaced", who)} <ReleaseName name={event.release_name} className="inline" /> with <ReleaseName name={event.replacement} className="inline" /> for{" "}
          <TitleName title={event.title} />
          {partsOf(event.parts)}: {reasonWords(readToday(event.reason))}
        </>
      );
    case "title.refusal_cleared":
      return (
        <>
          {who(event.by)} cleared {event.cleared} refused {event.cleared === 1 ? "release" : "releases"} of{" "}
          <TitleName title={event.title} />
          {partsOf([event.part])}
        </>
      );
    case "media_path.scanned":
      return (
        <>
          {lead(event.by, SCANNED_LABEL, who)} <b>{event.media_path_id}</b>
          {scanWords(event) && `: ${scanWords(event)}`}
        </>
      );
    case "title.file_matched":
      return event.file ? (
        <>
          {who(event.by)} matched <code>{event.file.path}</code> in <b>{event.file.media_path_id}</b> to <TitleName title={event.title} />
        </>
      ) : (
        <>
          {lead(event.by, "Updated", who)} <TitleName title={event.title} />: {event.change}
        </>
      );
    case "library.ignored":
      return (
        <>
          {who(event.by)} dismissed <code>{event.path}</code> in <b>{event.media_path_id}</b>
        </>
      );
    case "title.deduplicated":
      return (
        <>
          {who(event.by)} kept <code>{event.path}</code> for <TitleName title={event.title} />
          {event.files_deleted ? ", other deleted" : ", other dismissed"}
        </>
      );
    case "library.unignored":
      return (
        <>
          {who(event.by)} restored <code>{event.path}</code> in <b>{event.media_path_id}</b>
        </>
      );
    case "config.updated":
      if (event.update) {
        const { file, from, to, notes, held_back } = event.update;
        return (
          <Joined
            parts={[
              <>Config updated by {who(event.by)}</>,
              <>
                <code>{file}</code>
                {from > 0 && from !== to && ` version ${from} → ${to}`}
              </>,
              ...notes,
              ...(held_back.length > 0 ? [<HeldFields key="held" held={held_back} />] : []),
            ]}
          />
        );
      }
      return (
        <>
          {who(event.by)} {event.changes.length > 0 ? <ConfigChanges changes={event.changes} /> : "saved settings"}
        </>
      );
    case "tracker.auth_hold_cleared":
      return (
        <>
          {who(event.by)} cleared the sign-in hold on{" "}
          <b>
            <TrackerName id={event.tracker_id} />
          </b>
        </>
      );
    case "sink.failed":
      return (
        <>
          <b>
            <Link to="/settings/connections">{capitalized(configItemWords(event.kind, event.sink_id) ?? "")}</Link>
          </b>{" "}
          failing: {shownError(event.reason)}
        </>
      );
    case "history.pruned":
      return (
        <>
          {lead(null, "Pruned", who)} history: {countOf(event.events, "event")}, {countOf(event.jobs, "job")}
        </>
      );
    case "import.finished":
      return (
        <>
          {who(event.by)} imported:{" "}
          {[
            countOf(event.titles_added, "title"),
            `${event.wants_added} wanted`,
            event.files_outside > 0 && "some files outside every media path",
          ]
            .filter(Boolean)
            .join(", ")}
        </>
      );
    case "schedule.ran":
      return (
        <>
          {who(event.by)} ran <code>{event.schedule}</code>
          {event.cause && <> · {RUN_CAUSE_LABEL[event.cause]}</>}: {event.failed ? "failed, " : ""}
          {event.failed ? shownError(freeText(failedRunWords(readToday(event.outcome)))) : event.outcome}
        </>
      );
    case "schedule.changed":
      return (
        <>
          {who(event.by)} set <code>{event.schedule}</code> {event.enabled ? whenLabel(event.when) : "off"}
        </>
      );
    case "onboarding.skipped":
      return <>{who(event.by)} ended setup</>;
    case "secret.saved":
      return (
        <>
          {who(event.by)} set secret <code>{event.secret}</code>
        </>
      );
    case "secret.removed":
      return (
        <>
          {who(event.by)} removed secret <code>{event.secret}</code>
        </>
      );
    case "token.added":
      return (
        <>
          {who(event.by)} added token <b>{event.token}</b>
          {event.scopes && event.scopes.length > 0 && (
            <>
              : <ScopesTurned scopes={event.scopes} to="on" />
            </>
          )}
        </>
      );
    case "token.changed":
      return (
        <>
          {who(event.by)} changed token <b>{event.token}</b>: <ScopesTurned scopes={event.added} to="on" />
          {event.added.length > 0 && event.removed.length > 0 && ", "}
          <ScopesTurned scopes={event.removed} to="off" />
        </>
      );
    case "token.refused":
      return (
        <>
          {who(event.by)} was refused <code>{event.operation}</code>: no scope <code>{event.scopes.join(", ")}</code>
        </>
      );
    case "token.removed":
      return (
        <>
          {who(event.by)} revoked token <b>{event.token}</b>
        </>
      );
    case "user.removed":
      return (
        <>
          {who(event.by)} removed user <b>{event.user_name}</b>
        </>
      );
    case "user.added":
      if (event.by === event.user_id) {
        return (
          <>
            The sign-in provider added user <b>{event.user_name}</b>
          </>
        );
      }
      return (
        <>
          {who(event.by)} added user <b>{event.user_name}</b>
        </>
      );
    case "user.changed": {
      const what = [event.password && "password", event.display_name !== null && "name"].filter(Boolean).join(" and ");
      // Named as when written: `who` gives today's name and a removed mark, which garble a rename of oneself.
      const name = event.user_name;
      const self = event.by === event.user_id;
      return (
        <>
          {self ? <span title={event.by}>{name}</span> : who(event.by)} changed{" "}
          {self ? "their" : <>user <b>{name}</b>'s</>} {what}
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

/** "`manage, delete` on". */
function ScopesTurned({ scopes, to }: { scopes: TokenScope[]; to: "on" | "off" }) {
  if (scopes.length === 0) return null;
  return (
    <>
      <code>{scopes.join(", ")}</code> {to}
    </>
  );
}

/** "Claude Code was refused `title_delete`: no scope `delete` · 3 times", or "was refused 3 times" where the calls differ. */
function RefusedRun({ newest, run, who }: { newest: RefusedCall; run: LoggedEvent[]; who: Who }) {
  const times = countOf(run.length, "time");
  const same = run.every((event) => event.name === newest.name && event.operation === newest.operation && event.scopes.join() === newest.scopes.join());
  return same ? (
    <>
      {describe(newest, who)} · {times}
    </>
  ) : (
    <>
      {who(newest.by)} was refused {times}
    </>
  );
}

/** "Old seasons marked seasons of 4 Titles for cleanup". */
function CleanupRun({ newest, titles, who }: { newest: LoggedEvent; titles: number; who: Who }) {
  if (!("title" in newest)) return null;
  return (
    <>
      {doerOf(newest, who)(byOf(newest))} {FOLDS[newest.name]} {newest.name.startsWith("season.") && "seasons of "}
      {titles === 1 ? <TitleName title={newest.title} /> : countOf(titles, "title")} for cleanup
    </>
  );
}

/** The film, show or season a cleanup Event is about. */
function CleanupOf({ event }: { event: { title: Title; season?: number } }) {
  return (
    <>
      <TitleName title={event.title} />
      {event.season !== undefined && ` ${seasonLabel(event.season)}`}
    </>
  );
}

/** What a Config item is called now; one deleted since is named by its Event. */
function useChangedName(): (change: ConfigChange) => string {
  const itemName = useItemName();
  return ({ kind, id, item, name }) => {
    const known = itemName(kind, id);
    return known === id ? (name ?? (item as { name?: string } | null)?.name ?? id) : known;
  };
}

/** "added Tracker Juniper Bay · changed Adapter Example · hosts added example.org". */
function ConfigChanges({ changes }: { changes: ConfigChange[] }) {
  const nameOf = useChangedName();
  return changes.map((change, index) => {
    const added = hostsAdded(change);
    return (
      <span key={`${change.kind} ${change.id}`}>
        {index > 0 && " · "}
        {CONFIG_ACTION_LABEL[change.action]} {configItemWords(change.kind, change.id, nameOf(change))}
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

function HeldFields({ held }: { held: HeldBack[] }) {
  return (
    <>
      kept yours:{" "}
      {held.map((one, at) => (
        <Fragment key={one.warning_id}>
          {at > 0 && ", "}
          <HeldField held={one} />
        </Fragment>
      ))}
    </>
  );
}

/** A field an update left as it was, linked to its Warning until that is answered. */
function HeldField({ held: { name, field, warning_id } }: { held: HeldBack }) {
  const open = useLoad(`warning_get:${warning_id}`, () => call<WarningDetail>("warning_get", { warning_id }), (change) => change.kind === "event" && change.event.name.startsWith("warning."));
  const words = (
    <>
      {name} <code>{field}</code>
    </>
  );
  return open.status === "ready" ? <Link to={`${WARNINGS_PATH}/${warning_id}`}>{words}</Link> : words;
}

/** What a save or an update changed: each item's fields, then the settings. The line over it names the one item of a save. */
function ConfigDiff({ event }: { event: ConfigUpdated }) {
  const nameOf = useChangedName();
  return (
    <>
      {event.changes.map((change) => (
        <Diff key={`${change.kind} ${change.id}`} about={event.update || event.changes.length > 1 ? nameOf(change) : undefined} blocks={changeDiff(change)} />
      ))}
      <Diff blocks={valuesDiff(event.keys, event.values)} />
    </>
  );
}

/** A new item whole, or each field a save changed. */
function changeDiff({ action, item, changed, values }: ConfigChange): DiffBlock[] {
  if (action !== "create") return valuesDiff(changed ?? [], values);
  const fields = Object.entries((item ?? {}) as Record<string, unknown>).filter(([key, value]) => key !== "name" && valueLines(value).length > 0);
  return fields.flatMap(([key, value]) => fieldDiff(key, null, value));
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

/** Each followed Feed: its last poll and whether it may have missed Releases. */
function Feeds() {
  const loaded = useLoad(
    "feed_list",
    () => call<FeedListOutput>("feed_list"),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "feed") ||
      (change.kind === "event" && change.event.name === "config.updated"),
  );
  const trackers = useTrackerList();
  if (loaded.status === "loading" || trackers.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (trackers.status === "failed") return <ErrorBox error={trackers.error} />;
  const feeds = loaded.value.feeds.filter((feed) => feed.has_feed);
  if (feeds.length === 0) return <Empty title="No feeds" />;
  const troubleOf = (feed: Feed) => (feed.error ? feedTroubleWord(trackers.value.trackers.find((one) => one.id === feed.tracker_id), feed) : undefined);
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
          <TableRow rowStyle="plain" key={feed.tracker_id}>
            <td>
              <b>
                <TrackerName id={feed.tracker_id} />
              </b>
            </td>
            <td className="muted" data-label="Last read">
              <div className="cell-lines">
                <span>
                  {feed.error && <span className="pill pill-trouble">{troubleOf(feed)}</span>}{" "}
                  {feed.waits_until ? (
                    <Waiting until={feed.waits_until} />
                  ) : feed.polled_at && feed.seen === null ? (
                    <span>
                      Tried <When at={feed.polled_at} />
                    </span>
                  ) : feed.polled_at ? (
                    <Joined
                      parts={[
                        <When at={feed.polled_at} />,
                        countOf(feed.seen ?? 0, "new release"),
                        `${feed.matched ?? 0} wanted`,
                      ]}
                    />
                  ) : (
                    NOT_YET
                  )}
                </span>
                {feed.gap_open && (
                  <span className="cell-note">
                    {capitalized(FEED_GAP_LABEL)}
                  </span>
                )}
                {feed.error && readToday(shownError(feed.error)) !== troubleOf(feed) && <span className="cell-note">{shownError(feed.error)}</span>}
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
