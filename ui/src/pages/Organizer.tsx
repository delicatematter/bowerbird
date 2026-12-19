// Settings > Organizer (#2660): the whole Library in one list, marked for a new Profile, a move or a removal.
// Nothing changes until Apply, which queues every mark as one list of Tasks; the top menu's bar shows them run.
import { useEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent as ReactMouseEvent, type ReactNode, type RefObject, type UIEvent } from "react";
import { MAX_PAGE, call } from "../api";
import { ErrorBox, Loading, announceChange, toOperationError, useChoices, useLoad, useMediaPaths } from "../common";
import { Confirm } from "../confirm";
import { Help } from "../help";
import { Modal } from "../modal";
import {
  CHOICES,
  NO_FILTER,
  applyWords,
  changesOf,
  footerOf,
  keepMarks,
  keptMarks,
  marked,
  offTarget,
  passes,
  planOf,
  queued,
  removeMarked,
  sorted,
  targetSide,
  tidied,
  unmarked,
  type Filter,
  type Marks,
  type Pair,
  type Plan,
  type Sort,
} from "../organizer";
import type { AddedChange, ListedTitle, OperationError, Task, TaskAdded, TaskAddOutput, TaskListOutput, TitleId, TitleListOutput, TitleTasks } from "../types";
import { HDR_SHORT, TASK_WORDS, countOf, dotJoined, removalFilesWords, kindWord, rateLabel, sizeLabel } from "../words";

async function everyTitle(): Promise<ListedTitle[]> {
  const rows: ListedTitle[] = [];
  let offset = 0;
  for (;;) {
    const page = await call<TitleListOutput>("title_list", { held: true, limit: MAX_PAGE, offset });
    rows.push(...page.items);
    if (page.next_offset == null || page.next_offset <= offset) return rows;
    offset = page.next_offset;
  }
}

const KEYS = [
  ["↑ ↓", "Move"],
  ["Shift ↑ ↓", "Pick a range"],
  ["Space", "Pick"],
  ["1–9", "Profile"],
  ["Shift 1–9", "Media path"],
  ["X", "Remove"],
  ["0", "Unmark"],
  ["⌘A", "Pick all shown"],
  ["Esc", "Unpick"],
  ["Click a Title", "Pick; Shift a range, ⌘ one more"],
];

/** A column: its CSS width, the least it takes in px, and whether it stays in place as the list scrolls sideways. */
type Sized = { width: string; min: number; pinned?: boolean };
type Column =
  | (Sized & { key: "kind" | "title" | "resolution" | "hdr" | "size" | "target" | "remove" })
  | (Sized & { key: "profile" | "mediaPath"; values: string[] });

/** Row and column sizes in px: the product's list row, and a dot in its column. */
const ROW = 44;
const DOT = 32;
/** A Profile or Media path head is drawn at ANGLE, reading upward to the right. */
const ANGLE = 70;
const BOX_MIN = 60;
const HEAD_LETTER = 7;
const HEAD_BASE = 32;
/** The head row's least height: the Title cell's two lines. */
const HEAD_MIN = 88;
/** The head box's thin scrollbar takes its height from the names. */
const HEAD_SCROLLBAR = 8;

const nameLength = (values: string[]) => Math.max(0, ...values.map((value) => value.length)) * HEAD_LETTER;

/** The room the longest name needs to the right of its column, so a head and its rows scroll the same distance. */
const tailOf = (values: string[]) => (values.length > 0 ? Math.ceil(nameLength(values) * Math.cos((ANGLE * Math.PI) / 180)) + 6 : 0);
const trackOf = (values: string[]) => values.length * DOT + tailOf(values);

/** How tall the head row must be for the longest name at its angle. */
const headHeight = (columns: Column[]) =>
  Math.max(
    HEAD_MIN,
    ...columns.map((column) =>
      "values" in column ? Math.ceil(HEAD_BASE + HEAD_SCROLLBAR + nameLength(column.values) * Math.sin((ANGLE * Math.PI) / 180) + 6) : 0,
    ),
  );

