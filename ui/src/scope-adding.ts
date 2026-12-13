// Apart from scope.tsx, with type-only imports, so `node --test` strips them and runs its
// test without a bundler.
import type { Part, PartGroup, PartNumber, Scope } from "./types";

/**
 * The Scope that adds `target` (a season, or one episode of it) to a show's Parts not
 * skipped. want_add replaces the Scope and skips every Part outside it, files or not, so
 * what is held or wanted must be named too. A season goes whole, which takes its later
 * episodes, only when it is the target, or was whole before and is not all in the Library:
 * a held season goes by its episodes, so the picker does not show it as asked for. Its
 * later episodes then join only through `future`.
 */
export function scopeAdding(seasons: PartGroup[], target: { season: number; number?: number }, base: Scope): Scope {
  const takes = (part: Part) =>
    part.state !== "skipped" ||
    (part.season === target.season && (target.number === undefined || part.number === target.number));
  const wasWhole = (season: number) =>
    base.selection === "all" ? season !== 0 || !!base.specials : base.selection.seasons.includes(season);
  const whole: number[] = [];
  const chosen: PartNumber[] = [];
  for (const { season, parts } of seasons) {
    if (season == null) continue;
    const taken = parts.filter(takes);
    const held = parts.every((part) => part.state === "available");
    const asked = (wasWhole(season) && !held) || (season === target.season && target.number === undefined);
    if (asked && taken.length === parts.length) whole.push(season);
    else for (const part of taken) if (part.number != null) chosen.push({ season, number: part.number });
  }
  return { ...base, selection: { seasons: whole, parts: chosen } };
}
