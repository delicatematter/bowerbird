import { useEffect, useState, type KeyboardEvent } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { ErrorBox, Joined, Loading, useAction, useLoad } from "../common";
import { useDraft } from "../fields";
import { type LiveMessage, useNow } from "../live";
import type { Schedule, ScheduleListOutput } from "../types";
import { RUNNING_LABEL, everyError, shortTimeLabel, timeLabel } from "../words";
import { Help } from "../help";
import { Switch } from "../switch";

export const schedulesChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["schedule_ran", "schedule_changed"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "schedule");

export const loadSchedules = () => call<ScheduleListOutput>("schedule_list");

/** Each row edits in place; the page's Save, or Enter, sends what changed. */
export function Schedules() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { schedules } = loaded.value;
  return (
    <section>
      <PageHead title="Schedules" />
      <div className="table-scroll">
        <table className="list schedules stack">
          <thead>
            <tr>
              <th>Name</th>
              <th>On</th>
              <th>Every</th>
              <th>Last run</th>
              <th>Next run</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {schedules.map((schedule) => (
              <Row key={schedule.id} schedule={schedule} />
            ))}
          </tbody>
        </table>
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
  const wrong = changed ? everyError(edit.when.trim()) : undefined;
  const refused = draft.scheduleErrors[schedule.id];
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
    <tr data-schedule={name} className={changed ? "changed" : undefined} onKeyDown={escape}>
      <td className="nowrap row-name">
        <code>{name}</code>
        <Help text={schedule.description} about={name} />
        {changed && <span className="visually-hidden"> changed</span>}
      </td>
      <td data-label="On">
        <Switch on={edit.on} label={`${name} on`} onChange={(on) => draft.setSchedule(schedule.id, { ...edit, on }, original)} />
      </td>
      <td className={`nowrap${wrong ? " invalid" : ""}`} data-label="Every">
        <span className="when-editor">
          <EveryInput
            every={edit.when}
            label={`${name} every`}
            invalid={wrong !== undefined}
            onEvery={(when) => draft.setSchedule(schedule.id, { ...edit, when }, original)}
          />
          {wrong && <span className="field-error">{wrong}</span>}
        </span>
      </td>
      <td className="muted" data-label="Last run">
        {running ? (
          RUNNING_LABEL
        ) : last ? (
          <Joined parts={[<At at={last.started_at} />, `${last.failed ? "failed: " : ""}${last.outcome ?? ""}`]} />
        ) : (
          "never"
        )}
      </td>
      <td className="muted nowrap" data-label="Next run">
        {schedule.next_run_at ? <At at={schedule.next_run_at} /> : "off"}
      </td>
      <td className="nowrap row-actions">
        <button type="button" disabled={running} onClick={() => run.run(() => call("schedule_run", { schedule_id: schedule.id }), () => setAnswered(true))}>
          Run now
        </button>
        {run.error && <ErrorBox error={run.error} />}
        {refused && <ErrorBox error={refused} />}
      </td>
    </tr>
  );
}

/** A Schedule's `when`, like `15m`. */
export function EveryInput(props: { every: string; onEvery: (every: string) => void; invalid?: boolean; label?: string }) {
  return (
    <input
      type="text"
      className="span"
      aria-label={props.label ?? "Every"}
      aria-invalid={props.invalid || undefined}
      placeholder="15m"
      required
      spellCheck={false}
      value={props.every}
      onChange={(event) => props.onEvery(event.target.value)}
    />
  );
}

/** A time on this page: "17:33" today, else "13 Dec 16:31"; the full time on hover. */
function At({ at }: { at: string }) {
  const now = useNow();
  return (
    <time dateTime={at} title={timeLabel(at)}>
      {shortTimeLabel(at, now)}
    </time>
  );
}
