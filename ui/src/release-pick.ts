// Pick release: what a list is asked for, and when Add may go. Type-only imports, so
// `node --test` runs its test without a bundler.
import type { Kind, Scope } from "./types";

/** The choice in the add dialog: Bowerbird's best, or a Release the person picks. */
export type ReleaseChoice = "best" | "pick";

/** What `release_list` lists: a film whole, a show by one season or one episode. */
export type PickAt = { season?: number; episode?: number };

/**
 * What the add dialog may pick for: a film, or a show's Scope of exactly one season or one
 * episode. A whole show, or several seasons, takes Best release only: pick per season on its
 * Want's page once added.
 */
export function pickAtOf(kind: Kind, scope: Scope): PickAt | undefined {
  if (kind === "film") return {};
  const chosen = scope.selection;
  if (chosen === "all") return undefined;
  const [season, ...moreSeasons] = chosen.seasons;
  const [part, ...moreParts] = chosen.parts;
  if (season !== undefined && moreSeasons.length === 0 && part === undefined) return { season };
  if (part !== undefined && moreParts.length === 0 && season === undefined) {
    return { season: part.season, episode: part.number };
  }
  return undefined;
}

/** Add needs a Release once Pick release is chosen. */
export function canAdd(choice: ReleaseChoice, picked: string | undefined): boolean {
  return choice === "best" || picked !== undefined;
}
