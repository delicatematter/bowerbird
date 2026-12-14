import { useState } from "react";
import { call } from "../api";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { Dialog } from "../form";
import { type LiveMessage, useNow } from "../live";
import type { Schedule, ScheduleListOutput } from "../types";
import { SCHEDULE_WORDS, shortTimeLabel, spanError, spanSeconds, timeLabel } from "../words";
import { Help } from "../help";
import { Switch } from "../switch";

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
  const [editing, setEditing] = useState(false);
  const last = schedule.runs[0];
  const running = schedule.running_since !== null || run.pending;
  const name = SCHEDULE_WORDS[schedule.name];
  return (
    <tr data-schedule={schedule.name}>
      <td className="nowrap row-name">
        {name}
        <Help text={schedule.description} about={name} />
      </td>
      <td data-label="On">
        <span className={schedule.on ? "pill" : "pill pill-off"}>{schedule.on ? "on" : "off"}</span>
      </td>
      <td className="nowrap" data-label="Every">
        {schedule.when}
      </td>
      <td className="muted" data-label="Last run">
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
      <td className="muted nowrap" data-label="Next run">
        {schedule.next_run_at ? <At at={schedule.next_run_at} /> : "off"}
      </td>
      <td className="nowrap row-actions">
        <button type="button" aria-label={`Edit ${name}`} onClick={() => setEditing(true)}>
          Edit
        </button>
        <button type="button" disabled={running} onClick={() => run.run(() => call("schedule_run", { schedule_id: schedule.id }))}>
          Run now
        </button>
        {run.error && <ErrorBox error={run.error} />}
      </td>
      {editing && <ScheduleDialog schedule={schedule} onClose={() => setEditing(false)} />}
    </tr>
  );
}

/** On or off and how often, saved together. */
function ScheduleDialog({ schedule, onClose }: { schedule: Schedule; onClose: () => void }) {
  const set = useAction();
  const [on, setOn] = useState(schedule.on);
  const [every, setEvery] = useState(schedule.when);
  const [error, setError] = useState<string>();
  const name = SCHEDULE_WORDS[schedule.name];
  const when = every.trim();
  const dirty = on !== schedule.on || when !== schedule.when;
  const save = () => {
    const wrong = everyError(when);
    setError(wrong);
    if (wrong) return;
    set.run(() => call("schedule_set", { schedule_id: schedule.id, on, when }), onClose);
  };
  return (
    <Dialog
      label={name}
      submit="Save"
      dirty={dirty}
      ready={dirty}
      busy={set.pending}
      actions={set.error && <ErrorBox error={set.error} />}
      onSubmit={save}
      onClose={onClose}
    >
      <div className="field" data-key="on">
        <span className="field-key">
          <code>on</code>
        </span>
        <div className="field-value">
          <Switch on={on} label={`${name} on`} onChange={setOn} />
        </div>
      </div>
      <div className={`field${error ? " invalid" : ""}`} data-key="when">
        <span className="field-key">
          <code>when</code>
        </span>
        <div className="field-value when-editor">
          <EveryInput
            every={every}
            invalid={error !== undefined}
            onEvery={(next) => {
              setEvery(next);
              setError(undefined);
            }}
          />
          {error && <span className="field-error">{error}</span>}
        </div>
      </div>
    </Dialog>
  );
}

/** A Schedule's `when`, like `6h`. */
export function EveryInput(props: { every: string; onEvery: (every: string) => void; invalid?: boolean }) {
  return (
    <input
      type="text"
      className="span"
      aria-label="Every"
      aria-invalid={props.invalid || undefined}
      required
      spellCheck={false}
      value={props.every}
      onChange={(event) => props.onEvery(event.target.value)}
    />
  );
}

/** Why `typed` cannot be a Schedule's `when`, if it cannot. */
export function everyError(typed: string): string | undefined {
  const wrong = spanError(typed);
  if (wrong) return wrong;
  return (spanSeconds(typed) ?? 0) < 60 ? "At least 1m" : undefined;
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

