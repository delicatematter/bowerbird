// One running Task under the top menu, with the list of those in progress, which opens over the page;
// and the whole Task queue, a tab of Activity at any time.
import { type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ColumnTable, type Columns, WHEN_WIDTH } from "./columns";
import { Empty, ErrorBox, Joined, Loading, toOperationError, useLoad, When, Why } from "./common";
import { type FreeText, readToday, shownError } from "./free-text";
import { FilterBar, MoreOnScroll, useListMenu, usePagedList } from "./paged-list";
import { configApplied, type LiveMessage, useNow } from "./live";
import { Progress } from "./progress";
import { Link, useLocation } from "./router";
import { useScanProgress } from "./scan";
import { TableRow } from "./table-row";
import { STATES } from "./states";
import { byDay, startsAt } from "./task-days";
import { stripOf } from "./task-strip";
import type { Task, TaskListOutput, TasksWaiting } from "./types";
import { ATTEMPT_OUTCOME_LABEL, CANCELING_LABEL, KEEP_LABEL, SEARCHING, TASK_WORDS, cancelAllWords, cancelTaskWords, changeWords, clockLabel, countOf, taskRefusalWords, untitledWords } from "./words";

/** A saved Automation ends the webhooks it no longer sends. */
const tasksChanged = (change: LiveMessage) => configApplied(change) || (change.kind === "nudge" && change.nudge.name === "task");

export const TASKS_PATH = "/activity?tab=tasks";

/** The run's counts. */
export const useTaskRun = () => useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1, without_background: true }), tasksChanged);

/** The Task `id` once it ended, null before. */
export const useEndedTask = (id: string | undefined) =>
  useLoad(
    `task_list:${id ?? "none"}`,
    async () => (id && (await call<TaskListOutput>("task_list", { id })).items.find((task) => task.ended_at)) || null,
    tasksChanged,
  );

export function TaskBar() {
  const run = useTaskRun();
  const scans = useScanProgress();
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
  const shown = stripOf(run.value.running, scans);
  if (!shown) return null;
  const { task, far } = shown;
  return (
    <div className="task-bar">
      <div ref={bar} className="task-box">
        <button type="button" className="task-strip" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Progress {...far} />
          <span className="task-name">{`${nameOf(task)} · ${task.searching ? SEARCHING : changeWords(task.change)}`}</span>
          <span className="task-chevron" aria-hidden="true" />
        </button>
        {open && <TaskMenu />}
      </div>
    </div>
  );
}

/** How many Tasks wait or run: every page's count of them. */
export const openTasks = ({ queued, running }: TaskListOutput): number => queued + running.length;

/** `in_progress`: only what the bar counts. */
const useTasks = (part: "in_progress" | "waiting" | "ended") =>
  usePagedList<Task, TaskListOutput>({
    key: `task_list:${part}`,
    page: 40,
    read: (offset, limit) => call<TaskListOutput>("task_list", { offset, limit, [part]: true, without_background: true }),
    rereadOn: tasksChanged,
    idOf: (task) => task.id,
  });

