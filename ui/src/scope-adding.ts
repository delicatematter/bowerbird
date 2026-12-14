// Apart from scope.tsx, with type-only imports, so `node --test` strips them and runs its
// test without a bundler.
import type { Part, PartNumber, Scope } from "./types";

/**
 * Whether a known episode is in the Scope's Selection; `future` only reaches later ones. The
 * server's `Scope::includes` for a Part known now: both are tested on
 * crates/bowerbird-core/src/scope-includes.cases.json.
 */
export function inScope(scope: Scope, episode: PartNumber): boolean {
  const selection = scope.selection;
  if (selection === "all") return !!scope.specials || episode.season !== 0;
  return (
    selection.seasons.includes(episode.season) ||
    selection.parts.some((p) => p.season === episode.season && p.number === episode.number)
  );
}

/** Episodes not held, by whether the Scope wants them. */
export function scopeCounts(scope: Scope, episodes: (PartNumber & { held?: boolean })[]): { wanted: number; skipped: number } {
  const open = episodes.filter((episode) => !episode.held);
  const wanted = open.filter((episode) => inScope(scope, episode)).length;
  return { wanted, skipped: open.length - wanted };
}

/**
 * The Scope that adds `target` (a season, or one episode of it) to a show's Parts not
 * skipped. want_add widens the Want's Scope to the union with this one, so naming what is
 * held or wanted only makes the dialog count it (#1065 replaces this with clickable
 * seasons). A season goes whole, which takes its later
 * episodes, only when it is the target, or was whole before and is not all in the Library:
 * a held season goes by its episodes, so the picker does not show it as asked for. Its
 * later episodes then join only through `future`. A season without `parts` is all skipped,
 * as `title_get` serves it with `held_or_wanted`.
 */
export function scopeAdding(
  seasons: { season: number | null; parts?: Part[] | null }[],
  target: { season: number; number?: number },
  base: Scope,
): Scope {
  const takes = (part: Part) =>
    part.state !== "skipped" ||
    (part.season === target.season && (target.number === undefined || part.number === target.number));
  const wasWhole = (season: number) =>
    base.selection === "all" ? season !== 0 || !!base.specials : base.selection.seasons.includes(season);
  const whole: number[] = [];
  const chosen: PartNumber[] = [];
  for (const { season, parts } of seasons) {
    if (season == null) continue;
    if (!parts) {
      if (season !== target.season) continue;
      if (target.number === undefined) whole.push(season);
      else chosen.push({ season, number: target.number });
      continue;
    }
    const taken = parts.filter(takes);
    const held = parts.every((part) => part.state === "available");
    const asked = (wasWhole(season) && !held) || (season === target.season && target.number === undefined);
    if (asked && taken.length === parts.length) whole.push(season);
    else for (const part of taken) if (part.number != null) chosen.push({ season, number: part.number });
  }
  return { ...base, selection: { seasons: whole, parts: chosen } };
}
