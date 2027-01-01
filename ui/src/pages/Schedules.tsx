import { useEffect, useState, type KeyboardEvent } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { ColumnTable, type Columns, WHEN_WIDTH } from "../columns";
import { anyLoading, ErrorBox, Joined, Loading, QuotaSpent, useAction, useLoad, useMediaPaths, Waiting, When } from "../common";
import { FieldError, judged, UnitInput, useDraft } from "../fields";
import { useRefusal } from "../form-hold";
import { fittingUnit, spanUnit, unitWords, type Unit } from "../units";
import { useNow, type LiveMessage } from "../live";
import { STATES } from "../states";
import type { Schedule, ScheduleListOutput, ScheduleName, ScheduleRun, SystemInfoOutput } from "../types";
import {
  NO_CLIENT_OUTCOME,
  NO_FEED_OUTCOME,
  RUN_CAUSE_LABEL,
  RUN_FAILED_LABEL,
  RUNNING_LABEL,
  everyError,
  feedError,
  CLIENT_STATE_WORDS,
  failedRunWords,
  countOf,
  pillClass,
  runWords,
  shownError,
} from "../words";
import { Link } from "../router";
import { SettingValues, useSettings } from "./SettingsBlocks";
import { trackerPage, useFeeds } from "./Trackers";
import { Help } from "../help";
import { Checkbox } from "../checkbox";
import { TableRow } from "../table-row";
import { TrackerName } from "../tracker-names";

export const schedulesChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["schedule.ran", "schedule.changed"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "schedule");

export const loadSchedules = () => call<ScheduleListOutput>("schedule_list");

/** Fixed, so a Run now's new times move no column (rule 34); each as narrow as its content, as Last run holds the most. */
const SCHEDULE_COLUMNS: Columns = { name: "schedules", widths: ["10.5rem", "5.25rem", "10.25rem", null, WHEN_WIDTH, "6.75rem"] };

/** Each row edits in place; the page's Save sends what changed. */
export function Schedules() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  const waits = anyLoading(loaded, useSettings(), useFeeds(), useMediaPaths());
  return (
    <>
      <section>
        <PageHead title="Schedules" />
        {waits ? <Loading /> : loaded.status === "failed" ? <ErrorBox error={loaded.error} /> : loaded.status === "ready" && <Table schedules={loaded.value.schedules} />}
      </section>
      {!waits && <SettingValues page="schedules" title="General" />}
    </>
  );
}

function Table({ schedules }: ScheduleListOutput) {
  return (
    <div className="table-scroll">
      <ColumnTable columns={SCHEDULE_COLUMNS} className="schedules stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Enabled</th>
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
  );
}

function Row({ schedule }: { schedule: Schedule }) {
  const run = useAction();
  const draft = useDraft();
  const original = { enabled: schedule.enabled, when: schedule.when };
  const edit = draft.schedules[schedule.id] ?? original;
  const changed = edit !== original;
  const failed = draft.scheduleErrors[schedule.id];
  const [known, leave] = useRefusal(changed ? everyError(edit.when.trim()) : undefined, edit.when);
  const wrong = known ?? (failed && judged(failed) ? failed.message : undefined);
  const last = schedule.runs[0];
  const refused = run.error ?? (failed && !judged(failed) ? failed : undefined);
  // A newer run is the news, so it takes the place of an older press's error.
  useEffect(run.clear, [last?.id]);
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
      <td data-label="Enabled">
        {/* One that follows a setting is switched there, as its `?` says (rule 14). A fixed one has no control, only its value. */}
        {schedule.fixed ? (
          "Always"
        ) : (
          <Checkbox
            type="inside-table-row"
            on={schedule.follows ? schedule.enabled : edit.enabled}
            label={`${name} enabled`}
            disabled={schedule.follows}
            onChange={(enabled) => draft.setSchedule(schedule.id, { ...edit, enabled }, original)}
          />
        )}
      </td>
      <td className={`nowrap${wrong ? " invalid" : ""}`} data-label="Every" onBlur={leave}>
        {schedule.fixed ? (
          unitWords(schedule.when, fittingUnit(schedule.when, EVERY_UNIT[name]))
        ) : (
          <span className="when-editor">
            <EveryInput
              schedule={name}
              every={edit.when}
              label={`${name} every`}
              invalid={wrong !== undefined}
              onEvery={(when) => draft.setSchedule(schedule.id, { ...edit, when }, original)}
            />
          </span>
        )}
        {wrong && <FieldError>{wrong}</FieldError>}
      </td>
      <td className={refused ? undefined : "muted"} data-label="Last run">
        {/* Where there is room for the whole error, and in place of what is there, so the press moves nothing (rule 34). */}
        {refused ? (
          <ErrorBox error={refused} />
        ) : running ? (
          RUNNING_LABEL
        ) : name === "library_scan" ? (
          <LastScan last={last} />
        ) : name === "new_releases" ? (
          <LastPoll last={last} />
        ) : name === "stuck_downloads" ? (
          <LastStuck last={last} />
        ) : (
          <LastRun last={last} />
        )}
      </td>
      <td className="muted nowrap" data-label="Next run">
        {schedule.next_run_at && <When at={schedule.next_run_at} due />}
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
      </td>
    </TableRow>
  );
}

