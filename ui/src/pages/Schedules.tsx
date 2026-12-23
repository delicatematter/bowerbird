import { useEffect, useState, type KeyboardEvent } from "react";
import { call } from "../api";
import { ListHead, PageHead } from "../page-head";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Joined, Loading, QuotaSpent, useAction, useLoad, useMediaPaths, Waiting, When } from "../common";
import { FieldError, judged, UnitInput, useDraft } from "../fields";
import { useRefusal } from "../form-hold";
import { spanUnit, type Unit } from "../units";
import type { LiveMessage } from "../live";
import { STATES } from "../states";
import type { Schedule, ScheduleListOutput, ScheduleName, ScheduleRun, WantListOutput } from "../types";
import {
  BACKLOG_WORDS,
  FED_OUTCOME,
  NOT_READ_LABEL,
  NO_FEED_OUTCOME,
  NO_TRACKER_OUTCOME,
  RUN_CAUSE_LABEL,
  RUN_FAILED_LABEL,
  RUNNING_LABEL,
  countOf,
  everyError,
  feedError,
  pillClass,
} from "../words";
import { Link } from "../router";
import { trackerPage, useFeeds } from "./Trackers";
import { addressOf } from "../wants-filter";
import { Help } from "../help";
import { Checkbox } from "../checkbox";
import { TableRow } from "../table-row";
import { TrackerName, useTrackerList } from "../tracker-names";

export const schedulesChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["schedule_ran", "schedule_changed"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "schedule");

export const loadSchedules = () => call<ScheduleListOutput>("schedule_list");

/** A narrow Last run breaks the key at its dot. */
const BACKLOG_KEY = "schedules.search_every".split(/(?<=\.)/);

const MISSING_WANTS = addressOf({ name: "", shown: "missing", sort: "state" });

/** Fixed, so a Run now's new times move no column (rule 34); each as narrow as its content, as Last run holds the most. */
const SCHEDULE_COLUMNS: Columns = { name: "schedules", widths: ["9.5rem", "3.5rem", "10.25rem", null, "7.5rem", "6.75rem"] };

/** Each row edits in place; the page's Save sends what changed. */
export function Schedules() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { schedules } = loaded.value;
  return (
    <section>
      <PageHead title="Schedules" />
      <ListHead title="Schedules" />
      <div className="table-scroll">
        <ColumnTable columns={SCHEDULE_COLUMNS} className="schedules stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>On</th>
              <th>Every</th>
              <th>Last run</th>
              <th>Next run</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {schedules.map((schedule) => (
              <Row key={schedule.id} schedule={schedule} />
            ))}
          </tbody>
        </ColumnTable>
      </div>
    </section>
  );
}

function Row({ schedule }: { schedule: Schedule }) {
  const run = useAction();
  const draft = useDraft();
  const original = { on: schedule.on, when: schedule.when };
  const edit = draft.schedules[schedule.id] ?? original;
  const changed = edit !== original;
  const failed = draft.scheduleErrors[schedule.id];
  const [known, leave] = useRefusal(changed ? everyError(edit.when.trim()) : undefined, edit.when);
  const wrong = known ?? (failed && judged(failed) ? failed.message : undefined);
  const last = schedule.runs[0];
  // Run now answers before the list is read again; that read shows the run going, or its result. If the
  // worker has not started the run by then, the row shows the last run until the schedule nudge reads it again.
  const [answered, setAnswered] = useState(false);
  useEffect(() => setAnswered(false), [schedule]);
  const running = schedule.running_since !== null || run.pending || answered;
  const name = schedule.name;
  const escape = (event: KeyboardEvent) => {
    if (event.key !== "Escape" || !changed) return;
    event.preventDefault();
    draft.setSchedule(schedule.id, original, original);
  };
  return (
    <TableRow rowStyle={changed ? "changed" : "plain"} data-schedule={name} onKeyDown={escape}>
      <td className="nowrap row-name">
        <code>{name}</code>
        <Help tip={`schedule.${name}`} about={name} />
        {changed && <span className="visually-hidden"> changed</span>}
      </td>
      <td data-label="On">
        {/* One that follows a setting is switched there, as its `?` says (rule 14). */}
        <Checkbox
          type="inside-table-row"
          on={schedule.follows ? schedule.on : edit.on}
          label={`${name} on`}
          disabled={schedule.follows}
          onChange={(on) => draft.setSchedule(schedule.id, { ...edit, on }, original)}
        />
      </td>
      <td className={`nowrap${wrong ? " invalid" : ""}`} data-label="Every" onBlur={leave}>
        <span className="when-editor">
          <EveryInput
            schedule={name}
            every={edit.when}
            label={`${name} every`}
            invalid={wrong !== undefined}
            onEvery={(when) => draft.setSchedule(schedule.id, { ...edit, when }, original)}
          />
        </span>
        {wrong && <FieldError>{wrong}</FieldError>}
      </td>
      <td className="muted" data-label="Last run">
        {running ? (
          RUNNING_LABEL
        ) : name === "library_scan" ? (
          <LastScan last={last} />
        ) : name === "missing_search" ? (
          <LastSearch last={last} />
        ) : name === "new_releases" ? (
          <LastPoll last={last} />
        ) : (
          <LastRun last={last} />
        )}
      </td>
      <td className="muted nowrap" data-label="Next run">
        {schedule.next_run_at ? <When at={schedule.next_run_at} due /> : "Off"}
      </td>
      <td className="nowrap row-actions">
        <button
          type="button"
          aria-label={`Run ${name} now`}
          disabled={running}
          onClick={() => run.run(() => call("schedule_run", { schedule_id: schedule.id }), () => setAnswered(true))}
        >
          Run now
        </button>
        {run.error && <ErrorBox error={run.error} />}
        {failed && !judged(failed) && <ErrorBox error={failed} />}
      </td>
    </TableRow>
  );
}

