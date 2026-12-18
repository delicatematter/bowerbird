// A Level's size range drawn as a bar: minimum, target and maximum per hour on a log scale
// every bar of a page shares, so Profiles compare at a glance.
import type { CSSProperties } from "react";
import type { LevelSummary } from "./types";
import { choiceWords, perHour, PREFER_HDR_WORD, rateLabel, sizeLabel } from "./words";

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

/**
 * One Level's bar. An end that is null runs open to the edge; a null target draws no mark. `labels`: the three
 * numbers at their marks, the target's above, the ends' below and pointing away from each other, so they never meet.
 * `minutes`: a film's running time, which the numbers read in.
 */
export function LevelBar(props: { marks: Marks; scale: Scale; labels?: boolean; minutes?: number | null }) {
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
