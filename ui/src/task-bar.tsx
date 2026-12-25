// The Task queue: its progress under the top menu, drawn only while a Task runs or may start now,
// and its list, which opens over the page from there and is a tab of Activity at any time.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { Bar, Empty, ErrorBox, Joined, Loading, toOperationError, useLoad, Waiting, When } from "./common";
import { Help } from "./help";
import { MoreOnScroll, usePagedList } from "./paged-list";
import { type LiveMessage, useNow } from "./live";
import { TableRow } from "./table-row";
import type { Task, TaskListOutput } from "./types";
import { SEARCHING, STARTS, TASK_WORDS, changeWords, shownError, taskRefusalWords } from "./words";

const tasksChanged = (change: LiveMessage) => change.kind === "nudge" && change.nudge.name === "task";

export const TASKS_PATH = "/activity?tab=tasks";

/** The run's counts, with its first Task. */
export const useTaskRun = () => useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1 }), tasksChanged);

export function TaskBar() {
  const run = useTaskRun();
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
  const { running, progress } = run.value;
  if (!progress) return null;
  const { ended, total } = progress;
  // With nothing running, the queue may only wait for its Trackers.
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
            {next?.waits && <Joined parts={[nameOf(next), <Waiting until={next.waits.until} />]} />}
            {running.map((task) => (
              <span key={task.id}>{[nameOf(task), task.searching && SEARCHING].filter(Boolean).join(" · ")}</span>
            ))}
          </span>
          <span className="task-chevron" aria-hidden="true" />
        </button>
        {open && <TaskMenu />}
      </div>
    </div>
  );
}

const PAGE = 200;

const useTasks = () =>
  usePagedList<Task, TaskListOutput>({
    key: "task_list",
    page: PAGE,
    read: (offset, limit) => call<TaskListOutput>("task_list", { offset, limit }),
    rereadOn: tasksChanged,
    idOf: (task) => task.id,
  });

function TaskMenu() {
  const box = useRef<HTMLDivElement>(null);
  const list = useTasks();
  if (!list.items) return null;
  return (
    <div ref={box} className="task-scroll">
      <TaskTable tasks={list.items} />
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}

/** Activity's Tasks tab: the same list, there also while every Task waits for its time. */
export function Tasks() {
  const list = useTasks();
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  return (
    <>
      {list.error && <ErrorBox error={list.error} />}
      {list.items.length === 0 ? <Empty title="No Tasks" /> : <TaskTable tasks={list.items} />}
      <MoreOnScroll list={list.scroll} />
    </>
  );
}

function TaskTable({ tasks }: { tasks: Task[] }) {
  return (
    <table className="task-list stack">
      <tbody>
        {tasks.map((task) => (
          <TaskRow key={task.id} task={task} />
        ))}
      </tbody>
    </table>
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
  const why = task.reason ? taskRefusalWords(task.reason) : refused;
  const now = useNow();
  // Its time passed, it is queued as any other.
  const startsAt = task.state === "queued" && task.not_before && Date.parse(task.not_before) > now ? task.not_before : undefined;
  const tone = task.state === "running" ? "tone-primary" : "tone-info";
  return (
    <TableRow rowStyle="plain">
      <td className={tone} title={nameOf(task)}>{nameOf(task)}</td>
      <td className={tone} title={changeWords(task.change)}>{changeWords(task.change)}</td>
      <td className={task.state === "failed" ? "tone-primary" : tone}>
        <div className="task-end">
          <span>
            {task.waits ? (
              <Waiting until={task.waits.until} />
            ) : startsAt ? (
              <>
                {STARTS} <When at={startsAt} due />
              </>
            ) : task.searching ? (
              SEARCHING
            ) : (
              TASK_WORDS[task.state]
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
