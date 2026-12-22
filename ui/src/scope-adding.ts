// Apart from scope.tsx, with type-only imports, so `node --test` strips them and runs its
// test without a bundler.
import type { PartNumber, Scope, WantState } from "./types";

/**
 * Whether the Title page asks for its Title through the Add dialog: it has no Want, or a
 * canceled one, which want_add widens back.
 */
export function asks<W extends { state: WantState }>(
  want: W | null | undefined,
): want is null | undefined | (W & { state: "canceled" }) {
  return !want || want.state === "canceled";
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

/** Episodes not held, split by whether the Scope wants them. */
export function scopeSplit<E extends PartNumber & { held?: boolean }>(scope: Scope, episodes: E[]): { wanted: E[]; skipped: E[] } {
  const open = episodes.filter((episode) => !episode.held);
  return { wanted: open.filter((episode) => inScope(scope, episode)), skipped: open.filter((episode) => !inScope(scope, episode)) };
}

/**
 * What want_add names to make or widen a Want by a season or one episode of it. It takes the union
 * with the Want's Scope, so `future: false` leaves the Want's own.
 */
export function asked(target: { season: number; number?: number }): Scope {
  const { season, number } = target;
  const selection = number === undefined ? { seasons: [season], parts: [] } : { seasons: [], parts: [{ season, number }] };
  return { future: false, selection };
}

/** The Scope choosing these seasons and Parts; a chosen Selection keeps its `seasonless`. */
export function chosenAs(scope: Scope, seasons: number[], parts: PartNumber[]): Scope {
  const chosen = scope.selection === "all" ? {} : scope.selection;
  return { ...scope, selection: { ...chosen, seasons, parts } };
}

type EpisodeHeld = PartNumber & { held?: boolean };

export const numbered = ({ season, number }: PartNumber): PartNumber => ({ season, number });

/**
 * A chosen Scope with one episode ticked on or off in the picker. `season`: every episode of its
 * season, so ticking one off a whole season keeps the others.
 */
export function episodeToggled(scope: Scope, episode: PartNumber, on: boolean, season: EpisodeHeld[]): Scope {
  if (scope.selection === "all") return scope;
  const { seasons, parts } = scope.selection;
  const same = (p: PartNumber) => p.season === episode.season && p.number === episode.number;
  if (seasons.includes(episode.season)) {
    if (on) return scope;
    const rest = season.filter((e) => !same(e)).map(numbered);
    return chosenAs(
      scope,
      seasons.filter((s) => s !== episode.season),
      [...parts.filter((p) => p.season !== episode.season), ...rest],
    );
  }
  const others = parts.filter((p) => !same(p));
  return chosenAs(scope, seasons, on ? [...others, numbered(episode)] : others);
}

/**
 * The Scope "Choose seasons or episodes" starts from: every season switched on but the
 * specials, unless `specials` brought them into every episode.
 */
export function chosenStart(scope: Scope, episodes: EpisodeHeld[]): Scope {
  const seasons = [...new Set(episodes.map((e) => e.season))].filter((s) => s !== 0 || !!scope.specials);
  return seasons.reduce((chosen, season) => seasonToggled(chosen, season, true, episodes), cleared(scope));
}

/** Every season switched off at once. */
export function cleared(scope: Scope): Scope {
  return chosenAs(scope, [], []);
}

/**
 * A season switched on or off in the picker; a whole season replaces its single episodes. A
 * season holding a held episode is switched on by its other episodes: the whole season would put
 * the held one in the Want, which takes it only when named (#1921).
 */
export function seasonToggled(scope: Scope, season: number, on: boolean, episodes: EpisodeHeld[]): Scope {
  if (scope.selection === "all") return scope;
  const seasons = scope.selection.seasons.filter((s) => s !== season);
  const parts = scope.selection.parts.filter((p) => p.season !== season);
  if (!on) return chosenAs(scope, seasons, parts);
  const its = episodes.filter((e) => e.season === season);
  const open = its.filter((e) => !e.held).map(numbered);
  if (open.length < its.length) return chosenAs(scope, seasons, [...parts, ...open]);
  return chosenAs(scope, [...seasons, season].sort((a, b) => a - b), parts);
}

/** A season's switch: on when the season is whole, or each episode not held is ticked. */
export function seasonOn(scope: Scope, season: number, episodes: EpisodeHeld[]): boolean {
  if (scope.selection !== "all" && scope.selection.seasons.includes(season)) return true;
  const open = episodes.filter((e) => e.season === season && !e.held);
  return open.length > 0 && open.every((e) => inScope(scope, e));
}

