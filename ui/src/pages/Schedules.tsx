import { type Ref, useEffect, useRef, useState } from "react";
import { call } from "../api";
import { Ago, ErrorBox, Loading, useAction, useLoad } from "../common";
import type { LiveMessage } from "../live";
import type { Schedule, ScheduleListOutput, TimeUnit, When } from "../types";
import { timeLabel } from "../words";
import { Tooltip } from "../tooltip";

export const schedulesChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["schedule_ran", "schedule_changed"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "schedule");

export const loadSchedules = () => call<ScheduleListOutput>("schedule_list");

export function Schedules() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { schedules } = loaded.value;
  return (
    <section>
      <div className="page-head">
        <h1>Schedules</h1>
      </div>
      <div className="table-scroll">
        <table className="list schedules">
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
  const set = useAction();
  const run = useAction();
  const last = schedule.runs[0];
  const running = schedule.running_since !== null || run.pending;
  const change = (input: { on?: boolean; when?: When }) =>
    set.run(() => call("schedule_set", { schedule_id: schedule.id, ...input }));
  return (
    <tr data-schedule={schedule.name}>
      <td>
        <Tooltip text={schedule.description} clear="tr" focusable>
          <code>{schedule.name}</code>
        </Tooltip>
      </td>
      <td>
        <input
          type="checkbox"
          aria-label={`${schedule.name} on`}
          checked={schedule.on}
          disabled={set.pending}
          onChange={(event) => change({ on: event.target.checked })}
        />
      </td>
      <td>
        <WhenEditor when={schedule.when} pending={set.pending} onSave={(when) => change({ when })} />
        {set.error && <ErrorBox error={set.error} />}
      </td>
      <td className="muted">
        {running ? (
          "running"
        ) : last ? (
          <>
            <Ago at={last.started_at} /> · {last.failed ? "failed: " : ""}{last.outcome}
          </>
        ) : (
          "never"
        )}
      </td>
      <td className="muted">
        {schedule.next_run_at ? <time dateTime={schedule.next_run_at}>{timeLabel(schedule.next_run_at)}</time> : "off"}
      </td>
      <td>
        <button
          type="button"
          disabled={running}
          onClick={() => run.run(() => call("schedule_run", { schedule_id: schedule.id }))}
        >
          Run now
        </button>
        {run.error && <ErrorBox error={run.error} />}
      </td>
    </tr>
  );
}

const UNITS: TimeUnit[] = ["minutes", "hours", "days"];

/** A whole number and a unit, as `When` takes them. */
export function EveryInputs(props: {
  every: string;
  unit: TimeUnit;
  disabled?: boolean;
  onEvery: (every: string) => void;
  onUnit: (unit: TimeUnit) => void;
  onBlur?: () => void;
  input?: Ref<HTMLInputElement>;
}) {
  return (
    <>
      <input
        ref={props.input}
        type="number"
        aria-label="Every"
        min="1"
        step="1"
        required
        value={props.every}
        disabled={props.disabled}
        onChange={(event) => props.onEvery(event.target.value)}
        onBlur={props.onBlur}
      />
      <select
        aria-label="Unit"
        value={props.unit}
        disabled={props.disabled}
        onChange={(event) => props.onUnit(event.target.value as TimeUnit)}
      >
        {UNITS.map((u) => (
          <option key={u} value={u}>
            {u}
          </option>
        ))}
      </select>
    </>
  );
}

/** Edited in place: a unit saves at once, a number when the field is left; Enter leaves it, so an edit saves once. */
export function WhenEditor(props: { when: When; pending: boolean; onSave: (when: When) => void }) {
  const { every, unit } = props.when;
  const [typed, setTyped] = useState(String(every));
  const input = useRef<HTMLInputElement>(null);
  // A live `schedule_changed` may move `props.when` under the field.
  useEffect(() => setTyped(String(every)), [every, unit]);
  const save = (when: When) => {
    if (Number.isInteger(when.every) && when.every >= 1 && (when.every !== every || when.unit !== unit)) props.onSave(when);
    else setTyped(String(every));
  };
  return (
    <form
      className="when-editor"
      onSubmit={(event) => {
        event.preventDefault();
        input.current?.blur();
      }}
    >
      <EveryInputs
        input={input}
        every={typed}
        unit={unit}
        disabled={props.pending}
        onEvery={setTyped}
        onUnit={(next) => save({ every: Number(typed), unit: next })}
        onBlur={() => save({ every: Number(typed), unit })}
      />
    </form>
  );
}
