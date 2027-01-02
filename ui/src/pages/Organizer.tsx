// The Library page's Organize mode: the Library's rows as one table, marked for a new Profile, Locked,
// a move or a removal. Nothing changes until Apply, which queues every mark as one list of Tasks; the top menu's bar
// shows them run.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type Dispatch, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent, type ReactNode, type RefObject, type SetStateAction } from "react";
import { ActionList, type ActionGroup } from "../action-list";
import { call } from "../api";
import { Bin } from "../bin";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { Checkbox } from "../checkbox";
import { type AnyText, type FreeText, freeText, readToday } from "../free-text";
import { Progress } from "../progress";
import { scanEnd } from "../scan";
import { ErrorBox, KindMark, Loading, announceChange, failedRead, toOperationError, useAction, useChoices, useLoad, useMediaPaths, whyWords } from "../common";
import { ConfirmDialog } from "../confirm";
import { Help } from "../help";
import { rowsWithin } from "../organizer";
import { HitAndRuns } from "../hit-and-runs";
import { HINTS } from "../hints";
import { leastWait } from "../least-wait";
import { Modal } from "../modal";
import { SaveButton, useSaving } from "../save-cancel";
import { StartSearches } from "../start-searches";
import { useSettings } from "./SettingsBlocks";
import {
  applyWords,
  asPlanned,
  changesOf,
  dragFrom,
  draggedTo,
  duplicateOf,
  fileMarked,
  keepMarked,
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
  toggled,
  type Drag,
  type FileMark,
  type Marks,
  type Pair,
  type Plan,
} from "../organizer";
import { FileCopies } from "../file-copies";
import { fileName } from "../file-keep";
import { liveFindings } from "../library-filter";
import { GridRow } from "../table-row";
import type { AddedChange, FileAt, Finding, LibraryScanOutput, ListedTitle, MediaFileId, OperationError, Task, TaskAdded, TaskAddOutput, TaskListOutput, TitleId, TitleTasks } from "../types";
import { DOING_LABEL, HDR_SHORT, PREVIEW_WORDS, doctorWords, RUNNING_LABEL, YOUR_FILES, TASK_WORDS, changeWords, countOf, errorWords, findingWords, heldPicture, removalFilesWords, rateLabel, sizeLabel, NOT_SET, nameAndYear, withoutYear, taskRefusalWords } from "../words";

const KEYS = [
  ["↑ ↓", "Move"],
  ["Shift ↑ ↓", "Pick a range"],
  ["Space", "Pick"],
  ["⌘A", "Pick all shown"],
  ["Esc", "Pick none"],
  ["Click", "Pick or unpick"],
  ["Drag", "Pick or unpick many"],
  ["Shift click", "Pick a range"],
];

/** A column: its CSS width, the least it takes in px, and whether it stays in place as the list scrolls sideways. */
type Sized = { width: string; min: number; pinned?: boolean };
type Column =
  | (Sized & { key: "kind" | "title" | "locked" | "resolution" | "size" | "target" | "remove" })
  | (Sized & { key: "profile" | "mediaPath"; values: string[] });

/** Row and column sizes in px: the product's list row, and a dot in its column. The head row's 36px is in style.css. */
const ROW = 40;
/** The line under a row that says why its change was refused or its Task failed. */
const NOTE = 24;
/** An open row's file lines, each one row tall, and the room around them. */
const FILE_LINE = 32;
const OPEN_PAD = 16;
/** A dot's column: its room, and its least in a narrow window. */
const DOT = 32;
const DOT_MIN = 24;
/** A box is never narrower than its head word, `Media path`. */
const BOX_MIN = 96;
/** A Title's name gives way after the dots do. */
const TITLE = 260;
const TITLE_MIN = 136;

const trackOf = (values: string[]) => `min(100%, ${values.length * DOT}px)`;

