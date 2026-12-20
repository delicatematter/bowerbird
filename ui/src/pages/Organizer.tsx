// The Library page's Organize mode (#2660, #2758): the Library's rows as one table, marked for a new Profile, Locked,
// a move or a removal. Nothing changes until Apply, which queues every mark as one list of Tasks; the top menu's bar
// shows them run.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type MouseEvent as ReactMouseEvent, type ReactNode, type RefObject, type SetStateAction, type UIEvent } from "react";
import { call } from "../api";
import { Bin } from "../bin";
import { ErrorBox, KindMark, Loading, announceChange, toOperationError, useAction, useChoices, useLoad, useMediaPaths } from "../common";
import { Confirm } from "../confirm";
import { Help } from "../help";
import { HINTS } from "../hints";
import { Modal } from "../modal";
import { useSettings } from "./SettingsBlocks";
import {
  applyWords,
  changesOf,
  fileMarked,
  filesOf,
  footerOf,
  lockMarked,
  marked,
  offTarget,
  planOf,
  queued,
  removeMarked,
  targetSide,
  tidied,
  titlesOf,
  type FileMark,
  type Marks,
  type Pair,
  type Plan,
} from "../organizer";
import { liveFindings } from "../library-filter";
import type { AddedChange, LibraryScanOutput, ListedTitle, MediaFileId, OperationError, Task, TaskAdded, TaskAddOutput, TaskListOutput, TitleId, TitleTasks } from "../types";
import { HDR_SHORT, RUNNING_LABEL, TASK_WORDS, countOf, dotJoined, errorWords, findingWords, removalFilesWords, rateLabel, sizeLabel, watchedLabel, nameAndYear, withoutYear } from "../words";

const KEYS = [
  ["↑ ↓", "Move"],
  ["Shift ↑ ↓", "Pick a range"],
  ["Space", "Pick"],
  ["⌘A", "Pick all shown"],
  ["Esc", "Unpick"],
  ["Click a Title", "Pick; Shift a range, ⌘ one more"],
];

/** A column: its CSS width, the least it takes in px, and whether it stays in place as the list scrolls sideways. */
type Sized = { width: string; min: number; pinned?: boolean };
type Column =
  | (Sized & { key: "kind" | "title" | "locked" | "resolution" | "hdr" | "size" | "target" | "watched" | "remove" })
  | (Sized & { key: "profile" | "mediaPath"; values: string[] });

/** Row and column sizes in px: the product's list row, and a dot in its column. The head row's 36px is in style.css. */
const ROW = 40;
/** An open row's file lines, each one row tall, and the room around them. */
const FILE_LINE = 32;
const OPEN_PAD = 16;
const DOT = 32;
const BOX_MIN = 60;

const trackOf = (values: string[]) => values.length * DOT;

function columnsOf(profiles: string[], mediaPaths: string[], watching: boolean): Column[] {
  const box = (values: string[]) => ({ width: values.length > 0 ? `minmax(${BOX_MIN}px, ${trackOf(values)}px)` : "0px", min: values.length > 0 ? BOX_MIN : 0 });
  return [
    { key: "kind", width: "64px", min: 64, pinned: true },
    { key: "title", width: "minmax(260px, 1fr)", min: 260, pinned: true },
    { key: "profile", values: profiles, ...box(profiles) },
    { key: "mediaPath", values: mediaPaths, ...box(mediaPaths) },
    { key: "locked", width: "72px", min: 72 },
    { key: "resolution", width: "84px", min: 84 },
    { key: "hdr", width: "104px", min: 104 },
    { key: "size", width: "80px", min: 80 },
    { key: "target", width: "80px", min: 80 },
    ...(watching ? [{ key: "watched" as const, width: "148px", min: 148 }] : []),
    { key: "remove", width: "72px", min: 72 },
  ];
}

/** Where pinned column `index` sits: the widths of the pinned columns before it. */
const pinnedLeft = (columns: Column[], index: number): CSSProperties =>
  ({ "--org-left": `${columns.slice(0, index).reduce((sum, column) => sum + (column.pinned ? column.min : 0), 0)}px` }) as CSSProperties;

const HEADS: Record<Column["key"], string> = {
  kind: "Kind",
  title: "Title",
  profile: "Profile",
  mediaPath: "Media path",
  locked: "Locked",
  resolution: "Res",
  hdr: "HDR",
  size: "Size",
  target: "Target",
  watched: "Watched",
  remove: "Remove",
};

/** The removal column's word: Delete while a removal deletes its files (`engine.delete_removed_files`). */
const removeWord = (deleting: boolean) => (deleting ? "Delete" : "Remove");


const startsGroup = (columns: Column[], index: number) =>
  index > 0 && ["profile", "mediaPath", "locked", "resolution", "remove"].includes(columns[index].key);