function columnsOf(profiles: string[], mediaPaths: string[]): Column[] {
  const box = (values: string[]) => ({ width: values.length > 0 ? `minmax(${BOX_MIN}px, ${trackOf(values)}px)` : "0px", min: values.length > 0 ? BOX_MIN : 0 });
  return [
    { key: "kind", width: "64px", min: 64, pinned: true },
    { key: "title", width: "minmax(260px, 1fr)", min: 260, pinned: true },
    { key: "profile", values: profiles, ...box(profiles) },
    { key: "mediaPath", values: mediaPaths, ...box(mediaPaths) },
    { key: "resolution", width: "84px", min: 84 },
    { key: "hdr", width: "104px", min: 104 },
    { key: "size", width: "80px", min: 80 },
    { key: "target", width: "80px", min: 80 },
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
  resolution: "Res",
  hdr: "HDR",
  size: "Size",
  target: "Target",
  remove: "Remove",
};

const startsGroup = (columns: Column[], index: number) =>
  index > 0 && ["profile", "mediaPath", "resolution", "remove"].includes(columns[index].key);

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

const titlesChanged = (change: { kind: string; event?: { name: string } }) =>
  change.kind === "event" && /^(title_|want_|library_|tag_)/.test(change.event?.name ?? "");

export function Organizer() {
  const titles = useLoad("organizer:titles", everyTitle, titlesChanged);
  const choices = useChoices();
  const mediaPaths = useMediaPaths();
  const tasks = useLoad(
    "task_list:organizer",
    () => call<TaskListOutput>("task_list", { limit: 1, titles: true }),
    (change) => change.kind === "nudge" && change.nudge.name === "task",
  );
  if (titles.status === "failed") return <ErrorBox error={titles.error} />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (mediaPaths.status === "failed") return <ErrorBox error={mediaPaths.error} />;
  if (titles.status !== "ready" || choices.status !== "ready" || mediaPaths.status !== "ready") return <Loading />;
  return (
    <Board
      rows={titles.value}
      profiles={choices.value.profiles.map((profile) => ({ id: profile.id, tolerance: parseFloat(profile.tolerance) || 0 }))}
      pathIds={mediaPaths.value.media_paths.map((path) => path.media_path_id)}
      tasks={tasks.status === "ready" ? tasks.value.titles : []}
      running={tasks.status === "ready" ? tasks.value.running : null}
    />
  );
}

type RowWord = { word: string; why: string | null };

/** A Title's Tasks of the run as its row says them: Failed when any failed, else done of all, one Task by its state; none once all are done. */
function taskSaid(counts: TitleTasks, running: Task | null): RowWord | undefined {
  if (counts.failed > 0) return { word: TASK_WORDS.failed, why: counts.reason };
  if (counts.done >= counts.tasks) return undefined;
  if (counts.tasks > 1) return { word: `${counts.done} / ${counts.tasks}`, why: null };
  const runs = running && "title_id" in running.change && running.change.title_id === counts.title_id;
  return { word: TASK_WORDS[runs ? "running" : "queued"], why: null };
}

function Board(props: {
  rows: ListedTitle[];
  profiles: { id: string; tolerance: number }[];
  pathIds: string[];
  tasks: TitleTasks[];
  running: Task | null;
}) {
  const { rows, profiles, pathIds, tasks, running } = props;
  // The Tuner's order: by id.
  const profileIds = useMemo(() => profiles.map((profile) => profile.id).sort(), [profiles]);
  const byId = useMemo(() => new Map(rows.map((row) => [row.title.id, row])), [rows]);
  const tolerance = (id: string | null) => profiles.find((profile) => profile.id === id)?.tolerance ?? 0;

  const [marks, setMarks] = useState<Marks>(() => tidied(keptMarks(), byId));
  // A done change drops its mark: the re-read Title already holds what was marked.
  useEffect(() => setMarks((before) => tidied(before, byId)), [byId]);
  useEffect(() => keepMarks(marks), [marks]);

  const [filter, setFilter] = useState<Filter>(NO_FILTER);
  const [sort, setSort] = useState<Sort>("name");
  const [up, setUp] = useState(true);
  const [picked, setPicked] = useState<Set<TitleId>>(new Set());
  const [focus, setFocus] = useState(0);
  const anchor = useRef(-1);
  // A refusal shows until its row's mark changes.
  const [refused, setRefused] = useState<Map<TitleId, { why: string; mark: string }>>(new Map());
  const refusal = (id: TitleId) => {
    const kept = refused.get(id);
    return kept && kept.mark === JSON.stringify(marks[id] ?? {}) ? kept.why : undefined;
  };
  const [planning, setPlanning] = useState(false);

  const shown = useMemo(
    () => sorted(rows.filter((row) => passes(row, filter, marks, tolerance)), sort, up),
    [rows, filter, sort, up, marks],
  );
  const plan = useMemo(() => planOf(marks, rows), [marks, rows]);
  const footer = useMemo(() => footerOf(rows, marks, profileIds), [rows, marks, profileIds]);
  const taskOf = useMemo(() => new Map(tasks.map((counts) => [counts.title_id, taskSaid(counts, running)])), [tasks, running]);

  const columns = useMemo(() => columnsOf(profileIds, pathIds), [profileIds, pathIds]);
  const head = useMemo(() => headHeight(columns), [columns]);
  const box = useRef<HTMLDivElement>(null);
  const place = useRef({ profile: 0, mediaPath: 0 });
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
        for (const other of box.current?.querySelectorAll<HTMLElement>(`[data-box="${which}"]`) ?? []) {
          if (other.scrollLeft !== left) other.scrollLeft = left;
        }
      },
    });
    const both = { profile: of("profile"), mediaPath: of("mediaPath") };
    return (which) => both[which];
  }, []);
  const [first, last] = useShownRows(box, shown.length);
  useEffect(() => box.current?.focus({ preventScroll: true }), []);

  const at = Math.min(focus, Math.max(0, shown.length - 1));
  const chosen = (index: number): ListedTitle[] => {
    const row = shown[index];
    if (!row) return [];
    return picked.has(row.title.id) ? rows.filter((r) => picked.has(r.title.id)) : [row];
  };
  const marking = () => (picked.size > 0 ? rows.filter((row) => picked.has(row.title.id)) : shown[at] ? [shown[at]] : []);

  const moveTo = (index: number) => {
    const next = Math.max(0, Math.min(shown.length - 1, index));
    setFocus(next);
    const element = box.current;
    if (!element) return;
    const top = next * ROW;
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
      const next = new Set(picked);
      if (next.has(row.title.id)) next.delete(row.title.id);
      else next.add(row.title.id);
      anchor.current = at;
      setPicked(next);
      return;
    }
    const digit = /^Digit([0-9])$/.exec(event.code)?.[1] ?? (/^[0-9]$/.test(event.key) ? event.key : undefined);
    if (digit === "0") {
      setMarks(unmarked(marks, marking().map((r) => r.title.id)));
      return;
    }
    if (digit) {
      const index = Number(digit) - 1;
      const value = event.shiftKey ? pathIds[index] : profileIds[index];
      if (!value) return;
      event.preventDefault();
      setMarks(marked(marks, marking(), event.shiftKey ? "mediaPath" : "profile", value));
      return;
    }
    if (event.key === "x" || event.key === "X" || event.key === "Delete") setMarks(removeMarked(marks, marking()));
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
    const cell = element.closest<HTMLElement>("[data-mark]");
    if (cell && !(event.metaKey || event.ctrlKey || event.shiftKey)) {
      const rowsMarked = chosen(index);
      if (!picked.has(row.title.id)) setPicked(new Set());
      const field = cell.dataset.mark;
      if (field === "remove") setMarks(removeMarked(marks, rowsMarked));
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
  const filtered = Object.values(filter).some(Boolean);
  const setOne = (key: keyof Filter) => (value: string) => setFilter({ ...filter, [key]: value });
  const grid = gridOf(columns);
  // A click on the head that sorts turns the order; a click on another sorts by it, smallest first.
  const sortBy = (by: Sort) => {
    if (by === sort) setUp(!up);
    else {
      setSort(by);
      setUp(true);
    }
  };

  return (
    <section className="organizer-page fill-window" aria-label="Organizer">
      <h1 className="visually-hidden">Organizer</h1>
      <div className="organizer-bar">
        <input
          type="search"
          aria-label="Name"
          placeholder="Filter"
          value={filter.name}
          onChange={(event) => setOne("name")(event.target.value)}
          autoComplete="off"
        />
        <Pick label="Kind" all="Kind" value={filter.kind} onChange={setOne("kind")} choices={CHOICES.kind} />
        <Pick label="Profile" all="Profile" value={filter.profile} onChange={setOne("profile")} choices={profileIds.map((id) => [id, id])} />
        <Pick label="Media path" all="Media path" value={filter.mediaPath} onChange={setOne("mediaPath")} choices={pathIds.map((id) => [id, id])} />
        <Pick label="Target" all="Target" value={filter.target} onChange={setOne("target")} choices={CHOICES.target} />
        <Pick label="Marked" all="Marks" value={filter.state} onChange={setOne("state")} choices={CHOICES.state} />
        {filtered && (
          <button type="button" className="organizer-clear" aria-label="Clear filters" title="Clear filters" onClick={() => setFilter(NO_FILTER)}>
            ×
          </button>
        )}
        <span className="organizer-spring" />
        <button type="button" disabled={Object.keys(marks).length === 0} onClick={() => setMarks({})}>
          Unmark all
        </button>
        <button type="button" className="primary organizer-apply" disabled={!words} onClick={() => setPlanning(true)}>
          {words ? `Apply · ${words}` : "Apply"}
        </button>
      </div>
      <div className="organizer-card">
        <div className="organizer-scroll" ref={box} tabIndex={0} aria-label="Titles" onClick={onClick} onContextMenu={onContextMenu}>
          <div className="organizer-row organizer-head" style={{ ...grid, height: head }}>
            {columns.map((column, index) => (
              <Head
                key={column.key}
                column={column}
                index={index}
                columns={columns}
                sideways={sideways}
                sort={sort}
                up={up}
                onSort={sortBy}
                picking={
                  <>
                    <span className="organizer-count">
                      <b>{shown.length}</b> shown
                    </span>
                    <span className="organizer-count">
                      <b>{pickedCount}</b> picked
                    </span>
                    <span className="organizer-picks">
                      <button type="button" onClick={() => setPicked(new Set(shown.map((row) => row.title.id)))}>
                        Pick all
                      </button>
                      <button type="button" disabled={pickedCount === 0} onClick={() => setPicked(new Set())}>
                        Unpick
                      </button>
                      <Help about="Keys" text={<KeyList />} />
                    </span>
                  </>
                }
              />
            ))}
          </div>
          <div className="organizer-body" style={{ height: shown.length * ROW }}>
            {shown.slice(first, last).map((row, offset) => {
              const index = first + offset;
              const mark = marks[row.title.id] ?? {};
              const classes = [
                "organizer-row",
                `kind-${row.title.kind}`,
                mark.remove ? "marked-remove" : Object.keys(mark).length > 0 ? "marked" : "",
                picked.has(row.title.id) ? "organizer-picked" : "",
                index === at ? "organizer-focus" : "",
              ];
              return (
                <div key={row.title.id} className={classes.filter(Boolean).join(" ")} data-row={index} style={{ ...grid, top: index * ROW }}>
                  {columns.map((column, i) => (
                    <Cell
                      key={column.key}
                      sideways={sideways}
                      column={column}
                      index={i}
                      columns={columns}
                      row={row}
                      mark={mark}
                      tolerance={tolerance(row.title.profile_id)}
                      task={taskOf.get(row.title.id)}
                      refused={refusal(row.title.id)}
                    />
                  ))}
                </div>
              );
            })}
          </div>
        </div>
        <Foot footer={footer} />
      </div>
      {planning && (
        <ApplyList
          plan={plan}
          onClose={() => setPlanning(false)}
          onQueued={(answer, changes) => {
            const left = queued(marks, changes, answer.items);
            const why = new Map<TitleId, string>();
            answer.items.forEach((item, i) => {
              const id = changes[i]?.title_id;
              if (item.refused && id) why.set(id, why.has(id) ? `${why.get(id)}; ${item.refused}` : item.refused);
            });
            setMarks(left);
            setRefused(new Map([...why].map(([id, text]) => [id, { why: text, mark: JSON.stringify(left[id] ?? {}) }])));
            setPlanning(false);
            announceChange();
          }}
        />
      )}
    </section>
  );
}