function TaskMenu() {
  const box = useRef<HTMLDivElement>(null);
  const list = useTasks("in_progress");
  if (!list.items) return null;
  return (
    <div ref={box} className="task-scroll">
      <TaskTable columns={TASK_COLUMNS} dim tasks={list.items} />
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}

/** Activity's Tasks tab: the queue, or the ended Tasks. */
export function Tasks() {
  const [shown, menu] = useListMenu("Tasks", [
    { label: "Queue", value: "queue" },
    { label: "Ended", value: "ended" },
  ]);
  return shown === "queue" ? <Queue menu={menu} /> : <Ended menu={menu} />;
}

/** The Tasks in progress, then those that wait by the day they start. */
function Queue({ menu }: { menu: ReactNode }) {
  const { items, last, error, scroll } = useTasks("waiting");
  const running = last?.running ?? [];
  return (
    <>
      <FilterBar>
        {menu}
        {last?.waiting && items && items.length > 0 && <WaitingLine waiting={last.waiting} />}
      </FilterBar>
      {error && <ErrorBox error={error} />}
      {!items && !error && <Loading />}
      {items && running.length + items.length === 0 && <Empty title="No tasks" />}
      <div className="task-days">
        {running.length > 0 && <RunningTasks tasks={running} />}
        {items && <WaitingDays tasks={items} under={running.length > 0} />}
      </div>
      <MoreOnScroll list={scroll} />
    </>
  );
}

function Ended({ menu }: { menu: ReactNode }) {
  const { items, error, scroll } = useTasks("ended");
  return (
    <>
      <FilterBar>{menu}</FilterBar>
      {error && <ErrorBox error={error} />}
      {!items && !error && <Loading />}
      {items && (items.length === 0 ? <Empty title="No ended tasks" /> : <TaskTable columns={ENDED_COLUMNS} tasks={items} />)}
      <MoreOnScroll list={scroll} />
    </>
  );
}

/** What waits, and Cancel all at the line's end. */
function WaitingLine({ waiting }: { waiting: TasksWaiting }) {
  const { titles, untitled, last, kinds } = waiting;
  const [first, ...rest]: ReactNode[] = [titles > 0 && countOf(titles, "title"), ...untitledWords(untitled), last != null && <>last <When at={last} due /></>].filter(Boolean);
  return (
    <>
      <span className="tone-info type-control">
        <Joined parts={[<>Waiting: {first}</>, ...rest]} />
      </span>
      <div className="head-actions">
        <ButtonSecondary
          confirm={{ title: cancelAllWords(waiting), text: kinds.includes("title.lookup") && "Look-ups start again in a day", action: "Cancel all", doing: CANCELING_LABEL, cancel: KEEP_LABEL }}
          onClick={() => call("task_cancel", { all: true })}
        >
          Cancel all
        </ButtonSecondary>
      </div>
    </>
  );
}

function RunningTasks({ tasks }: { tasks: Task[] }) {
  return (
    <ColumnTable columns={QUEUE_COLUMNS} className="task-list stack">
      <thead>
        <TableRow rowStyle="head">
          <th>In progress</th>
          <th>Change</th>
          <th>State</th>
          <th />
        </TableRow>
      </thead>
      <tbody>
        {tasks.map((task) => (
          <TableRow key={task.id} rowStyle="plain" opens={titleOf(task) !== undefined}>
            <TaskName task={task} />
            <TaskChange task={task} />
            <td data-label="State">{stateOf(task)}</td>
            <td />
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** One table for each day, its day as the first column's head. `under` the Tasks in progress, whose table names Change. */
function WaitingDays({ tasks, under }: { tasks: Task[]; under: boolean }) {
  const now = useNow();
  return byDay(tasks, now).map(({ day, tasks }, index) => (
    <ColumnTable key={day} columns={QUEUE_COLUMNS} className="task-list stack">
      <thead>
        <TableRow rowStyle="head">
          <th>{day}</th>
          <th>{index === 0 && !under && "Change"}</th>
          <th>{index === 0 && "Starts"}</th>
          <th />
        </TableRow>
      </thead>
      <tbody>
        {tasks.map((task) => (
          <WaitingRow key={task.id} task={task} now={now} />
        ))}
      </tbody>
    </ColumnTable>
  ));
}

const HOUR = 3_600_000;

function WaitingRow({ task, now }: { task: Task; now: number }) {
  const [refused, setRefused] = useState<FreeText>();
  const ask = async (name: "task_run" | "task_cancel") => {
    try {
      await call(name, { task_id: task.id });
      setRefused(undefined);
    } catch (error) {
      setRefused(shownError(toOperationError(error).message));
    }
    return undefined;
  };
  const at = startsAt(task, now);
  // One that may start already only goes before the rest.
  const run = at ? "Run now" : "Run next";
  // Its day is the table's head.
  const start = at && (Date.parse(at) - now < HOUR ? <When at={at} due /> : <time dateTime={at}>{clockLabel(at, Date.parse(at))}</time>);
  return (
    <TableRow rowStyle="plain" opens={titleOf(task) !== undefined}>
      <TaskName task={task} />
      {/* In the room of both, so the row keeps its height (rule 34). */}
      {refused ? (
        <td colSpan={2} className="tone-error" role="alert">
          {refused}
        </td>
      ) : (
        <>
          <TaskChange task={task} />
          <td data-label="Starts" className="tone-primary">
            <Joined parts={[task.waits && STATES.rate_limited.word, task.look_up && ATTEMPT_OUTCOME_LABEL[task.look_up], start ?? (!task.waits && TASK_WORDS.queued)].filter(Boolean)} />
          </td>
        </>
      )}
      <td className="row-actions">
        {/* Trackers that take no search now would hold it back all the same. */}
        <ButtonSecondary label={`${run}: ${task.name}`} off={task.run_now ? { text: "Next to start" } : task.waits ? { text: STATES.rate_limited.word } : undefined} ask={() => ask("task_run")}>
          {run}
        </ButtonSecondary>
        <ButtonSecondary label={`${cancelTaskWords(task.change)}: ${task.name}`} ask={() => ask("task_cancel")}>
          {cancelTaskWords(task.change)}
        </ButtonSecondary>
      </td>
    </TableRow>
  );
}

/** What it works on; its change; its state; when it last moved, in smaller text than [`WHEN_WIDTH`] is for. */
const TASK_COLUMNS: Columns = { name: "tasks", widths: [null, "20%", "238px", "152px"] };
/** Activity's: the last column holds When, or Run now and Cancel, so its tables line up. */
const QUEUE_COLUMNS: Columns = { name: "queue", widths: [null, "18%", "200px", "250px"] };
/** Ended ones: a wide State, since a reason can name files. */
const ENDED_COLUMNS: Columns = { name: "ended", widths: ["30%", "13%", null, WHEN_WIDTH] };

function TaskTable({ columns, dim, tasks }: { columns: Columns; dim?: boolean; tasks: Task[] }) {
  return (
    <ColumnTable columns={columns} className="task-list stack">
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
          <TaskRow key={task.id} task={task} dim={dim} />
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** A move's Task names its file too; the folder is the Title's. */
const fileOf = ({ file }: Task): string => (file == null ? "" : ` · ${file.slice(file.lastIndexOf("/") + 1)}`);
const nameOf = (task: Task): string => task.name + fileOf(task);

const stateOf = (task: Task): string => (task.searching ? SEARCHING : TASK_WORDS[task.state]);

/** None for a scan's Task, which has a Media path instead. */
const titleOf = (task: Task) => ("title_id" in task.change ? task.change.title_id : undefined);

/** A row's first two cells: what it works on, and its change. */
function TaskName({ task, tone = "tone-primary" }: { task: Task; tone?: string }) {
  const titleId = titleOf(task);
  return (
    <td className={tone} title={nameOf(task)}>
      <span>
        {titleId === undefined ? task.name : <Link to={`/titles/${titleId}`}>{task.name}</Link>}
        {fileOf(task)}
      </span>
    </td>
  );
}

function TaskChange({ task, tone = "tone-primary" }: { task: Task; tone?: string }) {
  return <td data-label="Change" className={tone} title={changeWords(task.change)}>{changeWords(task.change)}</td>;
}

/** `dim`: under the bar, where an ended Task steps back behind those that run. */
function TaskRow({ task, dim }: { task: Task; dim?: boolean }) {
  const tone = dim && task.state !== "running" ? "tone-info" : "tone-primary";
  return (
    <TableRow rowStyle="plain" opens={titleOf(task) !== undefined}>
      <TaskName task={task} tone={tone} />
      <TaskChange task={task} tone={tone} />
      <td data-label="State" className={task.state === "failed" ? "tone-primary" : tone}>
        {stateOf(task)}
        <Why>{task.reason && taskRefusalWords(readToday(task.reason))}</Why>
      </td>
      <td data-label="When" className={`${dim ? "tone-info" : "tone-primary"} nowrap num`}>
        <When at={task.ended_at ?? task.last_alive_at ?? task.queued_at} />
      </td>
    </TableRow>
  );
}