/**
 * "3 h ago · Tracker · 2 new": the run's start, its cause and outcome; a failed run says Failed in red before why.
 * `outcome` replaces what the run said; empty says nothing.
 */
function LastRun({ last, outcome }: { last: ScheduleRun | undefined; outcome?: string }) {
  if (!last) return <>never</>;
  const said = outcome ?? last.outcome ?? "";
  const waited = last.quota_resets_at && !last.failed ? [STATES.quota_spent.word] : [];
  const failed = last.failed ? [<span className={pillClass("trouble")}>{RUN_FAILED_LABEL}</span>] : [];
  return <Joined parts={[<When at={last.started_at} />, ...(last.cause ? [RUN_CAUSE_LABEL[last.cause]] : []), ...failed, ...waited, ...(said ? [said] : [])]} />;
}

/**
 * The first Tracker runs `missing_search` (#2216), but not while it is off. A "no Tracker" from before the first Tracker says nothing now.
 * Skipped as no Feed failed, it names the Missing Wants the backlog search takes instead (BEHAVIORS.md 3.1, #3110).
 */
function LastSearch({ last }: { last: ScheduleRun | undefined }) {
  const trackers = useTrackerList();
  const listed = trackers.status === "ready" && trackers.value.trackers.length > 0;
  const before = listed && !last?.failed && last?.outcome === NO_TRACKER_OUTCOME;
  const fed = !last?.failed && last?.outcome === FED_OUTCOME;
  const missing = useLoad(
    `want_list:missing:count:${fed}`,
    () => (fed ? call<WantListOutput>("want_list", { states: ["missing"], limit: 1 }) : Promise.resolve(undefined)),
    false,
  );
  const count = fed && missing.status === "ready" ? missing.value?.total : undefined;
  return (
    <>
      <LastRun last={last} outcome={before ? "" : undefined} />
      {!!count && (
        <span className="cell-note">
          <Link to={MISSING_WANTS}>{countOf(count, "Missing Want")}</Link> {BACKLOG_WORDS} <code>{BACKLOG_KEY[0]}<wbr />{BACKLOG_KEY[1]}</code>
        </span>
      )}
    </>
  );
}

/** A `new_releases` with no Feed to read says what the Feed's own pages say. Each failing or waiting Feed is named under it, linked, with its error (#3110) its quota's reset (#3145) or its pause's end. */
function LastPoll({ last }: { last: ScheduleRun | undefined }) {
  const feeds = useFeeds();
  const unread = feeds.status === "ready" ? feeds.value.feeds.filter((feed) => feed.error || feed.quota_resets_at || feed.waits_until) : [];
  return (
    <>
      <LastRun last={last} outcome={!last?.failed && last?.outcome === NO_FEED_OUTCOME ? NOT_READ_LABEL : undefined} />
      {unread.map((feed) => (
        <span key={feed.indexer_id} className="cell-note">
          <Link to={trackerPage(feed.indexer_id)}>
            <TrackerName id={feed.indexer_id} />
          </Link>{" "}
          ·{" "}
          {feed.quota_resets_at ? (
            <QuotaSpent resetsAt={feed.quota_resets_at} />
          ) : feed.waits_until ? (
            <Waiting until={feed.waits_until} />
          ) : (
            feedError(feed.indexer_id, feed.error)
          )}
        </span>
      ))}
    </>
  );
}

/** A scan newer than the Schedule's last run, the Library's Scan or any other, shows in its place (#1910). */
function LastScan({ last }: { last: ScheduleRun | undefined }) {
  const loaded = useMediaPaths();
  const ran = last?.finished_at ?? last?.started_at;
  const scans = loaded.status === "ready" ? loaded.value.media_paths : [];
  const newer = scans.flatMap((media_path) => {
    const at = media_path.last_scan?.at;
    return at && (!ran || Date.parse(at) > Date.parse(ran)) ? [{ id: media_path.media_path_id, at }] : [];
  });
  const newest = newer.map((scan) => scan.at).sort().at(-1);
  if (!newest) return <LastRun last={last} />;
  return (
    <Joined parts={[<When at={newest} />, `scanned ${newer.map((scan) => scan.id).join(", ")}`]} />
  );
}

/** Each Schedule's unit: the unit of its default `when` (bowerbird_engine::schedules `SCHEDULE_DEFAULTS`). */
const EVERY_UNIT: Record<ScheduleName, Unit> = {
  new_releases: spanUnit("m"),
  missing_search: spanUnit("d"),
  needs_upgrading: spanUnit("d"),
  library_scan: spanUnit("h"),
  title_refresh: spanUnit("d"),
  pruning: spanUnit("d"),
  watch_sync: spanUnit("h"),
  certificate: spanUnit("d"),
};

/** A Schedule's `when` as a number in its unit; it gives the Span to store, empty when nothing is typed. */
export function EveryInput(props: { schedule: ScheduleName; every: string; onEvery: (every: string) => void; invalid?: boolean; label?: string; autoFocus?: boolean }) {
  return (
    <UnitInput
      label={props.label ?? "Every"}
      unit={EVERY_UNIT[props.schedule]}
      stored={props.every}
      invalid={props.invalid}
      autoFocus={props.autoFocus}
      required
      onChange={(stored) => props.onEvery(stored ?? "")}
    />
  );
}