function Pick(props: {
  label: string;
  all?: string;
  value: string;
  onChange: (value: string) => void;
  choices: readonly (readonly [string, string])[];
}) {
  return (
    <select aria-label={props.label} value={props.value} onChange={(event) => props.onChange(event.target.value)}>
      {props.all !== undefined && <option value="">{props.all}</option>}
      {props.choices.map(([value, label]) => (
        <option key={value} value={value}>
          {label}
        </option>
      ))}
    </select>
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
  sort: Sort;
  up: boolean;
  onSort: (by: Sort) => void;
  picking: ReactNode;
}) {
  const { column, index, columns, sideways, sort, up, onSort, picking } = props;
  const classes = [column.pinned ? "organizer-pin" : "", startsGroup(columns, index) ? "organizer-group" : ""];
  const style = column.pinned ? pinnedLeft(columns, index) : undefined;
  if (column.key === "profile" || column.key === "mediaPath") {
    return (
      <div className={[...classes, "organizer-box"].join(" ")} {...sideways(column.key)}>
        <div className="organizer-track" style={{ width: trackOf(column.values) }}>
          {column.values.map((value, at) => {
            const n = at + 1;
            const key = n <= 9 ? (column.key === "profile" ? String(n) : `⇧${n}`) : undefined;
            return (
              <div key={value} className="angled" title={`${HEADS[column.key]} ${value}`}>
                <span className="angled-name" style={{ transform: `rotate(-${ANGLE}deg)` }}>
                  {value}
                </span>
                {key && <kbd>{key}</kbd>}
              </div>
            );
          })}
        </div>
      </div>
    );
  }
  const right = ["size", "target"].includes(column.key);
  const sorts = column.key === "title" ? "name" : column.key === "resolution" || column.key === "size" || column.key === "target" ? column.key : undefined;
  const label = sorts && (
    <button type="button" className="organizer-sort" onClick={() => onSort(sorts)}>
      {HEADS[column.key]}
      {sort === sorts && <span aria-hidden="true">{up ? " ↑" : " ↓"}</span>}
    </button>
  );
  return (
    <div
      className={[...classes, right ? "organizer-right" : "", column.key === "title" ? "organizer-title-head" : ""].join(" ")}
      style={style}
      aria-sort={sorts && sort === sorts ? (up ? "ascending" : "descending") : undefined}
    >
      {label ?? <span>{HEADS[column.key]}</span>}
      {column.key === "remove" && <kbd>X</kbd>}
      {column.key === "title" && <div className="organizer-picking">{picking}</div>}
    </div>
  );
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
}) {
  const { column, index, columns, row, mark, tolerance, task, refused, sideways } = props;
  const group = startsGroup(columns, index) ? " organizer-group" : "";
  const { title } = row;
  switch (column.key) {
    case "kind":
      return (
        <div className={`organizer-pin kind-word${group}`} style={pinnedLeft(columns, index)}>
          {kindWord(title.kind)}
        </div>
      );
    case "title": {
      const said = refused ? { word: "Refused", why: refused } : task;
      return (
        <div className={`organizer-pin organizer-title${group}`} style={pinnedLeft(columns, index)} title={title.year ? `${title.name} (${title.year})` : title.name}>
          <span className="organizer-name">
            {title.name}
            {title.year != null && <span className="organizer-dim"> {title.year}</span>}
          </span>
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
    case "remove":
      return (
        <div className={`remove-mark${mark.remove ? " remove-on" : ""}${group}`} data-mark="remove" role="button" aria-label="Remove" aria-pressed={!!mark.remove}>
          <Bin />
        </div>
      );
  }
}

function Bin() {
  return (
    <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9.5h6.6L12 4M6.5 6.5v4.5M9.5 6.5v4.5" />
    </svg>
  );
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
  if (pair.now === pair.after) return <b>{say(pair.now)}</b>;
  return (
    <b>
      {say(pair.now)} <span className="organizer-after">→ {say(pair.after)}</span>
    </b>
  );
}

function Foot({ footer }: { footer: ReturnType<typeof footerOf> }) {
  return (
    <footer className="organizer-foot">
      <span className="organizer-foot-label">Profile</span>
      {footer.map(({ id, titles, bytes }) => (
        <span key={id} className="organizer-count" data-foot={`profile:${id}`}>
          {id} <PairWords pair={titles} /> <PairWords pair={bytes} size />
        </span>
      ))}
    </footer>
  );
}

/** The one list of everything Apply does, in three groups, and the one confirmation, which covers the removals. */
function ApplyList({ plan, onClose, onQueued }: { plan: Plan; onClose: () => void; onQueued: (answer: TaskAddOutput, changes: ReturnType<typeof changesOf>) => void }) {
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
  const searches = planned && planned.profiles.reduce((sum, item) => sum + (item.searches ?? 0), 0);
  const deletes = (i: number) => planned?.removals[i]?.deletes_files;
  const bytesWhere = (deleting: boolean) => plan.removals.reduce((sum, row, i) => sum + (deletes(i) === deleting ? row.bytes : 0), 0);
  const removalFiles = removalFilesWords(bytesWhere(true), bytesWhere(false));
  return (
    <Modal label="Apply" className="organizer-dialog" busy={busy} onClose={onClose}>
      <h2>Apply</h2>
      <div className="apply-list">
        <Group
          head={dotJoined([`Profiles · ${plan.profiles.length}`, searches !== undefined && countOf(searches, "search", "searches")])}
          lines={plan.profiles.map(({ row, to }) => [row, `${row.title.profile_id ?? "None"} → ${to}`])}
        />
        <Group
          head={`Moves · ${plan.moves.length} · ${sizeLabel(moved)}`}
          lines={plan.moves.map(({ row, to }) => [row, `${row.media_path_id ?? "None"} → ${to} · ${sizeLabel(row.bytes)}`])}
        />
        <Group head={dotJoined([`Removals · ${removals}`, removalFiles])} lines={plan.removals.map((row, i) => [row, deletes(i) ? sizeLabel(row.bytes) : ""])} />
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

/**
 * `task_add`'s plan of the Profile changes and removals, which says each change's searches and whether
 * a removal deletes files; undefined until it answers. Moves are left out: their plan walks every file.
 * A removal is not confirmed before the plan says whether it deletes files.
 */
function usePlanned(plan: Plan): { planned?: { profiles: TaskAdded[]; removals: TaskAdded[] }; failed?: OperationError } {
  const [planned, setPlanned] = useState<{ profiles: TaskAdded[]; removals: TaskAdded[] }>();
  const [failed, setFailed] = useState<OperationError>();
  const changes = JSON.stringify(changesOf({ profiles: plan.profiles, moves: [], removals: plan.removals }));
  const profiles = plan.profiles.length;
  useEffect(() => {
    const asked = JSON.parse(changes) as AddedChange[];
    if (asked.length === 0) return;
    let current = true;
    call<TaskAddOutput>("task_add", { changes: asked, plan: true }).then(
      (answer) => current && setPlanned({ profiles: answer.items.slice(0, profiles), removals: answer.items.slice(profiles) }),
      (error: unknown) => current && setFailed(toOperationError(error)),
    );
    return () => {
      current = false;
    };
  }, [changes, profiles]);
  return { planned, failed };
}

function Group({ head, lines }: { head: string; lines: [ListedTitle, string][] }) {
  if (lines.length === 0) return null;
  return (
    <section>
      <h3>{head}</h3>
      <ul>
        {lines.map(([row, line]) => (
          <li key={row.title.id}>
            <span>
              {row.title.name}
              {row.title.year != null && <span className="organizer-dim"> {row.title.year}</span>}
            </span>
            <span>{line}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