/** The row grid; the list scrolls as a whole below the width its columns need at their least. */
const gridOf = (columns: Column[]): CSSProperties =>
  ({ "--org-cols": columns.map((column) => column.width).join(" "), "--org-width": `${columns.reduce((sum, column) => sum + column.min, 0)}px` }) as CSSProperties;

/** The rows of `count` that the scroll box shows, with `spare` more each way, redrawn as it scrolls or resizes. */
function useShownRows(box: RefObject<HTMLElement | null>, count: number, spare = 12): [number, number] {
  const [view, setView] = useState({ top: 0, height: 900 });
  useEffect(() => {
    const element = box.current;
    if (!element) return;
    let frame = 0;
    const read = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setView({ top: element.scrollTop, height: element.clientHeight || 900 }));
    };
    read();
    element.addEventListener("scroll", read, { passive: true });
    window.addEventListener("resize", read);
    return () => {
      cancelAnimationFrame(frame);
      element.removeEventListener("scroll", read);
      window.removeEventListener("resize", read);
    };
  }, [box]);
  return [Math.max(0, Math.floor(view.top / ROW) - spare), Math.min(count, Math.ceil((view.top + view.height) / ROW) + spare)];
}

/** A box scrolls by itself; its head and every row's copy keep the same place. */
type Sideways = (which: "profile" | "mediaPath") => { "data-box": string; ref: (element: HTMLDivElement | null) => void; onScroll: (event: UIEvent<HTMLDivElement>) => void };

/** The Library's marks, kept by the page so they outlive Organize turned off. */
export type MarksState = [Marks, Dispatch<SetStateAction<Marks>>];

/**
 * `shown`, the rows the Library's filters and sort keep, drawn as the Organizer's table. Marks, the plan and the footer
 * read every held Title in `rows`, so a mark on a row the filters hide still counts. `bar` draws the Library's toolbar
 * with Apply at its end.
 */
export function Organizer(props: {
  rows: ListedTitle[];
  shown: ListedTitle[];
  watching: boolean;
  marks: MarksState;
  bar: (actions: ReactNode) => ReactNode;
  /** After Run Doctor queued its scans: the list sorts findings first. */
  onDoctor: () => void;
}) {
  const choices = useChoices();
  const mediaPaths = useMediaPaths();
  const settings = useSettings();
  const tasks = useLoad(
    "task_list:organizer",
    () => call<TaskListOutput>("task_list", { limit: 1, titles: true }),
    (change) => change.kind === "nudge" && change.nudge.name === "task",
  );
  const failed = [choices, mediaPaths].find((loaded) => loaded.status === "failed");
  if (choices.status !== "ready" || mediaPaths.status !== "ready") {
    return (
      <>
        {props.bar(null)}
        {failed?.status === "failed" ? <ErrorBox error={failed.error} /> : <Loading />}
      </>
    );
  }
  return (
    <Board
      rows={props.rows}
      shown={props.shown}
      marks={props.marks}
      watching={props.watching}
      deleting={settings.status === "ready" && deletesFiles(settings.value)}
      bar={props.bar}
      onDoctor={props.onDoctor}
      profiles={choices.value.profiles.map((profile) => ({ id: profile.id, tolerance: parseFloat(profile.tolerance) || 0 }))}
      pathIds={mediaPaths.value.media_paths.map((path) => path.media_path_id)}
      tasks={tasks.status === "ready" ? tasks.value.titles : []}
      running={tasks.status === "ready" ? tasks.value.running : NONE_RUNNING}
    />
  );
}

/** Whether `engine.delete_removed_files` is on in a `settings_get` answer. */
function deletesFiles(settings: { values: Record<string, unknown> }): boolean {
  const engine = settings.values.engine as { delete_removed_files?: unknown } | undefined;
  return engine?.delete_removed_files === true;
}

const NONE_RUNNING: Task[] = [];

type RowWord = { word: string; why: string | null };

/** A Title's Tasks of the run as its row says them: Failed when any failed, else done of all, one Task by its state; none once all are done. */
function taskSaid(counts: TitleTasks, running: Task[]): RowWord | undefined {
  if (counts.failed > 0) return { word: TASK_WORDS.failed, why: counts.reason };
  if (counts.done >= counts.tasks) return undefined;
  if (counts.tasks > 1) return { word: `${counts.done} / ${counts.tasks}`, why: null };
  const runs = running.some((task) => "title_id" in task.change && task.change.title_id === counts.title_id);
  return { word: TASK_WORDS[runs ? "running" : "queued"], why: null };
}

