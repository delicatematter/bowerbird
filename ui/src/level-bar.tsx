// A Level's size range drawn as a bar: minimum, target and maximum per hour on a log scale
// every bar of a page shares, so Profiles compare at a glance.
import type { CSSProperties, ReactNode } from "react";
import { AddEntryButton, FieldError, HelpMark, Input, RemoveButton, type InputProps } from "./fields";
import { rowAdded, rowRemoved, rowSet } from "./draft";
import { Help } from "./help";
import { at, withAt } from "./tree";
import type { LevelSummary } from "./types";
import { choiceWords, perHour, PREFER_HDR_WORD, rateBytes, rateLabel, sizeLabel } from "./words";

/** Bytes per hour; null for none. */
export type Marks = { min: number | null; target: number | null; max: number | null };

/** The ends of a log scale in bytes per hour. */
export type Scale = { lo: number; hi: number };

// Three decades from 250MB/h: a small 720p Level and the largest remux both sit well inside.
// Fixed rather than fitted to the page, so a dragged handle never moves the scale under it.
const LO = 250e6;
const HI = 250e9;

/** The fixed scale, widened to any value outside it. */
export function scaleOf(values: (number | null)[]): Scale {
  const shown = values.filter((v): v is number => v != null && v > 0);
  return { lo: Math.min(LO, ...shown), hi: Math.max(HI, ...shown) };
}

/** Where `bytes` sits on `scale`, 0 to 1; 0 and below sit at the left end. */
export function place(bytes: number, scale: Scale): number {
  if (bytes <= 0) return 0;
  const f = (Math.log(bytes) - Math.log(scale.lo)) / (Math.log(scale.hi) - Math.log(scale.lo));
  return Math.min(1, Math.max(0, f));
}

/** The bytes per hour at `fraction` of `scale`, to two significant digits as a person would write it. */
export function bytesAt(fraction: number, scale: Scale): number {
  const bytes = Math.exp(Math.log(scale.lo) + fraction * (Math.log(scale.hi) - Math.log(scale.lo)));
  return Number(bytes.toPrecision(2));
}

/**
 * The two-significant-digit value one step from `bytes`: 23GB/h goes to 24GB/h or 22GB/h, 10GB/h down to 9.9GB/h.
 * An arrow key moves by this, since one of the range input's steps is finer than two digits and would round back.
 */
export function nextValue(bytes: number, up: boolean): number {
  let place = 10 ** (Math.floor(Math.log10(bytes)) - 1);
  let digits = Math.round(bytes / place) + (up ? 1 : -1);
  if (digits > 99) [digits, place] = [10, place * 10];
  if (digits < 10) [digits, place] = [99, place / 10];
  return Number((digits * place).toPrecision(2));
}

/** A Level's sizes in force, per hour: `two_hours` has the defaults filled in. */
export function marksOf(level: LevelSummary): Marks {
  return { min: perHour(level.two_hours.min), target: perHour(level.two_hours.target), max: perHour(level.two_hours.max) };
}

/** A mark's number: a Rate, or for a film's running time the size it comes to (ui.md). */
const markLabel = (minutes?: number | null) => (minutes ? (bytesPerHour: number) => sizeLabel((bytesPerHour * minutes) / 60) : rateLabel);

const pct = (fraction: number) => `${(fraction * 100).toFixed(2)}%`;

/** Decades inside the scale: 1GB/h, 10GB/h, 100GB/h. */
function ticks(scale: Scale): number[] {
  const out: number[] = [];
  for (let decade = 10 ** Math.ceil(Math.log10(scale.lo)); decade < scale.hi; decade *= 10) if (decade > scale.lo) out.push(decade);
  return out;
}

/** The scale's decades, labeled, over a column of bars; the unit's help mark follows the last label. */
export function LevelAxis({ scale }: { scale: Scale }) {
  const all = ticks(scale);
  return (
    <div className="level-axis">
      {all.map((tick, index) => (
        <span key={tick} style={{ left: pct(place(tick, scale)) }}>
          <span aria-hidden="true">{rateLabel(tick)}</span>
          {index === all.length - 1 && (
            <span className="level-axis-help">
              <Help text="Size per hour of running time" about="GB/h" />
            </span>
          )}
        </span>
      ))}
    </div>
  );
}

