import { type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { type LiveMessage, useNow } from "../live";
import type { Schedule, ScheduleListOutput, Span } from "../types";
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
  const set = useAction();
  const run = useAction();
  const [saved, setSaved] = useState(false);
  const last = schedule.runs[0];
  const running = schedule.running_since !== null || run.pending;
  // Nothing is disabled while saving: disabling the focused control drops keyboard focus.
  const change = (input: { on?: boolean; when?: Span }) => {
    setSaved(false);
    set.run(() => call("schedule_set", { schedule_id: schedule.id, ...input }), () => setSaved(true));
  };
  return (
    <tr data-schedule={schedule.name}>
      <td className="nowrap">
        {SCHEDULE_WORDS[schedule.name]}
        <Help text={schedule.description} about={SCHEDULE_WORDS[schedule.name]} />
      </td>
      <td>
        <Switch on={schedule.on} label={`${SCHEDULE_WORDS[schedule.name]} on`} onChange={(on) => change({ on })} />
      </td>
      <td>
        <WhenEditor when={schedule.when} pending={set.pending} onSave={(when) => change({ when })}>
          {set.pending ? <span className="muted">Saving…</span> : saved && <span className="muted">Saved</span>}
        </WhenEditor>
        {set.error && <ErrorBox error={set.error} />}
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
      <td className="nowrap run">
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

/** A Schedule's `when`, like `6h`. */
export function EveryInput(props: { every: string; onEvery: (every: string) => void; onBlur?: () => void; invalid?: boolean }) {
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
      onBlur={props.onBlur}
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

/** Edited in place: saves on Enter or when the field is left. */
function WhenEditor(props: { when: Span; pending: boolean; onSave: (when: Span) => void; children?: ReactNode }) {
  const { when } = props;
  const [typed, setTyped] = useState(when);
  const [error, setError] = useState<string>();
  // Enter, then leaving the field, would send the same change twice.
  const sent = useRef<Span | undefined>(undefined);
  // A live `schedule_changed` may move `props.when` under the field.
  useEffect(() => {
    setTyped(when);
    setError(undefined);
  }, [when]);
  const save = () => {
    const next = typed.trim();
    const wrong = everyError(next);
    setError(wrong);
    if (wrong || next === when) return;
    if (props.pending && sent.current === next) return;
    sent.current = next;
    props.onSave(next);
  };
  return (
    <form
      className="when-editor"
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      <EveryInput
        every={typed}
        invalid={error !== undefined}
        onEvery={(next) => {
          setTyped(next);
          setError(undefined);
        }}
        onBlur={save}
      />
      {error ? <span className="field-error">{error}</span> : props.children}
    </form>
  );
}
