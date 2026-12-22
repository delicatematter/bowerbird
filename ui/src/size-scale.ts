// A file's size against its Level's sizes, for the slider on a Title's page. Whole bytes for one running time; nothing
// here judges a Release.
import type { LevelSummary, TitleFile } from "./types.ts";
import { perHour } from "./words.ts";

/** What a Level takes in a file of one running time. Null: no limit, or nothing to aim for. */
export type Sizes = { min: number | null; max: number | null; target: number | null; onTarget: Span | null };

type Span = { from: number; to: number };

export function sizesAt(level: LevelSummary, seconds: number): Sizes {
  const { min, max, target, on_target_min, on_target_max } = level.two_hours;
  const size = (twoHours: Parameters<typeof perHour>[0]) => {
    const rate = perHour(twoHours);
    return rate === null ? null : (rate * seconds) / 3600;
  };
  const [from, to] = [size(on_target_min), size(on_target_max)];
  return { min: size(min), max: size(max), target: size(target), onTarget: from === null || to === null ? null : { from, to } };
}

/** The Level a file is held to: the one it meets, else the Profile's best. */
export const levelOf = (levels: LevelSummary[], file?: Pick<TitleFile, "level">): LevelSummary | undefined =>
  (file?.level != null ? levels[file.level - 1] : undefined) ?? levels[0];

/** Room past the largest size drawn, so the range is seen to end. */
const ROOM = 1.12;

/** Where the scale ends, in bytes; it starts at none. */
export const scaleTo = (sizes: Sizes[], held: number[] = []): number =>
  Math.max(0, ...sizes.flatMap(({ max, target, onTarget }) => [max ?? 0, target ?? 0, onTarget?.to ?? 0]), ...held) * ROOM;

/** A row's slider: `most`, the largest file any row holds, stands at the same place on each, so rows read against each other. */
export const rowScale = (sizes: Sizes, most: number): number => Math.max(sizes.target ?? sizes.max ?? 0, most) * 1.35;

/** Whether a file at `held` bytes is over, under or on its Level's target. */
export const against = ({ min, max, onTarget }: Sizes, held: number): "over" | "under" | "on" =>
  held > (onTarget?.to ?? max ?? Infinity) ? "over" : held < (onTarget?.from ?? min ?? 0) ? "under" : "on";

/** The parts of the track in percent. With no upper limit the range runs to its end. */
export function placedOn(scale: number, sizes: Sizes, held?: number): { range: Span; target: Span | null; at: number | null } {
  const at = (bytes: number) => (scale > 0 ? Math.min(100, Math.max(0, (bytes / scale) * 100)) : 0);
  return {
    range: { from: at(sizes.min ?? 0), to: sizes.max === null ? 100 : at(sizes.max) },
    target: sizes.onTarget && { from: at(sizes.onTarget.from), to: at(sizes.onTarget.to) },
    at: held === undefined ? null : at(held),
  };
}

export type HeldSize = { bytes: number; seconds: number; level: number | null };

/** Each Part's held bytes and running time, its pieces added up; one with an unread running time is left out. */
export function heldSizes(files: TitleFile[]): HeldSize[] {
  const byPart = new Map<string, HeldSize & { whole: boolean }>();
  for (const file of files) {
    const before = byPart.get(file.part_id);
    // Two whole copies of one Part are not one file: the first stands for it.
    if (before && file.piece == null) continue;
    byPart.set(file.part_id, {
      bytes: (before?.bytes ?? 0) + file.bytes,
      seconds: (before?.seconds ?? 0) + (file.running_seconds ?? 0),
      level: before?.level ?? file.level,
      whole: (before?.whole ?? true) && !!file.running_seconds && !file.not_found,
    });
  }
  return [...byPart.values()].filter((held) => held.whole).map(({ bytes, seconds, level }) => ({ bytes, seconds, level }));
}

/** A show's average episode, at the Level most of its files meet. */
export function averageOf(held: HeldSize[]): HeldSize | undefined {
  if (held.length === 0) return undefined;
  const mean = (of: (one: HeldSize) => number) => held.reduce((sum, one) => sum + of(one), 0) / held.length;
  const levels = new Map<number | null, number>();
  for (const { level } of held) levels.set(level, (levels.get(level) ?? 0) + 1);
  const [level] = [...levels].sort((a, b) => b[1] - a[1])[0];
  return { bytes: mean((one) => one.bytes), seconds: mean((one) => one.seconds), level };
}

/** Whether its files are, on average, larger than their Level aims for. */
export function overTarget(levels: LevelSummary[], files: TitleFile[]): boolean {
  const held = averageOf(heldSizes(files));
  const level = levelOf(levels, held);
  const target = held && level && sizesAt(level, held.seconds).target;
  return !!target && held.bytes > target;
}