function Board(props: {
  rows: ListedTitle[];
  shown: ListedTitle[];
  marks: MarksState;
  watching: boolean;
  deleting: boolean;
  bar: (actions: ReactNode) => ReactNode;
  onDoctor: () => void;
  profiles: { id: string; tolerance: number }[];
  pathIds: string[];
  tasks: TitleTasks[];
  running: Task[];
}) {
  const { rows, shown, profiles, pathIds, tasks, running, watching, deleting } = props;
  const [marks, setMarks] = props.marks;
  // The Tuner's order: by id.
  const profileIds = useMemo(() => profiles.map((profile) => profile.id).sort(), [profiles]);
  const byId = useMemo(() => new Map(rows.map((row) => [row.title.id, row])), [rows]);
  const tolerance = (id: string | null) => profiles.find((profile) => profile.id === id)?.tolerance ?? 0;

  // A done change drops its mark: the re-read Title already holds what was marked.
  useEffect(() => setMarks((before) => tidied(before, byId)), [byId, setMarks]);

  const [picked, setPicked] = useState<Set<TitleId>>(new Set());
  const [focus, setFocus] = useState(0);
  // The focused row is outlined only while the keys move it; a click leaves nothing behind.
  const [keyed, setKeyed] = useState(false);
  const anchor = useRef(-1);
  // A refusal shows until its row's mark changes.
  const [refused, setRefused] = useState<Map<TitleId, { why: string; mark: string }>>(new Map());
  const refusal = (id: TitleId) => {
    const kept = refused.get(id);
    return kept && kept.mark === JSON.stringify(marks[id] ?? {}) ? kept.why : undefined;
  };
  const [planning, setPlanning] = useState(false);
  // The one row whose files are listed under it (#2928).
  const [opened, setOpened] = useState<TitleId>();

  const plan = useMemo(() => planOf(marks, rows), [marks, rows]);
  const footer = useMemo(() => footerOf(rows, marks, profileIds, pathIds, deleting), [rows, marks, profileIds, pathIds, deleting]);
  const taskOf = useMemo(() => new Map(tasks.map((counts) => [counts.title_id, taskSaid(counts, running)])), [tasks, running]);

  const columns = useMemo(() => columnsOf(profileIds, pathIds, watching), [profileIds, pathIds, watching]);
  const box = useRef<HTMLDivElement>(null);
  const heads = useRef<HTMLDivElement>(null);
  const place = useRef({ profile: 0, mediaPath: 0 });
  const band = useRef<HTMLDivElement>(null);
  const bandHeight = useBandHeight(band, [...profileIds, ...pathIds]);
  // Built once, so React keeps each box's ref instead of re-attaching it every render.
  const sideways: Sideways = useMemo(() => {
    const of = (which: "profile" | "mediaPath") => ({
      "data-box": which,
      ref: (element: HTMLDivElement | null) => {
        if (element) element.scrollLeft = place.current[which];
      },
      onScroll: (event: UIEvent<HTMLDivElement>) => {
        const left = event.currentTarget.scrollLeft;
        if (place.current[which] === left) return;
        place.current[which] = left;
        heads.current?.style.setProperty(`--shift-${which}`, `${left}px`);
        for (const other of box.current?.querySelectorAll<HTMLElement>(`[data-box="${which}"]`) ?? []) {
          if (other.scrollLeft !== left) other.scrollLeft = left;
        }
      },
    });
    const both = { profile: of("profile"), mediaPath: of("mediaPath") };
    return (which) => both[which];
  }, []);
  const openAt = opened === undefined ? -1 : shown.findIndex((row) => row.title.id === opened);
  const openHeight = openAt < 0 ? 0 : filesOf(shown[openAt]).length * FILE_LINE + OPEN_PAD;
  const topOf = (index: number) => index * ROW + (openAt >= 0 && index > openAt ? openHeight : 0);
  const [first, last] = useShownRows(box, shown.length);
  useEffect(() => box.current?.focus({ preventScroll: true }), []);

  const at = Math.min(focus, Math.max(0, shown.length - 1));
  const chosen = (index: number): ListedTitle[] => {
    const row = shown[index];
    if (!row) return [];
    return picked.has(row.title.id) ? rows.filter((r) => picked.has(r.title.id)) : [row];
  };

  const moveTo = (index: number) => {
    const next = Math.max(0, Math.min(shown.length - 1, index));
    setFocus(next);
    const element = box.current;
    if (!element) return;
    const top = topOf(next);
    const head = heads.current?.offsetHeight ?? 0;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + ROW + head > element.scrollTop + element.clientHeight) element.scrollTop = top + ROW + head - element.clientHeight;
  };
  const pickRange = (from: number, to: number, keep: Set<TitleId>) => {
    const next = new Set(keep);
    for (let i = Math.min(from, to); i <= Math.max(from, to); i++) if (shown[i]) next.add(shown[i].title.id);
    return next;
  };

  // The keys work as soon as the page draws, wherever focus is but in a field or a dialog.
  const keys = useRef<(event: KeyboardEvent) => void>(() => {});
  keys.current = (event) => {
    if (planning) return;
    const where = event.target as HTMLElement | null;
    if (where?.closest?.("input, select, textarea, button, [role=dialog]")) return;
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "a") {
      event.preventDefault();
      setPicked(new Set(shown.map((row) => row.title.id)));
      return;
    }
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setKeyed(true);
      const next = Math.max(0, Math.min(shown.length - 1, at + (event.key === "ArrowDown" ? 1 : -1)));
      if (event.shiftKey) {
        if (anchor.current < 0) anchor.current = at;
        setPicked(pickRange(anchor.current, next, new Set()));
      }
      moveTo(next);
      return;
    }
    if (event.key === "Escape") {
      setPicked(new Set());
      return;
    }
    const row = shown[at];
    if (!row) return;
    if (event.key === " ") {
      event.preventDefault();
      setKeyed(true);
      const next = new Set(picked);
      if (next.has(row.title.id)) next.delete(row.title.id);
      else next.add(row.title.id);
      anchor.current = at;
      setPicked(next);
      return;
    }
  };
  useEffect(() => {
    const listen = (event: KeyboardEvent) => keys.current(event);
    window.addEventListener("keydown", listen);
    return () => window.removeEventListener("keydown", listen);
  }, []);

  const onClick = (event: ReactMouseEvent) => {
    const element = event.target as HTMLElement;
    const rowElement = element.closest<HTMLElement>("[data-row]");
    if (!rowElement) return;
    const index = Number(rowElement.dataset.row);
    const row = shown[index];
    if (!row) return;
    box.current?.focus({ preventScroll: true });
    if (element.closest("[data-open]")) {
      setOpened(opened === row.title.id ? undefined : row.title.id);
      return;
    }
    setKeyed(false);
    const cell = element.closest<HTMLElement>("[data-mark]");
    if (cell && !(event.metaKey || event.ctrlKey || event.shiftKey)) {
      const rowsMarked = chosen(index);
      if (!picked.has(row.title.id)) setPicked(new Set());
      const field = cell.dataset.mark;
      if (field === "remove") setMarks(removeMarked(marks, rowsMarked));
      else if (field === "locked") setMarks(lockMarked(marks, rowsMarked, row));
      else if (field === "profile" || field === "mediaPath") setMarks(marked(marks, rowsMarked, field, cell.dataset.value ?? ""));
      setFocus(index);
      return;
    }
    if (event.shiftKey && anchor.current >= 0) {
      setPicked(pickRange(anchor.current, index, picked));
    } else if (event.metaKey || event.ctrlKey) {
      const next = new Set(picked);
      if (next.has(row.title.id)) next.delete(row.title.id);
      else next.add(row.title.id);
      anchor.current = index;
      setPicked(next);
    } else {
      const only = picked.size === 1 && picked.has(row.title.id);
      setPicked(only ? new Set() : new Set([row.title.id]));
      anchor.current = index;
    }
    setFocus(index);
  };
  // A Ctrl-click on a Mac opens the context menu: taken as the click that adds to the picks.
  const onContextMenu = (event: ReactMouseEvent) => {
    if (!event.ctrlKey) return;
    event.preventDefault();
    onClick(event);
  };

  const words = applyWords(plan);
  const pickedCount = picked.size;
  const grid = gridOf(columns);

  return (
    <>
      {props.bar(
        <>
          <span className="organizer-picks">
            <span className="organizer-count">
              <b>{shown.length}</b> shown
            </span>
            <span className="organizer-count">
              <b>{pickedCount}</b> picked
            </span>
            <button type="button" className="link" onClick={() => setPicked(new Set(shown.map((row) => row.title.id)))}>
              Pick all
            </button>
            <button type="button" className="link" disabled={pickedCount === 0} onClick={() => setPicked(new Set())}>
              Unpick
            </button>
            <Help about="Keys" text={<KeyList />} />
          </span>
          <RunDoctor onRan={props.onDoctor} />
          <button type="button" disabled={Object.keys(marks).length === 0} onClick={() => setMarks({})}>
            Unmark all
          </button>
          <button type="button" className="primary organizer-apply" disabled={!words} onClick={() => setPlanning(true)}>
            {words ? `Apply · ${words}` : "Apply"}
          </button>
        </>,
      )}
      <div className="organizer-card">
        <div className="organizer-scroll" ref={box} tabIndex={0} aria-label="Titles" onClick={onClick} onContextMenu={onContextMenu}>
          <div className="organizer-top" ref={heads} style={grid}>
            <div className="organizer-band" ref={band} style={{ height: bandHeight }}>
              {columns.map((column, index) => (
                <Band key={column.key} column={column} index={index} columns={columns} />
              ))}
            </div>
            <div className="organizer-row organizer-head">
              {columns.map((column, index) => (
                <Head
                  key={column.key}
                  column={column}
                  index={index}
                  columns={columns}
                  sideways={sideways}
                  deleting={deleting}
                />
              ))}
            </div>
          </div>
          <div className="organizer-body" style={{ height: shown.length * ROW + openHeight }}>
            {shown.slice(first, last).map((row, offset) => {
              const index = first + offset;
              const mark = marks[row.title.id] ?? {};
              const classes = [
                "organizer-row",
                liveFindings(row).length > 0 ? "organizer-finding" : "",
                mark.remove ? "marked-remove" : "",
                picked.has(row.title.id) ? "organizer-picked" : "",
                keyed && index === at ? "organizer-focus" : "",
                index % 2 === 1 ? "organizer-odd" : "",
              ];
              const open = index === openAt;
              return [
                <div key={row.title.id} className={classes.filter(Boolean).join(" ")} data-row={index} style={{ ...grid, top: topOf(index) }}>
                  {columns.map((column, i) => (
                    <Cell
                      key={column.key}
                      sideways={sideways}
                      column={column}
                      index={i}
                      columns={columns}
                      deleting={deleting}
                      row={row}
                      mark={mark}
                      tolerance={tolerance(row.title.profile_id)}
                      task={taskOf.get(row.title.id)}
                      refused={refusal(row.title.id)}
                      open={open}
                    />
                  ))}
                </div>,
                open && (
                  <Opened
                    key={`${row.title.id}:files`}
                    row={row}
                    top={topOf(index) + ROW}
                    height={openHeight}
                    marks={mark.files ?? {}}
                    onMark={(file, to) => setMarks(fileMarked(marks, row, file, to))}
                  />
                ),
              ];
            })}
          </div>
        </div>
        <Foot footer={footer} />
      </div>
      {planning && (
        <ApplyList
          plan={plan}
          deleting={deleting}
          onClose={() => setPlanning(false)}
          onQueued={(answer, changes) => {
            const titles = titlesOf(plan);
            const left = queued(marks, changes, titles, answer.items);
            const why = new Map<TitleId, string>();
            answer.items.forEach((item, i) => {
              const id = titles[i];
              if (item.refused && id) why.set(id, why.has(id) ? `${why.get(id)}; ${item.refused}` : item.refused);
            });
            setMarks(left);
            setRefused(new Map([...why].map(([id, text]) => [id, { why: text, mark: JSON.stringify(left[id] ?? {}) }])));
            setPlanning(false);
            announceChange();
          }}
        />
      )}
    </>
  );
}

