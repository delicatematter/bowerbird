// The Tasks in progress, under the top menu while one runs, with a list that opens over the page;
// and the whole Task queue, a tab of Activity at any time.
import { type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ColumnTable, type Columns } from "./columns";
import { Empty, ErrorBox, Joined, Loading, toOperationError, useAction, useLoad, When } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { CountedReels } from "./film";
import { Help } from "./help";
import { MoreOnScroll, usePagedList } from "./paged-list";
import { type LiveMessage, useNow } from "./live";
import { ListHead } from "./page-head";
import { Link, useLocation } from "./router";
import { useScanProgress } from "./scan";
import { scanFar } from "./setup-arr";
import { TableRow } from "./table-row";
import { STATES } from "./states";
import { byDay, startsAt } from "./task-days";
import type { ScanProgress, Task, TaskListOutput, TasksWaiting } from "./types";
import { SEARCHING, TASK_WORDS, changeWords, clockLabel, countOf, shownError, taskRefusalWords } from "./words";

const tasksChanged = (change: LiveMessage) => change.kind === "nudge" && change.nudge.name === "task";

export const TASKS_PATH = "/activity?tab=tasks";

/** The run's counts, with its first Task. */
export const useTaskRun = () => useLoad("task_list:bar", () => call<TaskListOutput>("task_list", { limit: 1 }), tasksChanged);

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
  const { running } = run.value;
  if (running.length === 0) return null;
  return (
    <div className="task-bar">
      <div ref={bar} className="task-box">
        <button type="button" className="task-strip" aria-expanded={open} onClick={() => setOpen(!open)}>
          <span className="task-names">
            {running.map((task) => (
              <span key={task.id}>
                {nameOf(task)} · {stateOf(task)} <ScanFar at={scans.get(task.name)} task={task} />
              </span>
            ))}
          </span>
          <span className="task-chevron" aria-hidden="true" />
        </button>
        {open && <TaskMenu />}
      </div>
    </div>
  );
}

/** A scan alone says how far it is, once it listed its folders. */
function ScanFar({ task, at }: { task: Task; at?: ScanProgress }) {
  if (task.change.kind !== "media_path.scan" || at?.done == null || at.files === 0) return null;
  return <CountedReels {...scanFar(at.files, at.done)} />;
}

const PAGE = 200;

/** `inProgress`: only what the bar counts. */
const useTasks = (inProgress: boolean) =>
  usePagedList<Task, TaskListOutput>({
    key: inProgress ? "task_list:in_progress" : "task_list",
    page: PAGE,
    read: (offset, limit) => call<TaskListOutput>("task_list", { offset, limit, in_progress: inProgress, waiting: !inProgress }),
    rereadOn: tasksChanged,
    idOf: (task) => task.id,
  });

function TaskMenu() {
  const box = useRef<HTMLDivElement>(null);
  const list = useTasks(true);
  if (!list.items) return null;
  return (
    <div ref={box} className="task-scroll">
      <TaskTable columns={TASK_COLUMNS} dim tasks={list.items} />
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}

/** Activity's Tasks tab: the Tasks in progress, those that wait by the day they start, and the ended ones. */
export function Tasks() {
  const list = useTasks(false);
  if (!list.items) return list.error ? <ErrorBox error={list.error} /> : <Loading />;
  const running = list.items.filter((task) => task.state === "running");
  const queued = list.items.filter((task) => task.state === "queued");
  const ended = list.items.filter((task) => task.state !== "running" && task.state !== "queued");
  const waiting = list.last?.waiting;
  return (
    <>
      {list.error && <ErrorBox error={list.error} />}
      {list.items.length === 0 && <Empty title="No Tasks" />}
      {running.length > 0 && <Section title="In progress" tasks={running} />}
      {waiting && queued.length > 0 && (
        <>
          <WaitingHead waiting={waiting} />
          <WaitingDays tasks={queued} />
        </>
      )}
      {ended.length > 0 && <Section title="Ended" tasks={ended} />}
      <MoreOnScroll list={list.scroll} />
    </>
  );
}

function Section({ title, tasks }: { title: string; tasks: Task[] }) {
  return (
    <>
      <ListHead title={title} />
      <TaskTable columns={QUEUE_COLUMNS} tasks={tasks} />
    </>
  );
}

function WaitingHead({ waiting }: { waiting: TasksWaiting }) {
  const confirm = useConfirm();
  const action = useAction();
  const { titles, last, only_searches } = waiting;
  // Scans are of no Title.
  const parts: ReactNode[] = [titles > 0 && countOf(titles, "Title"), last != null && <>last <When at={last} due /></>].filter(Boolean);
  return (
    <>
      <ListHead
        title={<>Waiting <span className="muted"><Joined parts={parts} /></span></>}
        add={
          confirm.asking ? (
            <Confirm as="div" action="Cancel all" busy={action.pending} onConfirm={() => void action.run(() => call("task_cancel", { all: true }), confirm.done)} onBack={confirm.back}>
              {only_searches ? `Cancel the searches of ${countOf(titles, "Title")}?` : "Cancel every waiting Task?"}
            </Confirm>
          ) : (
            <ButtonSecondary ref={confirm.opener} onClick={() => confirm.ask(true)}>Cancel all</ButtonSecondary>
          )
        }
      />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** One table for each day, its day as the first column's head. */
function WaitingDays({ tasks }: { tasks: Task[] }) {
  const now = useNow();
  return (
    <div className="task-days">
      {byDay(tasks, now).map(({ day, tasks }, index) => (
        <ColumnTable key={day} columns={QUEUE_COLUMNS} className="task-list stack">
          <thead>
            <TableRow rowStyle="head">
              <th>{day}</th>
              <th>{index === 0 && "Change"}</th>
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
      ))}
    </div>
  );
}

const HOUR = 3_600_000;

function WaitingRow({ task, now }: { task: Task; now: number }) {
  const [refused, setRefused] = useState<string>();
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
            {task.waits ? <Joined parts={[STATES.rate_limited.word, start].filter(Boolean)} /> : (start ?? TASK_WORDS.queued)}
          </td>
        </>
      )}
      <td className="row-actions">
        {/* Trackers that take no search now would hold it back all the same. */}
        <ButtonSecondary label={`Run ${task.name} now`} disabled={!!task.waits || task.run_now} ask={() => ask("task_run")}>
          Run now
        </ButtonSecondary>
        <ButtonSecondary label={`Cancel ${task.name}`} ask={() => ask("task_cancel")}>
          Cancel
        </ButtonSecondary>
      </td>
    </TableRow>
  );
}

/** What it works on; its change; its state; when it last moved. */
const TASK_COLUMNS: Columns = { name: "tasks", widths: [null, "20%", "264px", "126px"] };
/** Activity's: the last column holds When, or Run now and Cancel, so its sections line up. */
const QUEUE_COLUMNS: Columns = { name: "queue", widths: [null, "20%", "180px", "210px"] };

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
        <div className="task-end">
          <span>{stateOf(task)}</span>
          {task.reason && <Help text={taskRefusalWords(task.reason)} about={task.name} />}
        </div>
      </td>
      <td data-label="When" className={`${dim ? "tone-info" : "tone-primary"} nowrap num`}>
        <When at={task.ended_at ?? task.last_alive_at ?? task.queued_at} />
      </td>
    </TableRow>
  );
}
