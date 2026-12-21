// The Task queue's progress under the top menu (#2663): drawn only while a Task waits.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { Bar, toOperationError, useLoad, When } from "./common";
import { Help } from "./help";
import { MoreOnScroll, usePagedList } from "./paged-list";
import type { LiveMessage } from "./live";
import type { Task, TaskChange, TaskListOutput } from "./types";
import { SEARCHING, TASK_WORDS, shownError } from "./words";

const tasksChanged = (change: LiveMessage) => change.kind === "nudge" && change.nudge.name === "task";


function changeWords(change: TaskChange): string {
  switch (change.kind) {
    case "title.set_profile":
      return `Profile ${change.profile_id}`;
    case "title.set_locked":
      return change.locked ? "Lock" : "Unlock";
    case "file.move":
      return `Move to ${change.media_path_id}`;
    case "title.remove":
      return "Remove";
    case "file.replace":
      return "Replace";
    case "file.ignore":
      return change.ignored ? "Ignore" : "Unignore";
    case "title.refresh":
      return "Refresh";
    case "title.search":
      return "Search";
    case "media_path.scan":
      return "Scan";
  }
}

export function TaskBar() {
  const run = useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1 }), tasksChanged);
  const [open, setOpen] = useState(false);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    // A row's `?` tip takes its own Escape first (help.tsx stops it).
    const escape = (event: KeyboardEvent) => event.key === "Escape" && setOpen(false);
    const away = (event: PointerEvent) => {
      if (!bar.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("keydown", escape);
    document.addEventListener("pointerdown", away);
    return () => {
      document.removeEventListener("keydown", escape);
      document.removeEventListener("pointerdown", away);
    };
  }, [open]);
  if (run.status !== "ready") return null;
  const { queued, running, total } = run.value;
  const waiting = queued + running.length;
  if (waiting === 0) return null;
  const ended = total - waiting;
  return (
    <div ref={bar} className="task-bar">
      <button type="button" className="task-progress" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Bar held={ended / total} fetching={running.length / total} />
        <span className="task-count">
          {ended} / {total}
        </span>
        {running.map((task) => (
          <span key={task.id} className="task-name">
            {[task.name, fileOf(task), task.searching && SEARCHING].filter(Boolean).join(" · ")}
          </span>
        ))}
        <span className="task-chevron" aria-hidden="true" />
      </button>
      {open && <TaskTable />}
    </div>
  );
}

const PAGE = 200;

function TaskTable() {
  const box = useRef<HTMLDivElement>(null);
  const list = usePagedList<Task, TaskListOutput>({
    key: "task_list",
    page: PAGE,
    read: (offset, limit) => call<TaskListOutput>("task_list", { offset, limit }),
    rereadOn: tasksChanged,
    idOf: (task) => task.id,
  });
  if (!list.items) return null;
  return (
    <div ref={box} className="task-scroll">
      <table className="task-list">
        <tbody>
          {list.items.map((task) => (
            <TaskRow key={task.id} task={task} />
          ))}
        </tbody>
      </table>
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}

/** A move's Task names its file; the folder is the Title's. */
function fileOf(task: Task): string | undefined {
  const path = task.file;
  return path == null ? undefined : path.slice(path.lastIndexOf("/") + 1);
}

function TaskRow({ task }: { task: Task }) {
  const [refused, setRefused] = useState<string>();
  const cancel = () =>
    call("task_cancel", { task_id: task.id }).then(
      () => setRefused(undefined),
      (error: unknown) => setRefused(toOperationError(error).message),
    );
  const why = shownError(task.reason) ?? refused;
  return (
    <tr className={`task-${task.state}`}>
      <td>{task.name}</td>
      <td>{changeWords(task.change)}</td>
      <td className="task-file">{fileOf(task)}</td>
      <td>
        <span className="task-state">{task.searching ? SEARCHING : TASK_WORDS[task.state]}</span>
        {task.state === "running" && task.last_alive_at && (
          <span className="task-alive">
            {" · "}
            <When at={task.last_alive_at} />
          </span>
        )}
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
