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
  return selection.seasons.includes(episode.season);
}

/** Episodes not held, split by whether the Scope wants them. */
export function scopeSplit<E extends PartNumber & { held?: boolean }>(scope: Scope, episodes: E[]): { wanted: E[]; skipped: E[] } {
  const open = episodes.filter((episode) => !episode.held);
  return { wanted: open.filter((episode) => inScope(scope, episode)), skipped: open.filter((episode) => !inScope(scope, episode)) };
}

/** The Scope choosing these seasons; a chosen Selection keeps its `seasonless`. */
export function chosenAs(scope: Scope, seasons: number[]): Scope {
  const chosen = scope.selection === "all" ? {} : scope.selection;
  return { ...scope, selection: { ...chosen, seasons } };
}

/**
 * The Scope "Choose seasons" starts from: every season with an episode not held, but the
 * specials unless `specials` brought them into every episode.
 */
export function chosenStart(scope: Scope, episodes: (PartNumber & { held?: boolean })[]): Scope {
  const seasons = new Set(episodes.filter((e) => !e.held && (e.season !== 0 || !!scope.specials)).map((e) => e.season));
  return chosenAs(scope, [...seasons].sort((a, b) => a - b));
}

export function seasonToggled(scope: Scope, season: number, on: boolean): Scope {
  if (scope.selection === "all") return scope;
  const others = scope.selection.seasons.filter((s) => s !== season);
  return chosenAs(scope, on ? [...others, season].sort((a, b) => a - b) : others);
}
