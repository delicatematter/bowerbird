// Settings > Organizer (#2660): the whole Library in one dense list, marked for a new Profile, a move or a removal.
// Nothing changes until Apply, which queues every mark as one list of Tasks; the top menu's bar shows them run.
import { useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { MAX_PAGE, call } from "../api";
import { ErrorBox, Loading, announceChange, toOperationError, useChoices, useLoad, useMediaPaths } from "../common";
import { Confirm } from "../confirm";
import { DENSE_HEAD, DENSE_ROW, DenseLayout, denseGrid, pinnedLeft, useShownRows, type DenseColumn } from "../dense";
import { Help } from "../help";
import { Modal } from "../modal";
import {
  CHOICES,
  NO_FILTER,
  SORTS,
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
import type { ListedTitle, OperationError, Task, TaskAddOutput, TaskListOutput, TitleId, TitleListOutput } from "../types";
import { HDR_SHORT, KEEP_LABEL, TASK_WORDS, countOf, kindWord, rateLabel, sizeLabel } from "../words";
import { useSettings } from "./SettingsBlocks";

export const ORGANIZER = "organizer";
export const ORGANIZER_PATH = `/settings/${ORGANIZER}`;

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

type Column =
  | DenseColumn & { key: "kind" | "title" | "resolution" | "hdr" | "size" | "target" | "rating" | "remove" | "state" | "pad" }
  | DenseColumn & { key: "profile" | "mediaPath"; value: string };

function columnsOf(profiles: string[], mediaPaths: string[]): Column[] {
  return [
    { key: "kind", width: "44px", pinned: true },
    { key: "title", width: "240px", pinned: true },
    ...profiles.map((value): Column => ({ key: "profile", value, width: "56px" })),
    ...mediaPaths.map((value): Column => ({ key: "mediaPath", value, width: "64px" })),
    { key: "resolution", width: "52px" },
    { key: "hdr", width: "72px" },
    { key: "size", width: "72px" },
    { key: "target", width: "56px" },
    { key: "rating", width: "48px" },
    { key: "remove", width: "56px" },
    { key: "state", width: "72px" },
    { key: "pad", width: "1fr" },
  ];
}

const HEADS: Record<Column["key"], string> = {
  kind: "Kind",
  title: "Title",
  profile: "Profile",
  mediaPath: "Media path",
  resolution: "Res",
  hdr: "HDR",
  size: "Size",
  target: "Target",
  rating: "Rating",
  remove: "Remove",
  state: "State",
  pad: "",
};

const startsGroup = (columns: Column[], index: number) =>
  index > 0 && ["profile", "mediaPath", "resolution", "remove"].includes(columns[index].key) && columns[index - 1].key !== columns[index].key;

const titlesChanged = (change: { kind: string; event?: { name: string } }) =>
  change.kind === "event" && /^(title_|want_|library_|tag_)/.test(change.event?.name ?? "");

export function Organizer() {
  const titles = useLoad("organizer:titles", everyTitle, titlesChanged);
  const choices = useChoices();
  const mediaPaths = useMediaPaths();
  const settings = useSettings();
  const tasks = useLoad(
    "task_list:organizer",
    () => call<TaskListOutput>("task_list", { limit: MAX_PAGE }),
    (change) => change.kind === "nudge" && change.nudge.name === "task",
  );
  if (titles.status === "failed") return <ErrorBox error={titles.error} />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (mediaPaths.status === "failed") return <ErrorBox error={mediaPaths.error} />;
  if (titles.status !== "ready" || choices.status !== "ready" || mediaPaths.status !== "ready") return <Loading />;
  const engine = settings.status === "ready" ? (settings.value.values.engine as { delete_removed_files?: boolean } | undefined) : undefined;
  return (
    <Board
      rows={titles.value}
      profiles={choices.value.profiles.map((profile) => ({ id: profile.id, tolerance: parseFloat(profile.tolerance) || 0 }))}
      mediaPaths={mediaPaths.value.media_paths}
      deletes={engine?.delete_removed_files === true}
      tasks={tasks.status === "ready" ? tasks.value.items : []}
    />
  );
}

function Board(props: {
  rows: ListedTitle[];
  profiles: { id: string; tolerance: number }[];
  mediaPaths: Parameters<typeof footerOf>[3];
  deletes: boolean;
  tasks: Task[];
}) {
  const { rows, profiles, mediaPaths, deletes, tasks } = props;
  const profileIds = useMemo(() => profiles.map((profile) => profile.id), [profiles]);
  const pathIds = useMemo(() => mediaPaths.map((path) => path.media_path_id), [mediaPaths]);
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

  const now = Date.now();
  const shown = useMemo(
    () => sorted(rows.filter((row) => passes(row, filter, marks, tolerance, now)), sort, up),
    [rows, filter, sort, up, marks],
  );
  const plan = useMemo(() => planOf(marks, rows), [marks, rows]);
  const footer = useMemo(() => footerOf(rows, marks, profileIds, mediaPaths, deletes), [rows, marks, profileIds, mediaPaths, deletes]);
  const genres = useMemo(() => [...new Set(rows.flatMap((row) => (row.title.genre ? [row.title.genre] : [])))].sort(), [rows]);
  const taskOf = useMemo(() => new Map(tasks.map((task) => [task.change.title_id, task])), [tasks]);

  const columns = useMemo(() => columnsOf(profileIds, pathIds), [profileIds, pathIds]);
  const box = useRef<HTMLDivElement>(null);
  const [first, last] = useShownRows(box, shown.length, DENSE_ROW);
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
    const top = next * DENSE_ROW;
    const head = DENSE_HEAD;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + DENSE_ROW + head > element.scrollTop + element.clientHeight) element.scrollTop = top + DENSE_ROW + head - element.clientHeight;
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
  const grid = denseGrid(columns);

  const bars = (
    <>
      <div className="dense-bar">
        <h1 className="dense-title">Organizer</h1>
        <input
          type="search"
          aria-label="Name"
          placeholder="Filter"
          value={filter.name}
          onChange={(event) => setOne("name")(event.target.value)}
          autoComplete="off"
        />
        <Pick label="Kind" all="All kinds" value={filter.kind} onChange={setOne("kind")} choices={CHOICES.kind} />
        <Pick label="Profile" all="All Profiles" value={filter.profile} onChange={setOne("profile")} choices={profileIds.map((id) => [id, id])} />
        <Pick label="Media path" all="All Media paths" value={filter.mediaPath} onChange={setOne("mediaPath")} choices={pathIds.map((id) => [id, id])} />
        <Pick label="Genre" all="All genres" value={filter.genre} onChange={setOne("genre")} choices={genres.map((genre) => [genre, genre])} />
        <Pick label="Year" all="All years" value={filter.year} onChange={setOne("year")} choices={CHOICES.year} />
        <Pick label="Rating" all="All ratings" value={filter.rating} onChange={setOne("rating")} choices={CHOICES.rating} />
        <Pick label="Size" all="All sizes" value={filter.size} onChange={setOne("size")} choices={CHOICES.size} />
        <Pick label="Resolution" all="All resolutions" value={filter.resolution} onChange={setOne("resolution")} choices={CHOICES.resolution} />
        <Pick label="HDR" all="Any HDR" value={filter.hdr} onChange={setOne("hdr")} choices={CHOICES.hdr} />
        <Pick label="Target" all="Any target" value={filter.target} onChange={setOne("target")} choices={CHOICES.target} />
        <Pick label="Added" all="Added any time" value={filter.added} onChange={setOne("added")} choices={CHOICES.added} />
      </div>
      <div className="dense-bar">
        <span className="dense-count">
          <b>{shown.length}</b> shown
        </span>
        <span className="dense-count">
          <b>{pickedCount}</b> picked
        </span>
        <button type="button" onClick={() => setPicked(new Set(shown.map((row) => row.title.id)))}>
          Pick all
        </button>
        <button type="button" disabled={pickedCount === 0} onClick={() => setPicked(new Set())}>
          Unpick
        </button>
        <Help about="Keys" text={<KeyList />} />
        <Pick label="Marks" all="Marked or not" value={filter.state} onChange={setOne("state")} choices={CHOICES.state} />
        <Pick label="Sort" value={sort} onChange={(value) => setSort(value as Sort)} choices={SORTS} />
        <button type="button" aria-label={up ? "Ascending" : "Descending"} onClick={() => setUp(!up)}>
          {up ? "↑" : "↓"}
        </button>
        <button type="button" disabled={!filtered} onClick={() => setFilter(NO_FILTER)}>
          Clear filters
        </button>
        <span className="dense-spring" />
        <button type="button" disabled={Object.keys(marks).length === 0} onClick={() => setMarks({})}>
          Unmark all
        </button>
        <button type="button" className="dense-apply" disabled={!words} onClick={() => setPlanning(true)}>
          {words ? `Apply · ${words}` : "Apply"}
        </button>
      </div>
    </>
  );

  const foot = <Foot footer={footer} />;

  return (
    <DenseLayout label="Organizer" bars={bars} foot={foot}>
      <div className="dense-scroll organizer" ref={box} tabIndex={0} aria-label="Titles" onClick={onClick} onContextMenu={onContextMenu}>
        <div className="dense-row dense-head" style={grid}>
          {columns.map((column, index) => (
            <Head key={`${column.key}:${"value" in column ? column.value : ""}`} column={column} index={index} columns={columns} />
          ))}
        </div>
        <div className="dense-body" style={{ height: shown.length * DENSE_ROW }}>
          {shown.slice(first, last).map((row, offset) => {
            const index = first + offset;
            const mark = marks[row.title.id] ?? {};
            const classes = [
              "dense-row",
              `kind-${row.title.kind}`,
              mark.remove ? "marked-remove" : Object.keys(mark).length > 0 ? "marked" : "",
              picked.has(row.title.id) ? "dense-picked" : "",
              index === at ? "dense-focus" : "",
            ];
            return (
              <div key={row.title.id} className={classes.filter(Boolean).join(" ")} data-row={index} style={{ ...grid, top: index * DENSE_ROW }}>
                {columns.map((column, i) => (
                  <Cell
                    key={`${column.key}:${"value" in column ? column.value : ""}`}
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
    </DenseLayout>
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
    <span className="dense-keys">
      {KEYS.map(([key, does]) => (
        <span key={key}>
          <kbd>{key}</kbd> {does}
        </span>
      ))}
    </span>
  );
}

function Head({ column, index, columns }: { column: Column; index: number; columns: Column[] }) {
  const classes = [column.pinned ? "dense-pin" : "", startsGroup(columns, index) ? "dense-group" : ""];
  const style = column.pinned ? pinnedLeft(columns, index) : undefined;
  if (column.key === "profile" || column.key === "mediaPath") {
    const same = columns.filter((c) => c.key === column.key);
    const n = same.indexOf(column) + 1;
    const key = n <= 9 ? (column.key === "profile" ? String(n) : `⇧${n}`) : undefined;
    return (
      <div className={[...classes, "dense-center"].join(" ")} title={`${HEADS[column.key]} ${column.value}`}>
        <span className="dense-head-name">{column.value}</span>
        {key && <kbd>{key}</kbd>}
      </div>
    );
  }
  const right = ["size", "target", "rating"].includes(column.key);
  return (
    <div className={[...classes, right ? "dense-right" : ""].join(" ")} style={style}>
      <span>{HEADS[column.key]}</span>
      {column.key === "remove" && <kbd>X</kbd>}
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
  task: Task | undefined;
  refused: string | undefined;
}) {
  const { column, index, columns, row, mark, tolerance, task, refused } = props;
  const group = startsGroup(columns, index) ? " dense-group" : "";
  const { title } = row;
  switch (column.key) {
    case "kind":
      return (
        <div className={`dense-pin kind-word${group}`} style={pinnedLeft(columns, index)}>
          {kindWord(title.kind)}
        </div>
      );
    case "title":
      return (
        <div className={`dense-pin organizer-title${group}`} style={pinnedLeft(columns, index)} title={title.year ? `${title.name} (${title.year})` : title.name}>
          {title.name}
          {title.year != null && <span className="dense-dim"> {title.year}</span>}
        </div>
      );
    case "profile":
    case "mediaPath": {
      const now = column.key === "profile" ? title.profile_id : row.media_path_id;
      const to = column.key === "profile" ? mark.profile : mark.mediaPath;
      const state = column.value === now ? (to && to !== now ? "was" : "now") : to === column.value ? "to" : "";
      const name = `${HEADS[column.key]} ${column.value}`;
      return (
        <div
          className={`dot${state ? ` dot-${state}` : ""}${group}`}
          data-mark={column.key}
          data-value={column.value}
          role="button"
          aria-label={name}
          aria-pressed={state === "to"}
          title={name}
        />
      );
    }
    case "resolution":
      return <div className={`dense-dim${group}`}>{row.held ? (row.resolution ?? "?") : ""}</div>;
    case "hdr":
      return <div className="dense-dim">{row.hdr ? HDR_SHORT[row.hdr] : ""}</div>;
    case "size":
      return <div className="dense-right dense-dim">{row.bytes > 0 ? sizeLabel(row.bytes) : ""}</div>;
    case "target": {
      const off = offTarget(row);
      if (off === undefined) return <div />;
      const side = targetSide(row, tolerance);
      return (
        <div className={`dense-right ${side === "on" ? "dense-dim" : "off-target"}`} title={[rateLabel(row.per_hour ?? 0), rateLabel(row.target ?? 0)].join(" / ")}>
          {off > 0 ? "+" : off < 0 ? "−" : ""}
          {Math.abs(off)}%
        </div>
      );
    }
    case "rating":
      return <div className="dense-right dense-dim">{title.rating != null ? title.rating.toFixed(1) : ""}</div>;
    case "remove":
      return <div className={`remove-mark${mark.remove ? " remove-on" : ""}${group}`} data-mark="remove" role="button" aria-label="Remove" aria-pressed={!!mark.remove} />;
    case "state":
      return <div className="task-word">{refused ? <Said word="Refused" why={refused} about={title.name} /> : task ? <Said word={TASK_WORDS[task.state]} why={task.reason} about={title.name} /> : null}</div>;
    case "pad":
      return <div />;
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
  if (pair.now === pair.after) return <b>{say(pair.now)}</b>;
  return (
    <b>
      {say(pair.now)} <span className="dense-after">→ {say(pair.after)}</span>
    </b>
  );
}

function Foot({ footer }: { footer: ReturnType<typeof footerOf> }) {
  return (
    <>
      <div className="dense-foot-line">
        <span className="dense-foot-label">Profile</span>
        {footer.profiles.map(({ id, titles, bytes }) => (
          <span key={id} className="dense-count" data-foot={`profile:${id}`}>
            {id} <PairWords pair={titles} /> <PairWords pair={bytes} size />
          </span>
        ))}
      </div>
      <div className="dense-foot-line">
        <span className="dense-foot-label">Used</span>
        {footer.mediaPaths.map(({ id, bytes }) => (
          <span key={id} className="dense-count" data-foot={`used:${id}`}>
            {id} <PairWords pair={bytes} size />
          </span>
        ))}
      </div>
      <div className="dense-foot-line">
        <span className="dense-foot-label">Free</span>
        {footer.disks.map(({ ids, free }) => (
          <span key={ids.join("+")} className="dense-count" data-foot={`free:${ids.join("+")}`}>
            {ids.join(" + ")} <PairWords pair={free} size />
          </span>
        ))}
      </div>
    </>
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
  const freed = plan.removals.reduce((sum, row) => sum + row.bytes, 0);
  return (
    <Modal label="Apply" className="dense-dialog" busy={busy} onClose={onClose}>
      <h2>Apply</h2>
      <div className="apply-list">
        <Group head={`Profiles · ${plan.profiles.length}`} lines={plan.profiles.map(({ row, to }) => [row, `${row.title.profile_id ?? "None"} → ${to}`])} />
        <Group
          head={`Moves · ${plan.moves.length} · ${sizeLabel(moved)}`}
          lines={plan.moves.map(({ row, to }) => [row, `${row.media_path_id ?? "None"} → ${to} · ${sizeLabel(row.bytes)}`])}
        />
        <Group head={`Removals · ${removals} · ${sizeLabel(freed)}`} lines={plan.removals.map((row) => [row, sizeLabel(row.bytes)])} />
      </div>
      {error && <ErrorBox error={error} />}
      <div className="apply-actions">
        {removals > 0 ? (
          <Confirm action={`Apply and remove ${countOf(removals, "Title")}`} onConfirm={apply} onBack={onClose} busy={busy} as="div" />
        ) : (
          <>
            <button type="button" className="dense-apply" disabled={busy} onClick={apply}>
              Apply
            </button>
            <button type="button" disabled={busy} onClick={onClose}>
              {KEEP_LABEL}
            </button>
          </>
        )}
      </div>
    </Modal>
  );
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
              {row.title.year != null && <span className="dense-dim"> {row.title.year}</span>}
            </span>
            <span>{line}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

