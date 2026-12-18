// The Task queue's progress under the top menu (#2663): drawn only while a Task waits.
import { useState } from "react";
import { call } from "./api";
import { Bar, toOperationError, useLoad } from "./common";
import { Help } from "./help";
import type { LiveMessage } from "./live";
import type { Task, TaskChange, TaskListOutput, TaskState } from "./types";

const tasksChanged = (change: LiveMessage) => change.kind === "nudge" && change.nudge.name === "task";

const STATE_WORDS: Record<TaskState, string> = {
  queued: "Queued",
  running: "Running",
  done: "Done",
  failed: "Failed",
  canceled: "Canceled",
};

function changeWords(change: TaskChange): string {
  if (change.kind === "profile") return `Profile ${change.profile_id}`;
  if (change.kind === "move") return `Move to ${change.media_path_id}`;
  return "Remove";
}

export function TaskBar() {
  const run = useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1 }), tasksChanged);
  const [open, setOpen] = useState(false);
  if (run.status !== "ready") return null;
  const { queued, running, total } = run.value;
  const waiting = queued + (running ? 1 : 0);
  if (waiting === 0) return null;
  const ended = total - waiting;
  return (
    <div className="task-bar">
      <button type="button" className="task-progress" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Bar held={ended / total} fetching={running ? 1 / total : 0} />
        <span className="task-count">
          {ended} / {total}
        </span>
        {running && <span className="task-name">{running.name}</span>}
      </button>
      {open && <TaskTable />}
    </div>
  );
}

function TaskTable() {
  // #2673: paging past 500.
  const listed = useLoad("task_list:all", () => call<TaskListOutput>("task_list", { limit: 500 }), tasksChanged);
  if (listed.status !== "ready") return null;
  return (
    <table className="task-list">
      <tbody>
        {listed.value.items.map((task) => (
          <TaskRow key={task.id} task={task} />
        ))}
      </tbody>
    </table>
  );
}

function TaskRow({ task }: { task: Task }) {
  const [refused, setRefused] = useState<string>();
  const cancel = () =>
    call("task_cancel", { task_id: task.id }).then(
      () => setRefused(undefined),
      (error: unknown) => setRefused(toOperationError(error).message),
    );
  const why = task.reason ?? refused;
  return (
    <tr className={`task-${task.state}`}>
      <td>{task.name}</td>
      <td>{changeWords(task.change)}</td>
      <td>
        <span className="task-state">{STATE_WORDS[task.state]}</span>
        {why && <Help text={why} about={task.name} />}
      </td>
      <td>
        {task.state === "queued" && (
          <button type="button" onClick={cancel}>
            Cancel
          </button>
        )}
      </td>
    </tr>
  );
}