/**
 * One Level's bar. An end that is null runs open to the edge; a null target draws no mark. `labels`: the three
 * numbers at their marks, the target's above, the ends' below and pointing away from each other, so they never meet.
 * `children` lie over the track, as the editor's handles do. `minutes`: a film's running time, which the numbers
 * read in.
 */
export function LevelBar(props: { marks: Marks; scale: Scale; labels?: boolean; minutes?: number | null; children?: ReactNode }) {
  const { marks, scale, labels = true } = props;
  const label = markLabel(props.minutes);
  const from = marks.min == null ? 0 : place(marks.min, scale);
  const to = marks.max == null ? 1 : place(marks.max, scale);
  const open = `${marks.min == null ? " open-start" : ""}${marks.max == null ? " open-end" : ""}`;
  const target = marks.target == null ? null : place(marks.target, scale);
  // A label near an edge turns inward rather than spill past it.
  const minStyle: CSSProperties = from < 0.12 ? { left: 0 } : { right: pct(1 - from) };
  const maxStyle: CSSProperties = to > 0.88 ? { right: 0 } : { left: pct(to) };
  return (
    <div className={`level-bar${labels ? " labeled" : ""}`}>
      {labels && target != null && marks.target != null && (
        <span className="level-label level-label-target" style={{ left: pct(target), transform: `translateX(-${pct(target)})` }}>
          <span className="visually-hidden">target </span>
          {label(marks.target)}
        </span>
      )}
      <div className="level-track" data-mark="track">
        {ticks(scale).map((tick) => (
          <span key={tick} className="level-tick" data-mark="tick" style={{ left: pct(place(tick, scale)) }} />
        ))}
        <span className={`level-range${open}`} data-mark="range" style={{ left: pct(from), width: pct(Math.max(0, to - from)) }} />
        {target != null && <span className="level-target" data-mark="target" style={{ left: pct(target) }} />}
        {props.children}
      </div>
      {labels && marks.min != null && (
        <span className="level-label level-label-min" style={minStyle}>
          <span className="visually-hidden">min </span>
          {label(marks.min)}
        </span>
      )}
      {labels && marks.max != null && (
        <span className="level-label level-label-max" style={maxStyle}>
          <span className="visually-hidden">max </span>
          {label(marks.max)}
        </span>
      )}
    </div>
  );
}

/** A Level's resolution and its bar, one line of a Profile: the one way a page shows a Level's range (#1851). */
export function LevelLine({ level, scale, minutes }: { level: LevelSummary; scale: Scale; minutes?: number | null }) {
  return (
    <div className="level-line">
      <span className="level-name">
        {choiceWords(level.resolution)}
        {level.prefer_hdr && <span className="level-hdr">{PREFER_HDR_WORD}</span>}
      </span>
      <LevelBar marks={marksOf(level)} scale={scale} minutes={minutes} />
    </div>
  );
}

/** A Profile's Levels, best first, each a `LevelLine`, on the page's one scale (ui.md). */
export function ProfileLevels({ levels, minutes }: { levels: LevelSummary[]; minutes?: number | null }) {
  const scale = scaleOf(levels.flatMap((level) => Object.values(marksOf(level))));
  return (
    <div className="profile-levels">
      {levels.map((level, index) => (
        <LevelLine key={index} level={level} scale={scale} minutes={minutes} />
      ))}
    </div>
  );
}

const STEPS = 1000;
/** An arrow key's direction: true is up. */
const ARROWS = new Map([["ArrowRight", true], ["ArrowUp", true], ["ArrowLeft", false], ["ArrowDown", false]]);
const ENDS = ["min", "target", "max"] as const;
/** The editor's columns before the bar, in the order a Level is read out. */
const COLUMNS = ["resolution", ...ENDS, "prefer_hdr"] as const;
type End = (typeof ENDS)[number];

/** As written: a Rate that does not parse reads as unset until it does. */
const written = (row: unknown, end: End) => {
  const text = at(row, end);
  return typeof text === "string" ? rateBytes(text) : null;
};

/**
 * A Profile's Levels: per row its resolution, the three Rates as text, and the bar with a handle for each, in step.
 * An unset end's handle waits at its edge, an unset target's midway, drawn hollow; moving one writes it.
 */
