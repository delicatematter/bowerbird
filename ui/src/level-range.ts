// A Profile Level's sizes as the Tuner draws them. Bytes per hour throughout; nothing here judges a Release.
import type { Level } from "./types.ts";
import { rateBytes } from "./words.ts";

/** What a Level takes, a missing end filled from its target as `Level::ends` does. Null: no limit, or nothing to aim for. */
export type LevelRange = { min: number | null; aim: number | null; max: number | null; /** The band's half width; 0 where the largest wins, which has no band. */ band: number };

export function levelRange(level: Level, tolerancePercent: number): LevelRange {
  const rate = (text: string | null | undefined) => (text == null ? null : rateBytes(text));
  const target = rate(level.target);
  const min = rate(level.min) ?? (target === null ? null : target / 2);
  const max = rate(level.max) ?? (target === null ? null : target * 2);
  // No target: the largest wins (`Level::takes_largest`).
  return { min, aim: target ?? max, max, band: target === null ? 0 : (target * tolerancePercent) / 100 };
}

/**
 * The one scale every track is drawn on, in bytes per hour. Logarithmic: on an even scale every 1080p Level is
 * squeezed into the first fifth. A size outside it stands at its end.
 */
const SCALE = { from: 0.5e9, to: 50e9 };

/** Where `size` stands on the track, in percent. */
export function placeOn(size: number): number {
  if (size <= SCALE.from) return 0;
  if (size >= SCALE.to) return 100;
  return (Math.log(size / SCALE.from) / Math.log(SCALE.to / SCALE.from)) * 100;
}

/** The sizes the scale names, in GB per hour. */
export const MEASURES = [1, 2, 5, 10, 20, 50].map((gb) => ({ gb, at: placeOn(gb * 1e9) }));

type Span = { from: number; to: number };

/** The bar, the band inside it and the tick, in percent of the track. No lower limit starts at its left edge, no upper one ends at its right. */
export function trackOf(range: LevelRange): { bar: Span; band: Span | null; tick: number | null } {
  const bar = { from: range.min === null ? 0 : placeOn(range.min), to: range.max === null ? 100 : placeOn(range.max) };
  bar.to = Math.max(bar.from, bar.to);
  if (range.aim === null) return { bar, band: null, tick: null };
  const inside = (size: number) => Math.min(bar.to, Math.max(bar.from, placeOn(size)));
  const band = range.band > 0 ? { from: inside(range.aim - range.band), to: inside(range.aim + range.band) } : null;
  return { bar, band, tick: placeOn(range.aim) };
}

/** The bytes of a file `minutes` long at each of a Level's sizes. */
export function sizesFor(range: LevelRange, minutes: number): { min: number | null; aim: number | null; max: number | null } {
  const size = (perHour: number | null) => (perHour === null ? null : (perHour * minutes) / 60);
  return { min: size(range.min), aim: size(range.aim), max: size(range.max) };
}
