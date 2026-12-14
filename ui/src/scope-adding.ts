// Apart from scope.tsx, with type-only imports, so `node --test` strips them and runs its
// test without a bundler.
import type { Part, PartNumber, Scope, WantState } from "./types";

/**
 * Whether the Title page asks for its Title through the Add dialog: it has no Want, or a
 * cancelled one, which want_add widens back.
 */
export function asks<W extends { state: WantState }>(
  want: W | null | undefined,
): want is null | undefined | (W & { state: "cancelled" }) {
  return !want || want.state === "cancelled";
}

/** What a click on a season or episode of a show with an open Want calls. */
export function showClick(
  scope: Scope,
  seasons: { season: number | null }[],
  target: { season: number; number?: number },
): { operation: "want_add" | "want_rescope"; scope: Scope } {
  if (target.number !== undefined) return { operation: "want_add", scope: asked(target) };
  const numbers = seasons.flatMap((group) => (group.season == null ? [] : [group.season]));
  return seasonClick(scope, target.season, numbers);
}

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

/** Whether a season is in the Scope whole: its switch on a show's page reads on. */
export function seasonInScope(scope: Scope, season: number): boolean {
  const selection = scope.selection;
  if (selection === "all") return season !== 0 || !!scope.specials;
  return selection.seasons.includes(season);
}

/**
 * What want_add names to widen a Want by a season or one episode of it. It takes the union
 * with the Want's Scope, so `future: false` leaves the Want's own.
 */
export function asked(target: { season: number; number?: number }): Scope {
  const { season, number } = target;
  const selection = number === undefined ? { seasons: [season], parts: [] } : { seasons: [], parts: [{ season, number }] };
  return { future: false, selection };
}

/**
 * The call a click on a show's season makes on its Want: on widens through want_add, off
 * narrows through want_rescope, which sets the Scope exactly, so it lists every other season
 * of `seasons` still in it.
 */
export function seasonClick(
  scope: Scope,
  season: number,
  seasons: number[],
): { operation: "want_add" | "want_rescope"; scope: Scope } {
  if (!seasonInScope(scope, season)) return { operation: "want_add", scope: asked({ season }) };
  const selection = scope.selection;
  const kept =
    selection === "all"
      ? seasons.filter((n) => n !== season && seasonInScope(scope, n))
      : selection.seasons.filter((n) => n !== season);
  const parts = selection === "all" ? [] : selection.parts.filter((part) => part.season !== season);
  return { operation: "want_rescope", scope: { ...scope, selection: { seasons: kept, parts } } };
}

/**
 * The Scope that adds `target` (a season, or one episode of it) to a show's Parts not
 * skipped, for a show with no Want yet: naming what is held makes the dialog count it and
 * keeps it in the new Want. A season goes whole, which takes its later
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
