import { type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { type LiveMessage, useNow } from "../live";
import type { Schedule, ScheduleListOutput, TimeUnit, When } from "../types";
import { SCHEDULE_WORDS, shortTimeLabel, timeLabel } from "../words";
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
  const [saved, setSaved] = useState(false);
  const last = schedule.runs[0];
  const running = schedule.running_since !== null || run.pending;
  // Nothing is disabled while saving: disabling the focused control drops keyboard focus.
  const change = (input: { on?: boolean; when?: When }) => {
    setSaved(false);
    set.run(() => call("schedule_set", { schedule_id: schedule.id, ...input }), () => setSaved(true));
  };
  return (
    <tr data-schedule={schedule.name}>
      <td>
        <Tooltip text={schedule.description} clear="tr" focusable>
          <span>{SCHEDULE_WORDS[schedule.name]}</span>
        </Tooltip>
      </td>
      <td>
        <input
          type="checkbox"
          aria-label={`${SCHEDULE_WORDS[schedule.name]} on`}
          checked={schedule.on}
          onChange={(event) => change({ on: event.target.checked })}
        />
      </td>
      <td>
        <WhenEditor when={schedule.when} pending={set.pending} onSave={(when) => change({ when })}>
          {set.pending ? <span className="muted">Saving…</span> : saved && <span className="muted">Saved</span>}
        </WhenEditor>
        {set.error && <ErrorBox error={set.error} />}
      </td>
      <td className="muted">
        {running ? (
          "running"
        ) : last ? (
          <>
            <At at={last.started_at} /> · {last.failed ? "failed: " : ""}
            {last.outcome}
          </>
        ) : (
          "never"
        )}
      </td>
      <td className="muted nowrap">{schedule.next_run_at ? <At at={schedule.next_run_at} /> : "off"}</td>
      <td className="nowrap">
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
  onEvery: (every: string) => void;
  onUnit: (unit: TimeUnit) => void;
  onBlur?: () => void;
  invalid?: boolean;
}) {
  return (
    <>
      <input
        type="number"
        aria-label="Every"
        aria-invalid={props.invalid || undefined}
        min="1"
        step="1"
        required
        value={props.every}
        onChange={(event) => props.onEvery(event.target.value)}
        onBlur={props.onBlur}
      />
      <select
        aria-label="Unit"
        value={props.unit}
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

/** A time on this page: "17:33" today, else "13 Dec 16:31"; the full time on hover. */
function At({ at }: { at: string }) {
  const now = useNow();
  return (
    <Tooltip text={timeLabel(at)} focusable>
      <time dateTime={at}>{shortTimeLabel(at, now)}</time>
    </Tooltip>
  );
}

function everyError(every: number): string | undefined {
  if (!Number.isInteger(every)) return "Whole number";
  if (every < 1) return "At least 1";
  return undefined;
}

/** Edited in place: a unit saves at once, a number on Enter or when the field is left. */
export function WhenEditor(props: { when: When; pending: boolean; onSave: (when: When) => void; children?: ReactNode }) {
  const { every, unit } = props.when;
  const [typed, setTyped] = useState(String(every));
  const [error, setError] = useState<string>();
  // Enter, then leaving the field, would send the same change twice.
  const sent = useRef<When | undefined>(undefined);
  // A live `schedule_changed` may move `props.when` under the field.
  useEffect(() => {
    setTyped(String(every));
    setError(undefined);
  }, [every, unit]);
  const save = (when: When) => {
    const wrong = everyError(when.every);
    setError(wrong);
    if (wrong || (when.every === every && when.unit === unit)) return;
    if (props.pending && sent.current?.every === when.every && sent.current.unit === when.unit) return;
    sent.current = when;
    props.onSave(when);
  };
  return (
    <form
      className="when-editor"
      onSubmit={(event) => {
        event.preventDefault();
        save({ every: Number(typed), unit });
      }}
    >
      <EveryInputs
        every={typed}
        unit={unit}
        invalid={error !== undefined}
        onEvery={(next) => {
          setTyped(next);
          setError(undefined);
        }}
        onUnit={(next) => save({ every: Number(typed), unit: next })}
        onBlur={() => save({ every: Number(typed), unit })}
      />
      {error ? <span className="field-error">{error}</span> : props.children}
    </form>
  );
}