/**
 * "3 h ago · Tracker · 2 new": the run's start, its cause and outcome; a failed run says Failed in red before why.
 * `outcome` replaces what the run said; empty says nothing.
 */
function LastRun({ last, outcome }: { last: ScheduleRun | undefined; outcome?: string }) {
  const now = useNow();
  if (!last) return null;
  const said = runWords(outcome ?? last.outcome ?? "", now);
  const waited = last.quota_resets_at && !last.failed ? [STATES.quota_spent.word] : [];
  const failed = last.failed ? [<span className={pillClass("trouble")}>{RUN_FAILED_LABEL}</span>] : [];
  return <Joined parts={[<When at={last.started_at} />, ...(last.cause ? [RUN_CAUSE_LABEL[last.cause]] : []), ...failed, ...waited, ...(said ? [last.failed ? shownError(failedRunWords(said)) : said] : [])]} />;
}

/** A `stuck_downloads` that reached no download client says why, in the client's own word. */
function LastStuck({ last }: { last: ScheduleRun | undefined }) {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}));
  if (last?.outcome !== NO_CLIENT_OUTCOME) return <LastRun last={last} />;
  const off = info.status === "ready" && info.value.hard_errors.some((error) => error.client === "off");
  return <LastRun last={last} outcome={info.status === "ready" ? CLIENT_STATE_WORDS[off ? "off" : "down"] : ""} />;
}

/** A `new_releases` with no Feed to read says only when. Each failing or waiting Feed is named under it, linked, with its error its quota's reset or its pause's end. */
function LastPoll({ last }: { last: ScheduleRun | undefined }) {
  const feeds = useFeeds();
  const unread = feeds.status === "ready" ? feeds.value.feeds.filter((feed) => feed.error || feed.quota_resets_at || feed.waits_until) : [];
  if (!last && unread.length === 0) return null;
  return (
    <div className="cell-lines">
      <LastRun last={last} outcome={!last?.failed && last?.outcome === NO_FEED_OUTCOME ? "" : undefined} />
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
    </div>
  );
}

/** A scan newer than the Schedule's last run, the Library's Scan or any other, shows in its place. */
function LastScan({ last }: { last: ScheduleRun | undefined }) {
  const loaded = useMediaPaths();
  const ran = last?.finished_at ?? last?.started_at;
  const scans = loaded.status === "ready" ? loaded.value.media_paths : [];
  const newer = scans.flatMap((media_path) => {
    const at = media_path.last_scan?.at;
    return at && (!ran || Date.parse(at) > Date.parse(ran)) ? [{ id: media_path.media_path_id, at }] : [];
  });
  const newest = newer.map((scan) => scan.at).sort().at(-1);
  if (!newest) return <LastRun last={last} outcome={last?.outcome?.startsWith("scanned ") ? `${countOf(last.outcome.split(",").length, "media path")} scanned` : undefined} />;
  return (
    <Joined parts={[<When at={newest} />, `${countOf(newer.length, "media path")} scanned`]} />
  );
}

/** Each Schedule's unit: the unit of its default `when` (bowerbird_engine::schedules `SCHEDULE_DEFAULTS`). */
const EVERY_UNIT: Record<ScheduleName, Unit> = {
  new_releases: spanUnit("m"),
  missing_search: spanUnit("d"), // Only in older stores.
  search_again: spanUnit("d"),
  stuck_downloads: spanUnit("h"),
  library_scan: spanUnit("h"),
  enumerate: spanUnit("h"),
  metadata_refresh: spanUnit("h"),
  title_refresh: spanUnit("d"), // Only in older stores.
  pruning: spanUnit("d"),
  watch_sync: spanUnit("h"),
  certificate: spanUnit("d"), // Only in older stores.
  prowlarr_sync: spanUnit("h"),
  list_sync: spanUnit("h"),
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
