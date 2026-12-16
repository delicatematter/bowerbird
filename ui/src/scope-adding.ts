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

/** What a click on a season or episode of a show with an open Want calls. */
export function showClick(
  scope: Scope,
  seasons: { season: number | null }[],
  target: { season: number; number?: number },
): SeasonClick {
  if (target.number !== undefined) return { operation: "want_add", scope: asked(target) };
  return seasonClick(
    scope,
    target.season,
    seasons.map((group) => group.season),
  );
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

/** Whether a season is in the Scope whole: its switch on a show's page reads on. */
export function seasonInScope(scope: Scope, season: number): boolean {
  const selection = scope.selection;
  if (selection === "all") return season !== 0 || !!scope.specials;
  return selection.seasons.includes(season);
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

/** What a click on a show's season Switch does to its Want. */
export type SeasonClick = { operation: "want_add" | "want_rescope"; scope: Scope } | { operation: "want_cancel" };

/** The server's `Scope::is_empty`: narrowed to nothing, the Want reads Canceled. */
export function scopeIsEmpty(scope: Scope): boolean {
  const selection = scope.selection;
  return (
    !scope.future &&
    selection !== "all" &&
    selection.seasons.length === 0 &&
    selection.parts.length === 0 &&
    !selection.seasonless
  );
}

/**
 * The call a click on a show's season makes on its Want. New episodes come to the newest
 * season, so turning it off turns `future` off. `seasons`: the show's season groups, null the
 * seasonless one.
 */
export function seasonClick(scope: Scope, season: number, seasons: (number | null)[]): SeasonClick {
  if (!seasonInScope(scope, season)) return { operation: "want_add", scope: asked({ season }) };
  const numbered = seasons.filter((n): n is number => n != null);
  const selection = scope.selection;
  let narrowed: Scope["selection"];
  if (selection !== "all") {
    narrowed = {
      ...selection,
      seasons: selection.seasons.filter((n) => n !== season),
      parts: selection.parts.filter((part) => part.season !== season),
    };
  } else if (season === 0) {
    narrowed = "all";
  } else {
    const seasonless = seasons.includes(null) ? { seasonless: true } : {};
    narrowed = { seasons: numbered.filter((n) => n !== season && seasonInScope(scope, n)), parts: [], ...seasonless };
  }
  const next: Scope = {
    ...scope,
    selection: narrowed,
    future: scope.future && (season === 0 || (numbered.length > 0 && season !== Math.max(...numbered))),
    ...(season === 0 ? { specials: false } : {}),
  };
  return scopeIsEmpty(next) ? { operation: "want_cancel" } : { operation: "want_rescope", scope: next };
}
