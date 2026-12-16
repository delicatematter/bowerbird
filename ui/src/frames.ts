// Frames: one cell per episode on a card and a season's filmstrip. No imports, so
// `node --test` runs its test without a bundler.

/** Past this many episodes the cells would be slivers; a plain bar stands in. */
export const MAX_FRAMES = 24;

/** Past this many frames a strip's episode numbers no longer fit a readable size; its count says the rest. */
export const LABELED_FRAMES = 13;

export type Frame = "held" | "fetching" | "wanted" | "upcoming" | "empty" | "off";

/** One frame each, or undefined past MAX_FRAMES. */
export function framesOf<T>(items: T[]): T[] | undefined {
  return items.length > MAX_FRAMES ? undefined : items;
}

/** A card's frames from its counts: held, then the Parts being fetched, then `rest`, the last `upcoming` not out yet. */
export function countedFrames(total: number, held: number, fetching: number, rest: Frame, upcoming = 0): Frame[] | undefined {
  const frames = Array.from({ length: total }, (_, at): Frame =>
    at < held ? "held" : at < held + fetching ? "fetching" : at >= total - upcoming ? "upcoming" : rest,
  );
  return framesOf(frames);
}
