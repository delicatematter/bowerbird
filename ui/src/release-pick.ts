// Pick Release: what a list is asked for, and when Add may go. Type-only imports, so
// `node --test` runs its test without a bundler.
import type { Kind, ListedRelease, PartState, Scope } from "./types";

/** The choice in the add dialog: Bowerbird's best, or a Release the person picks. */
export type ReleaseChoice = "best" | "pick";

/** What `release_list` lists: a film whole, a show by one season or one episode. */
export type PickAt = { season?: number; episode?: number };

/** A Part as `title_lookup` gives it, with whether it is out. */
export type OutPart = { season: number | null; number: number | null; out: boolean };

/**
 * What the add dialog may pick for: a film, or a show's Scope of exactly one season,
 * once something of it is out. A whole show, or several seasons, takes Best Release
 * only: pick per season on its Want's page once added.
 */
export function pickAtOf(kind: Kind, scope: Scope, parts: OutPart[]): PickAt | undefined {
  const at = scopeAt(kind, scope);
  if (at === undefined) return undefined;
  const out = parts.some(
    (part) =>
      part.out && (at.season === undefined || part.season === at.season),
  );
  return out ? at : undefined;
}

/** The film or season a Scope asks for, out or not. */
export function scopeAt(kind: Kind, scope: Scope): PickAt | undefined {
  if (kind === "film") return {};
  const chosen = scope.selection;
  if (chosen === "all") return undefined;
  const [season, ...more] = chosen.seasons;
  return season !== undefined && more.length === 0 ? { season } : undefined;
}

/** Where Pick Release opens for a file's Parts: its episode, its season, or the whole Title. */
export function pickAtParts(parts: { season: number | null; number: number | null }[]): PickAt {
  const [first] = parts;
  if (first?.season == null) return {};
  if (parts.length === 1 && first.number != null) return { season: first.season, episode: first.number };
  return parts.every((part) => part.season === first.season) ? { season: first.season } : {};
}

/**
 * Where Pick Release opens on a whole show (#2191): the first season with a wanted episode out and not held, specials
 * last; else the first season. A Part served without `out` is never counted as out.
 */
export function openingSeason(seasons: number[], wanted: { season: number | null; state: PartState; out?: boolean }[]): number | undefined {
  const gap = (season: number) => wanted.some((part) => part.season === season && part.out === true && part.state !== "available");
  return [...seasons.filter((season) => season !== 0), ...seasons.filter((season) => season === 0)].find(gap) ?? seasons[0];
}

/** How many Releases Pick Release lists before Show all, as the Tuner does. */
const TOP = 10;

/** The recommended first, as its Tracker's points may not count in its score; then the highest score, the held and the recommended always among them; `all`: every one. */
export function topRows<T extends { score?: number; state?: string; recommended?: boolean }>(rows: T[], all: boolean): T[] {
  let room = TOP - rows.filter((row) => row.state).length;
  return [...rows].sort((a, b) => Number(b.recommended ?? false) - Number(a.recommended ?? false) || (b.score ?? 0) - (a.score ?? 0)).filter((row) => all || !!row.state || room-- > 0);
}

/** A whole season is picked as a season pack: a list for one drops the Releases of single episodes, and says it did. */
export function packsOnly<T extends { releases: ListedRelease[] }>(list: T, at: PickAt): T & { singles: boolean } {
  if (at.season === undefined || at.episode !== undefined) return { ...list, singles: false };
  const releases = list.releases.filter((release) => release.pack);
  return { ...list, releases, singles: releases.length < list.releases.length };
}

/** Where Pick Release's list stands: coming, with a Release to pick, or with none. */
export type Listed = "loading" | "some" | "nothing";

/** A list with no Release a pick may take is nothing to pick, as is one that failed. */
export function listedOf(list: { status: "loading" } | { status: "failed" } | { status: "ready"; releases: { pickable: boolean }[] }): Listed {
  if (list.status === "loading") return "loading";
  return list.status === "ready" && list.releases.some((release) => release.pickable) ? "some" : "nothing";
}

/** What the Want is added with: with nothing to pick, Bowerbird chooses. */
export function addedWith(choice: ReleaseChoice, listed: Listed): ReleaseChoice {
  return choice === "pick" && listed !== "nothing" ? "pick" : "best";
}

/** Add waits only while Pick Release has Releases listed, or coming, and none picked. */
export function canAdd(choice: ReleaseChoice, listed: Listed, picked: string | undefined): boolean {
  return addedWith(choice, listed) === "best" || (listed === "some" && picked !== undefined);
}

/**
 * What Add waits for on Pick Release, in a word; null when it may go. `at` is undefined when a
 * show's Scope is nothing or more than one season: Pick Release stays chosen there
 * rather than turn back into Best Release unseen.
 */
export function pickWaits(choice: ReleaseChoice, at: PickAt | undefined, wanted: number, listed: Listed, picked: string | undefined): string | null {
  if (choice !== "pick") return null;
  if (at === undefined) return wanted === 0 ? "Nothing to pick" : "Too many";
  if (canAdd(choice, listed, picked)) return null;
  return listed === "loading" ? "Searching" : "Unpicked";
}