function columnsOf(profiles: string[], mediaPaths: string[]): Column[] {
  const fixed = (width: number) => ({ width: `${width}px`, min: width });
  const kind = { key: "kind", ...fixed(48), pinned: true } as const;
  const after = [
    { key: "locked", ...fixed(66) },
    { key: "resolution", ...fixed(102) },
    { key: "target", ...fixed(82) },
    { key: "size", ...fixed(136) },
    { key: "remove", ...fixed(72) },
  ] as const;
  const rest = [kind, ...after].reduce((sum, column) => sum + column.min, TITLE);
  const dots = profiles.length + mediaPaths.length;
  // Every value keeps its own column, so each name stands over its dots: the list scrolls sideways, never a box.
  const box = (values: string[]) => {
    if (values.length === 0) return fixed(0);
    const [min, most] = [DOT_MIN, DOT].map((dot) => Math.max(BOX_MIN, values.length * dot));
    return { width: `clamp(${min}px, (100% - ${rest}px) * ${values.length / dots}, ${most}px)`, min };
  };
  return [
    kind,
    { key: "title", width: `minmax(${TITLE_MIN}px, 1fr)`, min: TITLE_MIN, pinned: true },
    { key: "profile", values: profiles, ...box(profiles) },
    { key: "mediaPath", values: mediaPaths, ...box(mediaPaths) },
    ...after,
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
  size: YOUR_FILES,
  target: "Target",
  remove: "Remove",
};

/** The removal column's word: Delete while a removal deletes its files (`storage.delete_files_of_removed_titles`). */
const removeWord = (deleting: boolean) => (deleting ? "Delete" : "Remove");


const startsGroup = (columns: Column[], index: number) =>
  index > 0 && ["profile", "mediaPath", "locked", "resolution", "remove"].includes(columns[index].key);

/** The row grid; the list scrolls as a whole below the width its columns need at their least. */
const gridOf = (columns: Column[]): CSSProperties =>
  ({ "--org-cols": columns.map((column) => column.width).join(" "), "--org-width": `${columns.reduce((sum, column) => sum + column.min, 0)}px` }) as CSSProperties;

/** The rows the scroll box shows, with `spare` more each way, redrawn as it scrolls or resizes. `tops`: as `rowsWithin` takes it. */
function useShownRows(box: RefObject<HTMLElement | null>, tops: number[], spare = 12): [number, number] {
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
  return rowsWithin(tops, view.top, view.top + view.height, spare);
}

/** The Library's marks, kept by the page so they outlive Organize turned off. */
export type MarksState = [Marks, Dispatch<SetStateAction<Marks>>];

/**
 * `shown`, the rows the Library's filters and sort keep, drawn as the Organizer's table. Marks, the plan and the footer
 * read every held Title in `rows`, so a mark on a row the filters hide still counts. `bar` is the Library's toolbar.
 */
export function Organizer(props: {
  rows: ListedTitle[];
  shown: ListedTitle[];
  marks: MarksState;
  bar: ReactNode;
  /** After Run Doctor queued its scans: the list sorts findings first. */
  onDoctor: () => void;
}) {
  const choices = useChoices();
  const mediaPaths = useMediaPaths();
  const settings = useSettings();
  const tasks = useLoad(
    "task_list:organizer",
    () => call<TaskListOutput>("task_list", { limit: 1, titles: true, without_background: true }),
    (change) => change.kind === "nudge" && change.nudge.name === "task",
  );
  const failed = failedRead(choices, mediaPaths);
  if (choices.status !== "ready" || mediaPaths.status !== "ready") {
    return (
      <>
        {props.bar}
        {failed ? <ErrorBox error={failed} /> : <Loading />}
      </>
    );
  }
  return (
    <Board
      rows={props.rows}
      shown={props.shown}
      marks={props.marks}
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

/** Whether `storage.delete_files_of_removed_titles` is on in a `settings_get` answer. */
function deletesFiles(settings: { values: Record<string, unknown> }): boolean {
  const storage = settings.values.storage as { delete_files_of_removed_titles?: unknown } | undefined;
  return storage?.delete_files_of_removed_titles === true;
}

const NONE_RUNNING: Task[] = [];

type RowWord = { word: string; why: string | null };

/**
 * A Title's Tasks of the run as its row says them, named by the next one: Failed when any failed, else `Move 1 / 3`,
 * one Task by its state, `Unlock queued`; none once all are done.
 */
function taskSaid(counts: TitleTasks, running: Task[]): RowWord | undefined {
  if (counts.failed > 0) return { word: TASK_WORDS.failed, why: counts.reason ? taskRefusalWords(readToday(counts.reason)) : null };
  if (counts.done >= counts.tasks) return undefined;
  const what = counts.next ? changeWords(counts.next) : undefined;
  const done = `${counts.done} / ${counts.tasks}`;
  if (counts.tasks > 1) return { word: what ? `${what} ${done}` : done, why: null };
  const runs = running.some((task) => "title_id" in task.change && task.change.title_id === counts.title_id);
  const state = TASK_WORDS[runs ? "running" : "queued"];
  return { word: what ? `${what} ${state.toLowerCase()}` : state, why: null };
}

function Board(props: {
  rows: ListedTitle[];
  shown: ListedTitle[];
  marks: MarksState;
  deleting: boolean;
  bar: ReactNode;
  onDoctor: () => void;
  profiles: { id: string; tolerance: number }[];
  pathIds: string[];
  tasks: TitleTasks[];
  running: Task[];
}) {
  const { rows, shown, profiles, pathIds, tasks, running, deleting } = props;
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
  // A press on a row, a drag once it reaches another; `moved` keeps the click that ends it from picking.
  const drag = useRef<Drag & { moved: boolean }>(undefined);
  // A refusal shows until its row's mark changes.
  const [refused, setRefused] = useState<Map<TitleId, { why: string; mark: string }>>(new Map());
  const refusal = (id: TitleId) => {
    const kept = refused.get(id);
    return kept && kept.mark === JSON.stringify(marks[id] ?? {}) ? kept.why : undefined;
  };
  const [planning, setPlanning] = useState(false);
  const [searching, setSearching] = useState(false);
  // The one row whose files are listed under it.
  const [opened, setOpened] = useState<TitleId>();

  const plan = useMemo(() => planOf(marks, rows), [marks, rows]);
  const footer = useMemo(() => footerOf(rows, marks, profileIds, pathIds, deleting), [rows, marks, profileIds, pathIds, deleting]);
  const taskOf = useMemo(() => new Map(tasks.map((counts) => [counts.title_id, taskSaid(counts, running)])), [tasks, running]);

  const columns = useMemo(() => columnsOf(profileIds, pathIds), [profileIds, pathIds]);
  const box = useRef<HTMLDivElement>(null);
  const heads = useRef<HTMLDivElement>(null);
  const band = useRef<HTMLDivElement>(null);
  const tools = useRef<HTMLDivElement>(null);
  const { height: bandHeight, room, over } = useBand(band, tools, [...profileIds, ...pathIds]);
  const openAt = opened === undefined ? -1 : shown.findIndex((row) => row.title.id === opened);
  // A duplicate's table has the base table's rows, so the open row takes the height it draws.
  const [drawn, setDrawn] = useState<{ id: TitleId; height: number }>();
  const openHeight =
    openAt < 0
      ? 0
      : drawn && drawn.id === opened
        ? drawn.height
        : filesOf(shown[openAt]).reduce((sum, file) => sum + linesOf(file.findings) * FILE_LINE, 0) + OPEN_PAD;
  const saidOf = (id: TitleId): RowWord | undefined => {
    const why = refusal(id);
    return why ? { word: "Refused", why } : taskOf.get(id);
  };
  const heightOf = (index: number) => ROW + (saidOf(shown[index].title.id)?.why ? NOTE : 0);
  const tops = [0];
  shown.forEach((_, index) => tops.push(tops[index] + heightOf(index) + (index === openAt ? openHeight : 0)));
  const [first, last] = useShownRows(box, tops);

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
    const top = tops[next];
    const bottom = top + (shown[next] ? heightOf(next) : ROW);
    const head = heads.current?.offsetHeight ?? 0;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (bottom + head > element.scrollTop + element.clientHeight) element.scrollTop = bottom + head - element.clientHeight;
  };
  const pickRange = (from: number, to: number, keep: Set<TitleId>) => {
    const next = new Set(keep);
    for (let i = Math.min(from, to); i <= Math.max(from, to); i++) if (shown[i]) next.add(shown[i].title.id);
    return next;
  };

  // A control inside the list keeps its own keys.
  const onKeyDown = (event: ReactKeyboardEvent) => {
    if ((event.target as HTMLElement).closest("input, select, textarea, button")) return;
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
      anchor.current = at;
      setPicked(toggled(picked, row.title.id));
      return;
    }
  };

  const rowAt = (event: ReactMouseEvent) => {
    const index = Number((event.target as HTMLElement).closest<HTMLElement>("[data-row]")?.dataset.row ?? -1);
    return { index, row: shown[index] };
  };
  // A press on a control, or with a key held, starts no drag: its click does what it did.
  const onMouseDown = (event: ReactMouseEvent) => {
    const { index, row } = rowAt(event);
    drag.current = undefined;
    if (!row || event.button !== 0 || event.shiftKey || event.metaKey || event.ctrlKey) return;
    if ((event.target as HTMLElement).closest("[data-cell], [data-open]")) return;
    drag.current = { ...dragFrom(picked, row.title.id), moved: false };
    anchor.current = index;
  };
  const onMouseMove = (event: ReactMouseEvent) => {
    const from = drag.current;
    if (!from) return;
    // Let go outside the list.
    if (!(event.buttons & 1)) {
      drag.current = undefined;
      return;
    }
    const { index, row } = rowAt(event);
    if (!row || row.title.id === from.at) return;
    setKeyed(false);
    setPicked((before) => draggedTo(before, from, shown.map((one) => one.title.id), row.title.id));
    setFocus(index);
    drag.current = { ...from, at: row.title.id, moved: true };
  };

  const onClick = (event: ReactMouseEvent) => {
    const element = event.target as HTMLElement;
    const { index, row } = rowAt(event);
    const dragged = drag.current?.moved;
    drag.current = undefined;
    if (!row || dragged) return;
    box.current?.focus({ preventScroll: true });
    if (element.closest("[data-open]")) {
      setOpened(opened === row.title.id ? undefined : row.title.id);
      return;
    }
    setKeyed(false);
    const cell = element.closest<HTMLElement>("[data-cell]");
    if (cell && !(event.metaKey || event.ctrlKey || event.shiftKey)) {
      const rowsMarked = chosen(index);
      if (!picked.has(row.title.id)) setPicked(new Set());
      const field = cell.dataset.cell;
      if (field === "remove") setMarks(removeMarked(marks, rowsMarked));
      else if (field === "locked") setMarks(lockMarked(marks, rowsMarked, row));
      else if (field === "profile" || field === "mediaPath") setMarks(marked(marks, rowsMarked, field, cell.dataset.value ?? ""));
      setFocus(index);
      return;
    }
    if (event.shiftKey && anchor.current >= 0) {
      setPicked(pickRange(anchor.current, index, picked));
    } else {
      setPicked(toggled(picked, row.title.id));
      // The row a plain click picks shows its files, so a finding's Replace and Ignore are a click away.
      if (!event.metaKey && !event.ctrlKey) setOpened(!picked.has(row.title.id) && row.findings.length > 0 ? row.title.id : undefined);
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
  const countWords = `${pickedCount} picked, ${shown.length} shown`;
  const grid = gridOf(columns);
  const doctor = useDoctor(props.onDoctor, rows);

  return (
    <>
      {props.bar}
      <div className="organizer-card">
        <div className="organizer-tools" data-over={over || undefined} style={over ? { height: bandHeight } : undefined}>
          <div className="organizer-picks" ref={tools} style={over ? { width: room } : undefined}>
            {doctor.result}
            <Help
              about="Keys"
              label={countWords}
              head={
                <span className="organizer-count" style={{ minWidth: `${2 * String(rows.length).length + 1}ch` }}>
                  <b>{pickedCount}</b>/{shown.length}
                </span>
              }
              text={<KeyList />}
            />
            <ButtonSecondary label="Pick all" onClick={() => setPicked(new Set(shown.map((row) => row.title.id)))}>
              All
            </ButtonSecondary>
            <ButtonSecondary label="Pick none" disabled={pickedCount === 0} onClick={() => setPicked(new Set())}>
              None
            </ButtonSecondary>
            <span className="organizer-picks">
              {doctor.button}
              <ButtonSecondary disabled={pickedCount === 0} onClick={() => setSearching(true)}>
                {pickedCount > 0 ? `Search ${pickedCount}` : "Search"}
              </ButtonSecondary>
            </span>
          </div>
          <div className="organizer-apply">
            <ButtonSecondary disabled={Object.keys(marks).length === 0} onClick={() => setMarks({})}>
              Reset
            </ButtonSecondary>
            <ButtonPrimary disabled={!words} onClick={() => setPlanning(true)}>
              Preview
            </ButtonPrimary>
          </div>
        </div>
        <div className="organizer-scroll" ref={box} tabIndex={0} aria-label="Titles" onKeyDown={onKeyDown} onMouseDown={onMouseDown} onMouseMove={onMouseMove} onClick={onClick} onContextMenu={onContextMenu}>
          <div className="organizer-top" ref={heads} style={grid}>
            <div className="organizer-band" ref={band} style={{ height: bandHeight }}>
              {columns.map((column, index) => (
                <Band key={column.key} column={column} index={index} columns={columns} />
              ))}
            </div>
            <GridRow grid="organizer-row" rowStyle="head">
              {columns.map((column, index) => (
                <Head
                  key={column.key}
                  column={column}
                  index={index}
                  columns={columns}
                  deleting={deleting}
                />
              ))}
            </GridRow>
          </div>
          <div className="organizer-body" style={{ height: tops[shown.length] }}>
            {shown.slice(first, last).map((row, offset) => {
              const index = first + offset;
              const mark = marks[row.title.id] ?? {};
              const rowStyle = picked.has(row.title.id) ? "current" : liveFindings(row).length > 0 ? "finding" : "plain";
              const open = index === openAt;
              const said = saidOf(row.title.id);
              return [
                <GridRow
                  key={row.title.id}
                  grid="organizer-row"
                  rowStyle={rowStyle}
                  layout={{ ...grid, top: tops[index] }}
                  data-row={index}
                  data-odd={index % 2 === 1 || undefined}
                  data-keyed={(keyed && index === at) || undefined}
                  data-remove={mark.remove || undefined}
                  data-why={said?.why ? true : undefined}
                >
                  {columns.map((column, i) => (
                    <Cell
                      key={column.key}
                      column={column}
                      index={i}
                      columns={columns}
                      deleting={deleting}
                      row={row}
                      mark={mark}
                      tolerance={tolerance(row.title.profile_id)}
                      said={said?.word}
                      open={open}
                    />
                  ))}
                  {said?.why && <div className="organizer-why type-small tone-error">{whyWords(said.why)}</div>}
                </GridRow>,
                open && (
                  <Opened
                    key={`${row.title.id}:files`}
                    row={row}
                    top={tops[index] + heightOf(index)}
                    height={openHeight}
                    marks={mark.files ?? {}}
                    keeps={mark.keeps ?? {}}
                    onMark={(file, to) => setMarks(fileMarked(marks, row, file, to))}
                    onKeep={(file, kept) => setMarks(keepMarked(marks, row, file, kept))}
                    onDrawn={(height) => setDrawn({ id: row.title.id, height })}
                  />
                ),
              ];
            })}
          </div>
        </div>
        <Foot footer={footer} pending={words} />
      </div>
      {searching && <SearchList rows={rows.filter((row) => picked.has(row.title.id))} onClose={() => setSearching(false)} />}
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
              if (item.refused && id) why.set(id, [why.get(id), taskRefusalWords(readToday(item.refused))].filter(Boolean).join("; "));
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
  deleting: boolean;
}) {
  const { column, index, columns, deleting } = props;
  const classes = [column.pinned ? "organizer-pin" : "", startsGroup(columns, index) ? "organizer-group" : ""];
  const style = column.pinned ? pinnedLeft(columns, index) : undefined;
  if (column.key === "profile" || column.key === "mediaPath") {
    return (
      <div className={[...classes, "organizer-box"].join(" ")}>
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
 * The names band over the head: each Profile or Media path name slanted over its dots, in a band only as tall
 * as the longest needs.
 */
function Band({ column, index, columns }: { column: Column; index: number; columns: Column[] }) {
  if (column.key !== "profile" && column.key !== "mediaPath") {
    return <div className={column.pinned ? "organizer-pin" : undefined} style={column.pinned ? pinnedLeft(columns, index) : undefined} />;
  }
  return (
    <div className="organizer-names">
      <div className="organizer-track" style={{ width: trackOf(column.values) }}>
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

/** The least room over Kind and Title that takes the buttons, in two rows. */
const TOOLS_ROOM = 380;

/**
 * The band over the head: its height, from its longest name and the buttons, and the room over Kind and Title. The
 * buttons stand `over` those heads where they fit; else they have a line of their own over the names.
 */
function useBand(band: RefObject<HTMLDivElement | null>, tools: RefObject<HTMLDivElement | null>, names: string[]) {
  const [sizes, setSizes] = useState<{ height?: number; room: number; over: boolean }>({ room: 0, over: false });
  const key = names.join("\n");
  useLayoutEffect(() => {
    const [row, buttons] = [band.current, tools.current];
    if (!row || !buttons) return;
    const measure = () => {
      const widths = [...row.querySelectorAll<HTMLElement>(".slant-name")].map((name) => name.offsetWidth);
      const slanted = Math.ceil(Math.max(0, ...widths) * Math.sin(SLANT) + LINE * Math.cos(SLANT)) + BAND_PAD;
      const room = (row.children[2] as HTMLElement | undefined)?.offsetLeft ?? 0;
      const over = room >= TOOLS_ROOM;
      const height = over ? Math.max(slanted, buttons.offsetHeight) : slanted;
      setSizes((before) => (before.height === height && before.room === room && before.over === over ? before : { height, room, over }));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    observer.observe(buttons);
    // Names measured in the fallback font come out short: measure again once the page's font is in.
    void document.fonts.ready.then(measure);
    return () => observer.disconnect();
  }, [key]);
  return sizes;
}

function Cell(props: {
  column: Column;
  index: number;
  columns: Column[];
  row: ListedTitle;
  mark: Marks[string];
  tolerance: number;
  said: string | undefined;
  deleting: boolean;
  open: boolean;
}) {
  const { column, index, columns, row, mark, tolerance, said, deleting, open } = props;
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
      return (
        <div className={`organizer-pin organizer-title${group}`} style={pinnedLeft(columns, index)} title={nameAndYear(title.name, title.year)}>
          <span className="organizer-name">
            {withoutYear(title.name, title.year)}
            {title.year != null && <span className="organizer-dim"> {title.year}</span>}
          </span>
          <FindingWord row={row} open={open} />
          {fileMarkWords(mark).map((word) => (
            <span key={word} className="organizer-planned">
              {word}
            </span>
          ))}
          {said && <span className="task-word">{said}</span>}
        </div>
      );
    }
    case "profile":
    case "mediaPath": {
      const now = column.key === "profile" ? title.profile_id : row.media_path_id;
      const to = column.key === "profile" ? mark.profile : mark.mediaPath;
      return (
        <div className={`organizer-box${group}`}>
          <div className="organizer-track" style={{ width: trackOf(column.values) }}>
            {column.values.map((value) => {
              const state = value === now ? (to && to !== now ? "was" : "now") : to === value ? "to" : "";
              const name = `${HEADS[column.key]} ${value}`;
              return (
                <div
                  key={value}
                  className={`dot${state ? ` dot-${state}` : ""}`}
                  data-cell={column.key}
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
      // The list takes the click: a mark goes to every picked row.
      return (
        <div className={`organizer-lock${group}`} data-cell="locked">
          <Checkbox type="inside-table-row" label="Locked" on={mark.locked ?? title.locked} pending={mark.locked !== undefined} />
        </div>
      );
    }
    case "resolution":
      return (
        <div className={`organizer-dim${group}`} title={row.hdr ? `HDR: ${HDR_SHORT[row.hdr]}` : undefined}>
          {row.held ? heldPicture(row) : ""}
        </div>
      );
    case "target":
      return (
        <div className="organizer-right organizer-dim" title={row.target ? rateLabel(row.target) : undefined}>
          {row.target_bytes === null ? "" : sizeLabel(row.target_bytes)}
        </div>
      );
    case "size": {
      const off = offTarget(row);
      const side = targetSide(row, tolerance);
      return (
        <div className="organizer-right organizer-dim" title={row.per_hour ? rateLabel(row.per_hour) : undefined}>
          {row.bytes > 0 ? sizeLabel(row.bytes) : ""}
          {off !== undefined && (
            <span className={side === "on" ? undefined : "off-target"}>
              {" "}
              {off > 0 ? "+" : off < 0 ? "−" : "±"}
              {Math.abs(off)}%
            </span>
          )}
        </div>
      );
    }
    case "remove":
      return (
        <div className={`remove-mark${mark.remove ? " remove-on" : ""}${group}`} data-cell="remove" role="button" aria-label={removeWord(deleting)} aria-pressed={!!mark.remove}>
          <Bin />
        </div>
      );
  }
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
/** Under the table: what Apply will do, then the counts it moves. */
function Foot({ footer, pending }: { footer: ReturnType<typeof footerOf>; pending: string }) {
  const files = (Object.entries(footer.files) as [FileMark, number][]).filter(([, count]) => count > 0);
  if (!pending && footer.profiles.length === 0 && footer.used.length === 0 && files.length === 0) return null;
  return (
    <footer className="organizer-foot">
      {pending && <span className="changed-count">{pending}</span>}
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

const searchesOf = (items: TaskAdded[]) => items.reduce((sum, item) => sum + (item.searches ?? 0), 0);

const searchCount = (items: TaskAdded[] | undefined) => items && countOf(searchesOf(items), "search", "searches");

/** The one list of everything Apply does, in groups, the hardest to undo first, and the one confirmation, which covers the removals. */
function ApplyList({ plan, deleting, onClose, onQueued }: { plan: Plan; deleting: boolean; onClose: () => void; onQueued: (answer: TaskAddOutput, changes: ReturnType<typeof changesOf>) => void }) {
  const saving = useSaving();
  const busy = saving.now === "running";
  const [error, setError] = useState<OperationError>();
  const [search, setSearch] = useState(true);
  const removals = plan.removals.length;
  const apply = () => {
    const changes = asPlanned(changesOf(plan), planned ? Object.values(planned).flat() : []);
    setError(undefined);
    return call<TaskAddOutput>("task_add", { changes, search }).then(
      (answer) => {
        onQueued(answer, changes);
        return true;
      },
      (failed: unknown) => {
        setError(toOperationError(failed));
        return false;
      },
    );
  };
  const moved = plan.moves.reduce((sum, { row }) => sum + row.bytes, 0);
  const { planned, failed } = usePlanned(plan);
  const calculating = !planned && !failed;
  const shown = error ?? failed;
  const searches = planned ? searchesOf(Object.values(planned).flat()) : 0;
  const deletes = (i: number) => planned?.removals[i]?.deletes_files;
  const bytesWhere = (deleting: boolean) => plan.removals.reduce((sum, row, i) => sum + (deletes(i) === deleting ? row.bytes : 0), 0);
  // Until the plan says, and for one it refuses, the setting does.
  const deletesSome = planned ? planned.removals.some((one) => one.deletes_files ?? deleting) : deleting;
  const removalFiles = removalFilesWords(bytesWhere(true), bytesWhere(false));
  const list = (
    <div className="dialog-scroll">
      {calculating ? (
        <Progress style="film" label={PREVIEW_WORDS.calculating} />
      ) : (
        <ActionList
          groups={[
            ...groupOf(deletesSome ? "Deletions" : "Removals", [removalFiles], plan.removals.map((row, i) => [row, deletes(i) ? sizeLabel(row.bytes) : "", planned?.removals[i]?.refused])),
            ...groupOf("Keep", [], plan.keeps.map(({ row, keep }, i) => [row, `${fileName(keep)}${planned?.keeps[i]?.stops_download ? " · ends its download" : ""} · ${(planned?.keeps[i]?.deletes_files ?? deleting) ? "deletes" : "dismisses"} the other`, planned?.keeps[i]?.refused])),
            ...groupOf("Replace", [], plan.replaces.map(({ row, file }, i) => [row, findingWords(file), planned?.replaces[i]?.refused])),
            ...groupOf("Moves", [sizeLabel(moved)], plan.moves.map(({ row, to }, i) => [row, `${row.media_path_id ?? "None"} → ${to} · ${sizeLabel(row.bytes)}`, planned?.moves[i]?.refused])),
            ...groupOf("Profiles", [searchCount(planned?.profiles)], plan.profiles.map(({ row, to }) => [row, `${row.title.profile_id ?? NOT_SET} → ${to}`])),
            ...groupOf("Locked", [searchCount(planned?.locks)], plan.locks.map(({ row, to }) => [row, to ? "Lock" : "Unlock"])),
            ...groupOf("Ignore", [], plan.ignores.map(({ row, file, ignored }, i) => [row, `${ignored ? "Ignore" : "Unignore"} · ${findingWords(file)}`, planned?.ignores[i]?.refused])),
          ]}
        />
      )}
      <HitAndRuns lines={[...(planned?.keeps ?? []), ...(planned?.locks ?? []), ...(planned?.removals ?? [])].flatMap((one) => one.hit_and_run ?? [])} />
      {searches > 0 && <StartSearches on={search} count={countOf(searches, "search", "searches")} disabled={busy} onChange={setSearch} />}
      {shown && <ErrorBox error={shown} />}
    </div>
  );
  if (removals > 0)
    return (
      <ConfirmDialog
        title={PREVIEW_WORDS.title}
        className="organizer-dialog"
        busy={calculating}
        action={failed ? undefined : `Apply and ${deletesSome ? "delete" : "remove"} ${countOf(removals, "title")}`}
        doing={DOING_LABEL.Apply}
        onConfirm={apply}
        onClose={onClose}
      >
        {list}
      </ConfirmDialog>
    );
  return (
    <Modal label={PREVIEW_WORDS.title} className="organizer-dialog" busy={busy || calculating} onClose={onClose}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      {list}
      <div className="actions">
        <SaveButton submit="Apply" saving={saving} disabled={calculating} off={failed && { text: "The preview failed" }} onSave={apply} />
        <button type="button" disabled={busy} onClick={onClose}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}

/** What Search asks first: each picked Title it searches for missing and better files, and why one is left out. */
function SearchList({ rows, onClose }: { rows: ListedTitle[]; onClose: () => void }) {
  const saving = useSaving();
  const busy = saving.now === "running";
  const [error, setError] = useState<OperationError>();
  const [asked] = useState(rows);
  const [planned, setPlanned] = useState<TaskAdded[]>();
  const add = (plan: boolean) =>
    call<TaskAddOutput>("task_add", { changes: asked.map(({ title }): AddedChange => ({ kind: "title.search", title_id: title.id })), plan, search: !plan });
  useEffect(() => {
    let current = true;
    leastWait(add(true)).then(
      ({ items }) => current && setPlanned(items),
      (failed: unknown) => current && setError(toOperationError(failed)),
    );
    return () => {
      current = false;
    };
  }, []);
  const search = () => {
    setError(undefined);
    return add(false).then(
      () => {
        announceChange();
        onClose();
        return true;
      },
      (failed: unknown) => {
        setError(toOperationError(failed));
        return false;
      },
    );
  };
  const refused = (i: number) => planned?.[i]?.refused;
  const searched = asked.filter((_, i) => planned && !refused(i));
  const left = asked.flatMap((row, i): [ListedTitle, AnyText][] => {
    const why = refused(i);
    return why ? [[row, freeText(taskRefusalWords(readToday(why)))]] : [];
  });
  return (
    <Modal label="Search" className="organizer-dialog" busy={busy || (!planned && !error)} onClose={onClose}>
      <div className="dialog-head">
        <h2>Search</h2>
      </div>
      <div className="dialog-scroll">
        {planned ? (
          <ActionList groups={[...groupOf("Searches", [], searched.map((row) => [row, ""])), ...groupOf("Not searched", [], left)]} />
        ) : (
          !error && <Progress style="film" label={PREVIEW_WORDS.calculating} />
        )}
        {error && <ErrorBox error={error} />}
      </div>
      <div className="actions">
        <SaveButton submit="Search" saving={saving} disabled={searched.length === 0} onSave={search} />
        <button type="button" disabled={busy} onClick={onClose}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}

type Planned = {
  profiles: TaskAdded[];
  locks: TaskAdded[];
  moves: TaskAdded[];
  removals: TaskAdded[];
  replaces: TaskAdded[];
  ignores: TaskAdded[];
  keeps: TaskAdded[];
};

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
  const ignores = plan.ignores.length;
  useEffect(() => {
    const asked = JSON.parse(changes) as AddedChange[];
    if (asked.length === 0) return;
    let current = true;
    leastWait(call<TaskAddOutput>("task_add", { changes: asked, plan: true })).then(
      (answer) => {
        if (!current) return;
        const ends = [profiles, locks, moves, removals, replaces, ignores].reduce<number[]>((at, count) => [...at, (at.at(-1) ?? 0) + count], []);
        const [p, l, m, r, f, g] = ends;
        setPlanned({
          profiles: answer.items.slice(0, p),
          locks: answer.items.slice(p, l),
          moves: answer.items.slice(l, m),
          removals: answer.items.slice(m, r),
          replaces: answer.items.slice(r, f),
          ignores: answer.items.slice(f, g),
          keeps: answer.items.slice(g),
        });
      },
      (error: unknown) => current && setFailed(toOperationError(error)),
    );
    return () => {
      current = false;
    };
  }, [changes, profiles, locks, moves, removals, replaces, ignores]);
  return { planned, failed };
}

/** A group of what Apply or Search will do, a line per change; without one, no group. */
function groupOf(head: string, figures: (string | undefined)[], lines: [ListedTitle, AnyText, (FreeText | null)?][]): ActionGroup[] {
  if (lines.length === 0) return [];
  return [
    {
      key: head,
      head,
      figures: [String(lines.length), ...figures.filter((one) => one !== undefined && one !== "")] as string[],
      open: true,
      lines: lines.map(([{ title }, detail, refused], i) => ({
        key: String(i),
        name: (
          <>
            {withoutYear(title.name, title.year)}
            {title.year != null && <span className="tone-info"> {title.year}</span>}
          </>
        ),
        detail: detail || undefined,
        refused: refused ? taskRefusalWords(readToday(refused)) : undefined,
      })),
    },
  ];
}

const FILE_MARK_WORDS: Record<FileMark | "keep", string> = { replace: "Replace", ignore: "Ignore", unignore: "Unignore", keep: "Keep" };

/** The planned words of a row's file marks, each once: `Replace`, `Ignore`, `Keep`. */
function fileMarkWords(mark: Marks[string]): string[] {
  const words = [...new Set(Object.values(mark.files ?? {}))].map((to) => FILE_MARK_WORDS[to]);
  return Object.keys(mark.keeps ?? {}).length > 0 ? [...words, FILE_MARK_WORDS.keep] : words;
}

/** A file's lines when open: a duplicate's head and one per file, else one. */
const linesOf = (findings: Finding[]) => {
  const duplicate = duplicateOf(findings);
  return duplicate ? 1 + (duplicate.files?.length ?? 0) : 1;
};

/** The Title cell's finding: the first that counts and how many more, or Ignored once all are; it opens the row's files. */
function FindingWord({ row, open }: { row: ListedTitle; open: boolean }) {
  if (row.findings.length === 0) return null;
  const live = liveFindings(row);
  const word = live.length > 0 ? findingWords(live[0]) + (live.length > 1 ? ` +${live.length - 1}` : "") : "Ignored";
  return (
    <button type="button" className={`link organizer-finding-word${live.length > 0 ? "" : " organizer-dim"}`} title={word} data-open aria-expanded={open}>
      {word}
    </button>
  );
}

/**
 * An open row's held files, each with its findings, Replace and Ignore, or Ignored and Unignore. A duplicate lists both
 * files with Keep this instead.
 */
function Opened(props: {
  row: ListedTitle;
  top: number;
  height: number;
  marks: Record<MediaFileId, FileMark>;
  keeps: Record<MediaFileId, FileAt>;
  onMark: (file: MediaFileId, to: FileMark) => void;
  onKeep: (file: MediaFileId, kept: FileAt) => void;
  onDrawn: (height: number) => void;
}) {
  const { row, top, height, marks, keeps, onMark, onKeep, onDrawn } = props;
  const lines = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const at = lines.current;
    if (!at || !filesOf(row).some(({ findings }) => duplicateOf(findings))) return;
    const observer = new ResizeObserver(() => onDrawn(Math.ceil(at.offsetHeight) + OPEN_PAD));
    observer.observe(at);
    return () => observer.disconnect();
  }, [row]);
  return (
    <div className="organizer-files" style={{ top, height }} role="group" aria-label={`${row.title.name} files`}>
      <div ref={lines}>
      {filesOf(row).map(({ id, findings }) => {
        const duplicate = duplicateOf(findings);
        if (duplicate) {
          return (
            <div key={id} className="organizer-file organizer-copies" data-file={id}>
              <FileCopies files={duplicate.files ?? []} kept={keeps[id]} onKeep={(file) => onKeep(id, { media_path_id: file.media_path_id, path: file.path })} />
            </div>
          );
        }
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
    </div>
  );
}

/**
 * Run Doctor: a scan of every Media path through the Task queue; the list then sorts findings first. `result`, what it
 * came to, stands over the buttons until it runs again. Its line is always there, so nothing moves (rule 34).
 */
function useDoctor(onRan: () => void, rows: ListedTitle[]): { button: ReactNode; result: ReactNode } {
  const loaded = useMediaPaths();
  const scan = useAction();
  const [started, setStarted] = useState<LibraryScanOutput>();
  const [end, setEnd] = useState<ReturnType<typeof scanEnd>>();
  useEffect(() => {
    const ended = started && loaded.status === "ready" ? scanEnd(started, loaded.value.media_paths) : undefined;
    if (!ended) return;
    setEnd(ended);
    setStarted(undefined);
  }, [started, loaded]);
  const scanning = scan.pending || (loaded.status === "ready" && loaded.value.media_paths.some((media_path) => media_path.scanning));
  const run = () => {
    setEnd(undefined);
    void scan.run(
      () => call<LibraryScanOutput>("library_scan", {}),
      (answer) => {
        setStarted(answer);
        onRan();
      },
    );
  };
  return {
    button: (
      <button type="button" disabled={scanning} onClick={run}>
        {scanning ? RUNNING_LABEL : "Run doctor"}
      </button>
    ),
    result: (
      <span className="organizer-doctor" role="status">
        {scan.error && <span className="trouble">{errorWords(scan.error)}</span>}
        {end?.scanned && <span className="tone-info">{doctorWords(rows.filter((row) => liveFindings(row).length > 0).length)}</span>}
        {end?.scanned && end.refused && " · "}
        {end?.refused && <span className="trouble">{end.refused}</span>}
      </span>
    ),
  };
}