export function LevelsInput({ field, value, disabled, errors, onChange }: InputProps) {
  const rows = Array.isArray(value) ? value : [];
  const item = field.item;
  if (!item) return null;
  const columns = Object.fromEntries(item.fields.map((column) => [column.key, column]));
  const scale = scaleOf(rows.flatMap((row) => ENDS.map((end) => written(row, end))));
  const label = field.key;
  const errorAt = (index: number, key?: string) => errors.errorOf(key ? `${label}.${index}.${key}` : `${label}.${index}`);
  // As Profile::validate refuses it, shown as the handles cross rather than after Save (#1886).
  const rowError = (row: unknown, index: number) => {
    const [min, max] = [written(row, "min"), written(row, "max")];
    return errorAt(index) ?? (min != null && max != null && min > max ? "min over max" : undefined);
  };
  const cell = (row: unknown, index: number, key: string) => {
    const column = columns[key];
    if (!column) return null;
    const error = errorAt(index, key);
    return (
      <td key={key} data-label={key}>
        <Input
          field={column}
          value={at(row, key)}
          disabled={disabled}
          label={`${label} ${index + 1} ${key}`}
          onChange={(v) => onChange(rowSet(rows, index, withAt(row, key, v)))}
        />
        {error && <FieldError>{error}</FieldError>}
      </td>
    );
  };
  return (
    <div className="table-scroll level-table" role="group" aria-label={label}>
      <table className="list rows stack level-rows">
        {rows.length > 0 && (
          <thead>
            <tr>
              {COLUMNS.map((key) => (
                <th key={key}>
                  <code>{key}</code>
                  {columns[key] && <HelpMark field={columns[key]} name={key} />}
                </th>
              ))}
              <th className="level-bar-cell">
                <LevelAxis scale={scale} />
              </th>
              <th />
            </tr>
          </thead>
        )}
        <tbody>
          {rows.map((row, index) => (
            <tr key={index}>
              {COLUMNS.map((key) => cell(row, index, key))}
              <td className="level-bar-cell">
                <Handles row={row} name={`${label} ${index + 1}`} scale={scale} disabled={disabled} onChange={(next) => onChange(rowSet(rows, index, next))} />
                {rowError(row, index) && <FieldError>{rowError(row, index)}</FieldError>}
              </td>
              <td className="row-end">
                <RemoveButton label={`${label} ${index + 1}`} disabled={disabled} onRemove={() => onChange(rowRemoved(rows, index))} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <AddEntryButton label={label} disabled={disabled} onAdd={() => onChange(rowAdded(rows, item))} />
    </div>
  );
}

/** The bar of one Level as written, a range input per end stacked on its track. */
function Handles(props: { row: unknown; name: string; scale: Scale; disabled: boolean; onChange: (row: unknown) => void }) {
  const { row, scale } = props;
  const marks: Marks = { min: written(row, "min"), target: written(row, "target"), max: written(row, "max") };
  const stepOf = (end: End, fallback: number) => {
    const bytes = marks[end];
    return Math.round((bytes == null ? fallback : place(bytes, scale)) * STEPS);
  };
  const min = stepOf("min", 0);
  const max = stepOf("max", 1);
  const positions: Record<End, number> = { min, max, target: stepOf("target", (min + max) / 2 / STEPS) };
  const write = (end: End, bytes: number) => {
    // The ends never cross, and the target stays between them.
    const floor = end === "min" ? 0 : (marks.min ?? 0);
    const ceiling = end === "max" ? Infinity : (marks.max ?? Infinity);
    props.onChange(withAt(row, end, rateLabel(Math.min(ceiling, Math.max(floor, bytes)))));
  };
  const step = (end: End, up: boolean) => {
    const from = marks[end] ?? bytesAt(positions[end] / STEPS, scale);
    write(end, Math.min(scale.hi, Math.max(scale.lo, nextValue(from, up))));
  };
  return (
    <LevelBar marks={marks} scale={scale} labels={false}>
      {ENDS.map((end) => (
        <input
          key={end}
          type="range"
          className={`level-handle level-handle-${end}${marks[end] == null ? " unset" : ""}`}
          min={0}
          max={STEPS}
          step={1}
          value={positions[end]}
          aria-label={`${props.name} ${end} handle`}
          aria-valuetext={marks[end] == null ? "unset" : rateLabel(marks[end])}
          disabled={props.disabled}
          onChange={(event) => write(end, bytesAt(Number(event.target.value) / STEPS, scale))}
          onKeyDown={(event) => {
            const up = ARROWS.get(event.key);
            if (up == null) return;
            event.preventDefault();
            step(end, up);
          }}
        />
      ))}
    </LevelBar>
  );
}
