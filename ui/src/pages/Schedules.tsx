import { useState } from "react";
import { call } from "../api";
import { Ago, ErrorBox, Loading, useAction, useLoad } from "../common";
import type { LiveMessage } from "../live";
import type { Schedule, ScheduleListOutput, Weekday, When } from "../types";
import { timeLabel, whenLabel } from "../words";

export const schedulesChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["schedule_ran", "schedule_changed"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "schedule");

export const loadSchedules = () => call<ScheduleListOutput>("schedule_list");

const DAYS: Weekday[] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

export function Schedules() {
  const loaded = useLoad("schedule_list", loadSchedules, schedulesChanged);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { schedules } = loaded.value;
  const offset = schedules[0]?.utc_offset;
  return (
    <section>
      <div className="page-head">
        <h1>Schedules</h1>
        {offset && <span className="count">UTC{offset}</span>}
      </div>
      <table className="list schedules">
        <thead>
          <tr>
            <th>Name</th>
            <th>On</th>
            <th>When</th>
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
      <td title={schedule.description}>
        <code>{schedule.name}</code>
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

type Form = "every" | "daily" | "weekly";

const formOf = (when: When): Form => ("every" in when ? "every" : "daily" in when ? "daily" : "weekly");

/** The label until clicked; then the three forms, saved together. */
export function WhenEditor(props: { when: When; pending: boolean; onSave: (when: When) => void }) {
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState<Form>(formOf(props.when));
  const [minutes, setMinutes] = useState("every" in props.when ? String(props.when.every.minutes) : "60");
  const [at, setAt] = useState("every" in props.when ? "03:00" : "daily" in props.when ? props.when.daily.at : props.when.weekly.at);
  const [day, setDay] = useState<Weekday>("weekly" in props.when ? props.when.weekly.day : "sunday");
  // A live `schedule_changed` may have moved `props.when` since the last open.
  const reopen = () => {
    setForm(formOf(props.when));
    setMinutes("every" in props.when ? String(props.when.every.minutes) : "60");
    setAt("every" in props.when ? "03:00" : "daily" in props.when ? props.when.daily.at : props.when.weekly.at);
    setDay("weekly" in props.when ? props.when.weekly.day : "sunday");
    setOpen(true);
  };
  if (!open) {
    return (
      <button type="button" className="link" onClick={reopen}>
        {whenLabel(props.when)}
      </button>
    );
  }
  const when: When =
    form === "every" ? { every: { minutes: Number(minutes) } } : form === "daily" ? { daily: { at } } : { weekly: { day, at } };
  return (
    <form
      className="when-editor"
      onSubmit={(event) => {
        event.preventDefault();
        props.onSave(when);
        setOpen(false);
      }}
    >
      <select aria-label="Form" value={form} onChange={(event) => setForm(event.target.value as Form)}>
        <option value="every">Every</option>
        <option value="daily">Daily</option>
        <option value="weekly">Weekly</option>
      </select>
      {form === "every" && (
        <label>
          <input
            type="number"
            aria-label="Minutes"
            min="0.01"
            step="any"
            required
            value={minutes}
            onChange={(event) => setMinutes(event.target.value)}
          />{" "}
          min
        </label>
      )}
      {form === "weekly" && (
        <select aria-label="Day" value={day} onChange={(event) => setDay(event.target.value as Weekday)}>
          {DAYS.map((d) => (
            <option key={d} value={d}>
              {d}
            </option>
          ))}
        </select>
      )}
      {form !== "every" && (
        <input type="time" aria-label="At" required value={at} onChange={(event) => setAt(event.target.value)} />
      )}
      <button type="submit" className="primary" disabled={props.pending}>
        Save
      </button>
      <button type="button" className="link" onClick={() => setOpen(false)}>
        Cancel
      </button>
    </form>
  );
}
