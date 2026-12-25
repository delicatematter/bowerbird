// The Tasks in progress, under the top menu while one runs, with a list that opens over the page;
// and the whole Task queue, a tab of Activity at any time.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ColumnTable, type Columns } from "./columns";
import { Bar, Empty, ErrorBox, Loading, toOperationError, useLoad, Waiting, When } from "./common";
import { Help } from "./help";
import { MoreOnScroll, usePagedList } from "./paged-list";
import { type LiveMessage, useNow } from "./live";
import { Link, useLocation } from "./router";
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
  const { path } = useLocation();
  // A Title followed from the list.
  useEffect(() => setOpen(false), [path]);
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
  return (
    <div className="task-bar">
      <div ref={bar} className="task-box">
        <button type="button" className="task-progress" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Bar held={ended / total} fetching={running.length / total} />
          <span className="task-count">
            {ended} / {total}
          </span>
          <span className="task-names">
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

/** `inProgress`: only what the bar counts. */
const useTasks = (inProgress: boolean) =>
  usePagedList<Task, TaskListOutput>({
    key: inProgress ? "task_list:in_progress" : "task_list",
    page: PAGE,
    read: (offset, limit) => call<TaskListOutput>("task_list", { offset, limit, in_progress: inProgress }),
    rereadOn: tasksChanged,
    idOf: (task) => task.id,
  });

function TaskMenu() {
  const box = useRef<HTMLDivElement>(null);
  const list = useTasks(true);
  if (!list.items) return null;
  return (
    <div ref={box} className="task-scroll">
      <TaskTable tasks={list.items} />
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}

/** Activity's Tasks tab: every Task, those that wait included. */
export function Tasks() {
  const list = useTasks(false);
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  return (
    <>
      {list.error && <ErrorBox error={list.error} />}
      {list.items.length === 0 ? <Empty title="No Tasks" /> : <TaskTable tasks={list.items} />}
      <MoreOnScroll list={list.scroll} />
    </>
  );
}

/** What it works on; its change; its state with its time and Cancel; when it last moved. State and When hold their longest time. */
const TASK_COLUMNS: Columns = { name: "tasks", widths: [null, "20%", "264px", "126px"] };

function TaskTable({ tasks }: { tasks: Task[] }) {
  return (
    <ColumnTable columns={TASK_COLUMNS} className="task-list stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Name</th>
          <th>Change</th>
          <th>State</th>
          <th className="num">When</th>
        </TableRow>
      </thead>
      <tbody>
        {tasks.map((task) => (
          <TaskRow key={task.id} task={task} />
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** A move's Task names its file too; the folder is the Title's. */
const fileOf = ({ file }: Task): string => (file == null ? "" : ` · ${file.slice(file.lastIndexOf("/") + 1)}`);
const nameOf = (task: Task): string => task.name + fileOf(task);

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
  // A scan's Task has a Media path instead.
  const titleId = "title_id" in task.change ? task.change.title_id : undefined;
  const tone = task.state === "running" ? "tone-primary" : "tone-info";
  return (
    <TableRow rowStyle="plain" opens={titleId !== undefined}>
      <td className={tone} title={nameOf(task)}>
        <span>
          {titleId === undefined ? task.name : <Link to={`/titles/${titleId}`}>{task.name}</Link>}
          {fileOf(task)}
        </span>
      </td>
      <td data-label="Change" className={tone} title={changeWords(task.change)}>{changeWords(task.change)}</td>
      <td data-label="State" className={task.state === "failed" ? "tone-primary" : tone}>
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
          </span>
          {why && <Help text={why} about={task.name} />}
          {task.state === "queued" && (
            <button type="button" className="task-cancel" onClick={cancel}>
              Cancel
            </button>
          )}
        </div>
      </td>
      <td data-label="When" className="tone-info nowrap num">
        <When at={task.ended_at ?? task.last_alive_at ?? task.queued_at} />
      </td>
    </TableRow>
  );
}