function KeyList() {
  return (
    <span className="organizer-keys">
      {KEYS.map(([key, does]) => (
        <span key={key}>
          <kbd>{key}</kbd> {does}
        </span>
      ))}
    </span>
  );
}

function Head(props: {
  column: Column;
  index: number;
  columns: Column[];
  sideways: Sideways;
  deleting: boolean;
}) {
  const { column, index, columns, sideways, deleting } = props;
  const classes = [column.pinned ? "organizer-pin" : "", startsGroup(columns, index) ? "organizer-group" : ""];
  const style = column.pinned ? pinnedLeft(columns, index) : undefined;
  if (column.key === "profile" || column.key === "mediaPath") {
    return (
      <div className={[...classes, "organizer-box"].join(" ")} {...sideways(column.key)}>
        <span className="organizer-group-name">{HEADS[column.key]}</span>
        <div className="organizer-track" style={{ width: trackOf(column.values) }} />
      </div>
    );
  }
  const right = ["size", "target"].includes(column.key);
  const hover = HINTS[column.key === "remove" && deleting ? "organizer.delete" : `organizer.${column.key}`];
  return (
    <div className={[...classes, right ? "organizer-right" : ""].join(" ")} style={style} title={hover}>
      <span>{column.key === "remove" ? removeWord(deleting) : HEADS[column.key]}</span>
    </div>
  );
}

