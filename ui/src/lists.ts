// A List as its form edits it, and the lists setup reads from Radarr and Sonarr.
// node --test runs this file, and node needs the extension on a runtime import.
import type { Source } from "./compare-connection";
import { same } from "./draft.ts";
import type { Arr } from "./setup-arr";
import type { Counts, ImportRunInput, List, ListSource, SourceList } from "./types";
import { LIST_COUNTS } from "./words.ts";

export const LIST = "list";

/** The keys each kind takes beside those every List has, as `List::validate`; true for one it needs. */
const TAKES: Record<ListSource, Partial<Record<keyof List, boolean>>> = {
  plex_watchlist: { token: true },
  trakt: { client_id: true, user: true, list: false },
  address: { url: true },
};
const KEYS = new Set(Object.values(TAKES).flatMap((keys) => Object.keys(keys)));
/** What an off List may still wait for: setup brings one over without it. */
const SECRETS = ["token", "client_id"];

const takenBy = (item: Partial<List>) => (item.kind ? TAKES[item.kind] : {}) as Record<string, boolean | undefined>;

/** Whether a List of `item`'s kind has `key`. */
export const hasKey = (item: Partial<List>, key: string) => !KEYS.has(key) || key in takenBy(item);

/** For a key `item`'s kind needs: whether it is given, or that it can wait. */
export function keyGiven(item: Partial<List>, key: string): boolean | "can wait" | undefined {
  if (!takenBy(item)[key]) return undefined;
  if (item.enabled === false && SECRETS.includes(key)) return "can wait";
  return !!item[key as keyof List];
}

/** `item` as another kind: what only its old kind takes goes. */
export const withKind = (item: Partial<List>, kind: ListSource): Partial<List> =>
  Object.fromEntries(Object.entries({ ...item, kind }).filter(([key]) => hasKey({ kind }, key)));

/** Whether a save makes Bowerbird read a list it did not: a new one, one turned on, or one read elsewhere. `typed`: its Secret was. */
export function readsAnew(item: Partial<List>, was: Partial<List> | undefined, typed: boolean): boolean {
  if (item.enabled === false) return false;
  return typed || was === undefined || was.enabled === false || ["kind", ...KEYS].some((key) => !same(item[key as keyof List], was[key as keyof List]));
}

/** The Preview's rows; one that counts none is left out, but for what will be wanted. */
export const countRows = (counts: Counts) =>
  (Object.keys(LIST_COUNTS) as (keyof typeof LIST_COUNTS)[]).filter((key) => key === "wanted" || counts[key] > 0).map((key) => ({ key, head: LIST_COUNTS[key], titles: counts[key] }));

// ---- Setup's import

type Ticks = Pick<Arr, "lists">;

/** Whether a tick can bring it in: one here already stays as it is. */
export const canTick = ({ left_out, here }: SourceList) => !left_out && !here;

/** Whether one of an app's lists comes in: as ticked, else yes. */
export const listTicked = ({ lists }: Ticks, source: Source, one: SourceList) => !one.left_out && (one.here || (lists?.[source]?.[one.name] ?? true));

/** The lists `import_run` brings in. */
export function listsInput(arr: Ticks & Pick<Arr, "found">): Pick<ImportRunInput, "radarr_lists" | "sonarr_lists"> {
  const of = (source: Source) => (arr.found?.[source]?.lists ?? []).filter((one) => canTick(one) && listTicked(arr, source, one)).map(({ name }) => name);
  return { radarr_lists: of("radarr"), sonarr_lists: of("sonarr") };
}

/** Whether a list asks for a kind of Title here that its app did not: no ticked list of the other app is the same one. */
export function takesMore(arr: Ticks, found: Arr["found"] | null, source: Source, one: SourceList): boolean {
  const other = source === "radarr" ? "sonarr" : "radarr";
  return !one.left_out && !(found?.[other]?.lists ?? []).some((theirs) => theirs.reads === one.reads && listTicked(arr, other, theirs));
}
