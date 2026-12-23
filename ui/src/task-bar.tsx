// The Task queue's progress under the top menu: drawn only while a Task waits.
// Its list opens over the page, so nothing under it moves.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { Bar, Joined, toOperationError, useLoad, Waiting, When } from "./common";
import { Help } from "./help";
import { MoreOnScroll, usePagedList } from "./paged-list";
import type { LiveMessage } from "./live";
import { TableRow } from "./table-row";
import type { Task, TaskListOutput } from "./types";
import { SEARCHING, TASK_WORDS, changeWords, shownError } from "./words";

const tasksChanged = (change: LiveMessage) => change.kind === "nudge" && change.nudge.name === "task";

export function TaskBar() {
  const run = useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1 }), tasksChanged);
  const [open, setOpen] = useState(false);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    // A row's `?` tip takes its own Escape first (help.tsx stops it).
    const escape = (event: KeyboardEvent) => event.key === "Escape" && setOpen(false);
    // Focus too: `/` opens the search results where the list hangs.
    const away = (event: Event) => {
      if (!bar.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("keydown", escape);
    document.addEventListener("pointerdown", away);
    document.addEventListener("focusin", away);
    return () => {
      document.removeEventListener("keydown", escape);
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("focusin", away);
    };
  }, [open]);
  if (run.status !== "ready") return null;
  const { queued, running, total } = run.value;
  const waiting = queued + running.length;
  if (waiting === 0) return null;
  const ended = total - waiting;
  // With nothing running, the queue may only wait for its Trackers or its time.
  const next = running.length === 0 ? run.value.items[0] : undefined;
  return (
    <div className="task-bar">
      <div ref={bar} className="task-box">
        <button type="button" className="task-progress" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Bar held={ended / total} fetching={running.length / total} />
          <span className="task-count">
            {ended} / {total}
          </span>
          <span className="task-names">
            {next?.waits ? <Joined parts={[nameOf(next), <Waiting until={next.waits.until} />]} /> : next?.not_before && <Joined parts={[nameOf(next), <When at={next.not_before} due />]} />}
            {running.map((task) => (
              <span key={task.id}>{[nameOf(task), task.searching && SEARCHING].filter(Boolean).join(" · ")}</span>
            ))}
          </span>
          <span className="task-chevron" aria-hidden="true" />
        </button>
        {open && <TaskTable />}
      </div>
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

/** A move's Task names its file too; the folder is the Title's. */
function nameOf({ name, file }: Task): string {
  return file == null ? name : `${name} · ${file.slice(file.lastIndexOf("/") + 1)}`;
}

function TaskRow({ task }: { task: Task }) {
  const [refused, setRefused] = useState<string>();
  const cancel = () =>
    call("task_cancel", { task_id: task.id }).then(
      () => setRefused(undefined),
      (error: unknown) => setRefused(shownError(toOperationError(error).message)),
    );
  const why = shownError(task.reason) ?? refused;
  const tone = task.state === "running" ? "tone-primary" : "tone-info";
  return (
    <TableRow rowStyle="plain">
      <td className={tone} title={nameOf(task)}>{nameOf(task)}</td>
      <td className={tone} title={changeWords(task.change)}>{changeWords(task.change)}</td>
      <td className={task.state === "failed" ? "tone-primary" : tone}>
        <div className="task-end">
          <span>
            {task.waits ? <Waiting until={task.waits.until} /> : task.searching ? SEARCHING : TASK_WORDS[task.state]}
            {task.state === "queued" && !task.waits && task.not_before && (
              <>
                {" · "}
                <When at={task.not_before} due />
              </>
            )}
            {task.state === "running" && task.last_alive_at && (
              <span className="task-alive">
                {" · "}
                <When at={task.last_alive_at} />
              </span>
            )}
          </span>
          {why && <Help text={why} about={task.name} />}
          {task.state === "queued" && (
            <button type="button" className="task-cancel" onClick={cancel}>
              Cancel
            </button>
          )}
        </div>
      </td>
    </TableRow>
  );
}