/**
 * The names band over the head (#2941): each Profile or Media path name slanted over its dots, in a band only as tall
 * as the longest needs. The names follow their box's sideways scroll through `--shift`, set by `useBandShift`, as a
 * scrolling box would clip the slanted tails.
 */
function Band({ column, index, columns }: { column: Column; index: number; columns: Column[] }) {
  if (column.key !== "profile" && column.key !== "mediaPath") {
    return <div className={column.pinned ? "organizer-pin" : undefined} style={column.pinned ? pinnedLeft(columns, index) : undefined} />;
  }
  return (
    <div className="organizer-names">
      <div className="organizer-track" style={{ width: trackOf(column.values), translate: `calc(-1 * var(--shift-${column.key}, 0px)) 0` }}>
        {column.values.map((value) => (
          <div key={value} className="slant">
            <span className="slant-name">{value}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

/** Names stand at 55 degrees: a name of width w rises w * sin 55, plus its line's height * cos 55. */
const SLANT = (55 * Math.PI) / 180;
const LINE = 16;
const BAND_PAD = 10;

/** The band's height from its longest name, measured once the names are drawn. */
function useBandHeight(band: RefObject<HTMLDivElement | null>, names: string[]): number | undefined {
  const [height, setHeight] = useState<number>();
  const key = names.join("\n");
  useLayoutEffect(() => {
    const widths = [...(band.current?.querySelectorAll<HTMLElement>(".slant-name") ?? [])].map((name) => name.offsetWidth);
    setHeight(Math.ceil(Math.max(0, ...widths) * Math.sin(SLANT) + LINE * Math.cos(SLANT)) + BAND_PAD);
  }, [key]);
  return height;
}

function Cell(props: {
  column: Column;
  index: number;
  columns: Column[];
  row: ListedTitle;
  mark: Marks[string];
  tolerance: number;
  task: RowWord | undefined;
  refused: string | undefined;
  sideways: Sideways;
  deleting: boolean;
  open: boolean;
}) {
  const { column, index, columns, row, mark, tolerance, task, refused, sideways, deleting, open } = props;
  const group = startsGroup(columns, index) ? " organizer-group" : "";
  const { title } = row;
  switch (column.key) {
    case "kind":
      return (
        <div className={`organizer-pin organizer-kind${group}`} style={pinnedLeft(columns, index)}>
          <KindMark kind={title.kind} />
        </div>
      );
    case "title": {
      const said = refused ? { word: "Refused", why: refused } : task;
      return (
        <div className={`organizer-pin organizer-title${group}`} style={pinnedLeft(columns, index)} title={nameAndYear(title.name, title.year)}>
          <span className="organizer-name">
            {withoutYear(title.name, title.year)}
            {title.year != null && <span className="organizer-dim"> {title.year}</span>}
          </span>
          <FindingWord row={row} open={open} />
          {fileMarkWords(mark.files).map((word) => (
            <span key={word} className="organizer-planned">
              {word}
            </span>
          ))}
          {said && (
            <span className="task-word">
              <Said word={said.word} why={said.why} about={title.name} />
            </span>
          )}
        </div>
      );
    }
    case "profile":
    case "mediaPath": {
      const now = column.key === "profile" ? title.profile_id : row.media_path_id;
      const to = column.key === "profile" ? mark.profile : mark.mediaPath;
      return (
        <div className={`organizer-box${group}`} {...sideways(column.key)}>
          <div className="organizer-track" style={{ width: trackOf(column.values) }}>
            {column.values.map((value) => {
              const state = value === now ? (to && to !== now ? "was" : "now") : to === value ? "to" : "";
              const name = `${HEADS[column.key]} ${value}`;
              return (
                <div
                  key={value}
                  className={`dot${state ? ` dot-${state}` : ""}`}
                  data-mark={column.key}
                  data-value={value}
                  role="button"
                  aria-label={name}
                  aria-pressed={state === "to"}
                  title={name}
                />
              );
            })}
          </div>
        </div>
      );
    }
    case "locked": {
      // As a Profile dot: filled where it is Locked now, a red ring once marked off, red when marked on.
      const to = mark.locked;
      const state = title.locked ? (to === false ? "was" : "now") : to ? "to" : "";
      return (
        <div className={`organizer-lock${group}`}>
          <div
            className={`dot${state ? ` dot-${state}` : ""}`}
            data-mark="locked"
            role="button"
            aria-label="Locked"
            aria-pressed={to ?? title.locked}
            title="Locked"
          />
        </div>
      );
    }
    case "resolution":
      return <div className={`organizer-dim${group}`}>{row.held ? (row.resolution ?? "?") : ""}</div>;
    case "hdr":
      return <div className="organizer-dim">{row.hdr ? HDR_SHORT[row.hdr] : ""}</div>;
    case "size":
      return <div className="organizer-right organizer-dim">{row.bytes > 0 ? sizeLabel(row.bytes) : ""}</div>;
    case "target": {
      const off = offTarget(row);
      if (off === undefined) return <div />;
      const side = targetSide(row, tolerance);
      return (
        <div className={`organizer-right ${side === "on" ? "organizer-dim" : "off-target"}`} title={[rateLabel(row.per_hour ?? 0), rateLabel(row.target ?? 0)].join(" / ")}>
          {off > 0 ? "+" : off < 0 ? "−" : ""}
          {Math.abs(off)}%
        </div>
      );
    }
    case "watched":
      return <div className="organizer-dim">{watchedLabel(row)}</div>;
    case "remove":
      return (
        <div className={`remove-mark${mark.remove ? " remove-on" : ""}${group}`} data-mark="remove" role="button" aria-label={removeWord(deleting)} aria-pressed={!!mark.remove}>
          <Bin />
        </div>
      );
  }
}

function Said({ word, why, about }: { word: string; why: string | null; about: string }) {
  return (
    <>
      {word}
      {why && <Help text={why} about={about} />}
    </>
  );
}

function PairWords({ pair, size }: { pair: Pair; size?: boolean }) {
  const say = (n: number) => (size ? sizeLabel(n) : String(n));
  return (
    <b>
      {say(pair.now)} <span className="organizer-after">→ {say(pair.after)}</span>
    </b>
  );
}

/** One line: the Profiles whose count of Titles the marks change, counts only, then Used, the size change per Media path. */
function Foot({ footer }: { footer: ReturnType<typeof footerOf> }) {
  const files = (Object.entries(footer.files) as [FileMark, number][]).filter(([, count]) => count > 0);
  if (footer.profiles.length === 0 && footer.used.length === 0 && files.length === 0) return null;
  return (
    <footer className="organizer-foot">
      {footer.profiles.length > 0 && <span className="organizer-foot-label">Profile</span>}
      {footer.profiles.map(({ id, titles }) => (
        <span key={id} className="organizer-count" data-foot={`profile:${id}`}>
          {id} <PairWords pair={titles} />
        </span>
      ))}
      {footer.used.length > 0 && <span className="organizer-foot-label">Used</span>}
      {footer.used.map(({ id, bytes }) => (
        <span key={id} className="organizer-count" data-foot={`used:${id}`}>
          {id} <PairWords pair={bytes} size />
        </span>
      ))}
      {files.map(([to, count]) => (
        <span key={to} className="organizer-count" data-foot={`file:${to}`}>
          <span className="organizer-foot-label">{FILE_MARK_WORDS[to]}</span> <b className="organizer-after">{count}</b>
        </span>
      ))}
    </footer>
  );
}

const searchCount = (items: TaskAdded[] | undefined) =>
  items && countOf(items.reduce((sum, item) => sum + (item.searches ?? 0), 0), "search", "searches");

/** The one list of everything Apply does, in groups, and the one confirmation, which covers the removals. */
function ApplyList({ plan, deleting, onClose, onQueued }: { plan: Plan; deleting: boolean; onClose: () => void; onQueued: (answer: TaskAddOutput, changes: ReturnType<typeof changesOf>) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const removals = plan.removals.length;
  const apply = () => {
    const changes = changesOf(plan);
    setBusy(true);
    call<TaskAddOutput>("task_add", { changes }).then(
      (answer) => onQueued(answer, changes),
      (failed: unknown) => {
        setBusy(false);
        setError(toOperationError(failed));
      },
    );
  };
  const moved = plan.moves.reduce((sum, { row }) => sum + row.bytes, 0);
  const { planned, failed } = usePlanned(plan);
  const shown = error ?? failed;
  const deletes = (i: number) => planned?.removals[i]?.deletes_files;
  const bytesWhere = (deleting: boolean) => plan.removals.reduce((sum, row, i) => sum + (deletes(i) === deleting ? row.bytes : 0), 0);
  const removalFiles = removalFilesWords(bytesWhere(true), bytesWhere(false));
  return (
    <Modal label="Apply" className="organizer-dialog" busy={busy} onClose={onClose}>
      <h2>Apply</h2>
      <div className="apply-list">
        <Group
          head={dotJoined([`Profiles · ${plan.profiles.length}`, searchCount(planned?.profiles)])}
          lines={plan.profiles.map(({ row, to }) => [row, `${row.title.profile_id ?? "None"} → ${to}`])}
        />
        <Group
          head={dotJoined([`Locked · ${plan.locks.length}`, searchCount(planned?.locks)])}
          lines={plan.locks.map(({ row, to }) => [row, to ? "Lock" : "Unlock"])}
        />
        <Group
          head={`Moves · ${plan.moves.length} · ${sizeLabel(moved)}`}
          lines={plan.moves.map(({ row, to }, i) => [row, `${row.media_path_id ?? "None"} → ${to} · ${sizeLabel(row.bytes)}`, planned?.moves[i]?.refused])}
        />
        <Group head={dotJoined([`${deleting ? "Deletions" : "Removals"} · ${removals}`, removalFiles])} lines={plan.removals.map((row, i) => [row, deletes(i) ? sizeLabel(row.bytes) : ""])} />
        <Group head={`Replace · ${plan.replaces.length}`} lines={plan.replaces.map(({ row, file }, i) => [row, findingWords(file), planned?.replaces[i]?.refused])} />
        <Group
          head={`Ignore · ${plan.ignores.length}`}
          lines={plan.ignores.map(({ row, file, ignored }, i) => [row, `${ignored ? "Ignore" : "Unignore"} · ${findingWords(file)}`, planned?.ignores[i]?.refused])}
        />
      </div>
      {shown && <ErrorBox error={shown} />}
      <div className="apply-actions">
        {removals > 0 ? (
          <Confirm action={`Apply and remove ${countOf(removals, "Title")}`} onConfirm={apply} onBack={onClose} busy={busy} refused={!planned} as="div" />
        ) : (
          <>
            <button type="button" className="primary" disabled={busy} onClick={apply}>
              Apply
            </button>
            <button type="button" disabled={busy} onClick={onClose}>
              Cancel
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

type Planned = { profiles: TaskAdded[]; locks: TaskAdded[]; moves: TaskAdded[]; removals: TaskAdded[]; replaces: TaskAdded[]; ignores: TaskAdded[] };

/**
 * `task_add`'s plan of every change, which says each change's searches, whether a removal deletes files and
 * which move is refused; undefined until it answers. A removal is not confirmed before the plan says whether it deletes files.
 */
function usePlanned(plan: Plan): { planned?: Planned; failed?: OperationError } {
  const [planned, setPlanned] = useState<Planned>();
  const [failed, setFailed] = useState<OperationError>();
  const changes = JSON.stringify(changesOf(plan));
  const profiles = plan.profiles.length;
  const locks = plan.locks.length;
  const moves = plan.moves.length;
  const removals = plan.removals.length;
  const replaces = plan.replaces.length;
  useEffect(() => {
    const asked = JSON.parse(changes) as AddedChange[];
    if (asked.length === 0) return;
    let current = true;
    call<TaskAddOutput>("task_add", { changes: asked, plan: true }).then(
      (answer) => {
        if (!current) return;
        const ends = [profiles, locks, moves, removals, replaces].reduce<number[]>((at, count) => [...at, (at.at(-1) ?? 0) + count], []);
        const [p, l, m, r, f] = ends;
        setPlanned({
          profiles: answer.items.slice(0, p),
          locks: answer.items.slice(p, l),
          moves: answer.items.slice(l, m),
          removals: answer.items.slice(m, r),
          replaces: answer.items.slice(r, f),
          ignores: answer.items.slice(f),
        });
      },
      (error: unknown) => current && setFailed(toOperationError(error)),
    );
    return () => {
      current = false;
    };
  }, [changes, profiles, locks, moves, removals, replaces]);
  return { planned, failed };
}

function Group({ head, lines }: { head: string; lines: [ListedTitle, string, (string | null)?][] }) {
  if (lines.length === 0) return null;
  return (
    <section>
      <h3>{head}</h3>
      <ul>
        {lines.map(([row, line, refused]) => (
          <li key={row.title.id}>
            <span>
              {withoutYear(row.title.name, row.title.year)}
              {row.title.year != null && <span className="organizer-dim"> {row.title.year}</span>}
            </span>
            <span>{line}</span>
            {refused && <span className="apply-refused">{refused}</span>}
          </li>
        ))}
      </ul>
    </section>
  );
}


const FILE_MARK_WORDS: Record<FileMark, string> = { replace: "Replace", ignore: "Ignore", unignore: "Unignore" };

/** The planned words of a row's file marks, each once: `Replace`, `Ignore`. */
function fileMarkWords(files: Record<MediaFileId, FileMark> | undefined): string[] {
  return [...new Set(Object.values(files ?? {}))].map((to) => FILE_MARK_WORDS[to]);
}

/** The Title cell's finding: the first that counts and how many more, or Ignored once all are; it opens the row's files. */
function FindingWord({ row, open }: { row: ListedTitle; open: boolean }) {
  if (row.findings.length === 0) return null;
  const live = liveFindings(row);
  const word = live.length > 0 ? findingWords(live[0]) + (live.length > 1 ? ` +${live.length - 1}` : "") : "Ignored";
  return (
    <button type="button" className={`link organizer-finding-word${live.length > 0 ? "" : " organizer-dim"}`} data-open aria-expanded={open}>
      {word}
    </button>
  );
}

/** An open row's held files, each with its findings, Replace and Ignore, or Ignored and Unignore. */
function Opened(props: { row: ListedTitle; top: number; height: number; marks: Record<MediaFileId, FileMark>; onMark: (file: MediaFileId, to: FileMark) => void }) {
  const { row, top, height, marks, onMark } = props;
  return (
    <div className="organizer-files" style={{ top, height }} role="group" aria-label={`${row.title.name} files`}>
      {filesOf(row).map(({ id, findings }) => {
        const ignored = findings.some((finding) => finding.ignored);
        const marked = marks[id];
        const action = (to: FileMark, word: string) => (
          <button type="button" className={`link${marked === to ? " organizer-planned" : ""}`} aria-pressed={marked === to} onClick={() => onMark(id, to)}>
            {word}
          </button>
        );
        return (
          <div key={id} className="organizer-file" data-file={id}>
            <code className="organizer-file-path" title={findings[0].path}>
              {findings[0].path}
            </code>
            <span className="organizer-file-findings">{findings.map(findingWords).join(" · ")}</span>
            {ignored ? (
              <>
                <span className="organizer-dim">Ignored</span>
                {action("unignore", "Unignore")}
              </>
            ) : (
              <>
                {action("replace", "Replace")}
                {action("ignore", "Ignore")}
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}

/** Run Doctor: a scan of every Media path through the Task queue; the list then sorts findings first. */
function RunDoctor({ onRan }: { onRan: () => void }) {
  const loaded = useMediaPaths();
  const scan = useAction();
  const scanning = scan.pending || (loaded.status === "ready" && loaded.value.media_paths.some((media_path) => media_path.scanning));
  return (
    <>
      {scan.error && (
        <span className="trouble" role="alert">
          {errorWords(scan.error)}
        </span>
      )}
      <button type="button" disabled={scanning} onClick={() => void scan.run(() => call<LibraryScanOutput>("library_scan", {}), onRan)}>
        {scanning ? RUNNING_LABEL : "Run Doctor"}
      </button>
    </>
  );
}
