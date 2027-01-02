// Choose: what a list is asked for, and when Add may go. Type-only imports, so
// `node --test` runs its test without a bundler.
import type { FreeText } from "./free-text.ts";
import type { Comparison, Kind, ListedRelease, PartState, Scope } from "./types";

/** The choice in the add dialog: Bowerbird's best, or a Release the person picks. */
export type ReleaseChoice = "best" | "pick";

/** What `title_list_releases` lists: a film whole, a show by one season or one episode. */
export type PickAt = { season?: number; episode?: number };

/** A Part as `metadata_lookup` gives it, with whether it is out. */
export type OutPart = { season: number | null; number: number | null; out: boolean };

/**
 * What the add dialog may pick for: a film, or a show's Scope of exactly one season,
 * once something of it is out. A whole show, or several seasons, takes Best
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

/** Where Choose opens for a file's Parts: its episode, its season, or the whole Title. */
export function pickAtParts(parts: { season: number | null; number: number | null }[]): PickAt {
  const [first] = parts;
  if (first?.season == null) return {};
  if (parts.length === 1 && first.number != null) return { season: first.season, episode: first.number };
  return parts.every((part) => part.season === first.season) ? { season: first.season } : {};
}

/**
 * Where Choose opens on a whole show: the first season with a wanted episode out and not held, specials
 * last; else the first season. A Part served without `out` is never counted as out.
 */
export function openingSeason(seasons: number[], wanted: { season: number | null; state: PartState; out?: boolean }[]): number | undefined {
  const gap = (season: number) => wanted.some((part) => part.season === season && part.out === true && part.state !== "available");
  return [...seasons.filter((season) => season !== 0), ...seasons.filter((season) => season === 0)].find(gap) ?? seasons[0];
}

/** How many Releases a list shows at first. */
export const TOP = 10;

/** The highest score first, a tie in the order given; the picked and the recommended always among them. `all`: every one. */
export function topRows<T extends { score?: number; picked?: boolean; recommended: boolean }>(rows: T[], all = false): T[] {
  const marked = (row: T) => row.picked || row.recommended;
  let room = TOP - rows.filter(marked).length;
  return [...rows].sort((a, b) => (b.score ?? 0) - (a.score ?? 0)).filter((row) => all || marked(row) || room-- > 0);
}

/** A whole season is picked as a season pack: a list for one drops the Releases of single episodes, and says it did. */
export function packsOnly<T extends { releases: ListedRelease[] }>(list: T, at: PickAt): T & { singles: boolean } {
  if (at.season === undefined || at.episode !== undefined) return { ...list, singles: false };
  const releases = list.releases.filter((release) => release.pack);
  return { ...list, releases, singles: releases.length < list.releases.length };
}

type Judged = Pick<ListedRelease, "best" | "ruled_out" | "reason" | "compared">;

/** The comparison by which it does not better the held file; null when another reason rules it out, or it runs (no `reason`). */
export const notBetter = ({ ruled_out, reason, compared }: Judged): Comparison | null =>
  (ruled_out != null && reason != null && compared?.find((one) => !one.better)) || null;

/**
 * Why no Release of a list, best first, is recommended: that of the one that came closest, which is one that would
 * fit but for the held file, else the first. Null when none is ruled out; undefined when one is recommended.
 */
export function noneRecommended(releases: Judged[]): Comparison | FreeText | null | undefined {
  if (releases.length === 0 || releases.some((one) => one.best)) return undefined;
  const closest = releases.find(notBetter) ?? releases.find((one) => one.ruled_out != null);
  return closest ? notBetter(closest) ?? closest.ruled_out : null;
}

/** What a click on `clicked` leaves chosen: it, or nothing when it was. */
export const clicked = <T extends { name: string }>(release: T, chosen: string | undefined): T | undefined => (release.name === chosen ? undefined : release);

/** Where Choose's list stands: coming, with a Release to pick, or with none. */
export type Listed = "loading" | "some" | "nothing";

/** A list with no Release a pick may take is nothing to pick, as is one that failed. `asking`: the Trackers still asked. */
export function listedOf(list: { status: "loading" } | { status: "failed" } | { status: "ready"; asking: string[]; releases: { pickable: boolean }[] }): Listed {
  if (list.status === "ready" && list.releases.some((release) => release.pickable)) return "some";
  return list.status === "loading" || (list.status === "ready" && list.asking.length > 0) ? "loading" : "nothing";
}

/** What the Want is added with: with nothing to pick, Bowerbird chooses. */
export function addedWith(choice: ReleaseChoice, listed: Listed): ReleaseChoice {
  return choice === "pick" && listed !== "nothing" ? "pick" : "best";
}

/** Add waits only while Choose has Releases listed, or coming, and none picked. */
export function canAdd(choice: ReleaseChoice, listed: Listed, picked: string | undefined): boolean {
  return addedWith(choice, listed) === "best" || (listed === "some" && picked !== undefined);
}

/**
 * What Add waits for on Choose, in a word; null when it may go. `at` is undefined when a
 * show's Scope is nothing or more than one season: Choose stays chosen there
 * rather than turn back into Best unseen.
 */
export function pickWaits(choice: ReleaseChoice, at: PickAt | undefined, wanted: number, listed: Listed, picked: string | undefined): string | null {
  if (choice !== "pick") return null;
  if (at === undefined) return wanted === 0 ? "Nothing to pick" : "Too many";
  if (canAdd(choice, listed, picked)) return null;
  return listed === "loading" ? "Searching" : "Unpicked";
}
