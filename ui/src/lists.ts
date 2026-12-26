// A List as its form edits it, and the lists setup reads from Radarr and Sonarr.
// node --test runs this file, and node needs the extension on a runtime import.
import type { Source } from "./compare-connection";
import { same } from "./draft.ts";
import { shownFound, type Arr } from "./setup-arr.ts";
import type { Counts, ImportRunInput, List, ListSource, SourceList } from "./types";
import { IMPORTED_LABEL, LIST_COMES_OFF, LIST_COUNTS, LIST_NEEDS_KEY, LIST_TAKES_TOO, listFolder } from "./words.ts";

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
type Read = Arr["found"] | null;

/** An app's lists as its card shows them. `read` is what the last import read: it knows what came in since Connect. */
export const listsShown = (arr: Pick<Arr, "found" | "edited">, read: Read, source: Source): SourceList[] =>
  (shownFound(arr, read, source)?.lists ?? []).map((one) => ({ ...one, here: one.here || !!readOf(read, source, one)?.here }));

const readOf = (read: Read, source: Source, { name }: SourceList) => read?.[source]?.lists?.find((one) => one.name === name);

/** Whether a tick can bring it in: one here already stays as it is. */
export const canTick = ({ left_out, here }: SourceList) => !left_out && !here;

/** Whether one of an app's lists comes in: as ticked, else as an earlier import (`read`) left it, else yes. */
export const listTicked = ({ lists }: Ticks, source: Source, one: SourceList, read?: Read) => !one.left_out && (one.here || (lists?.[source]?.[one.name] ?? !readOf(read ?? null, source, one)));

/** The lists `import_run` brings in. */
export function listsInput(arr: Ticks & Pick<Arr, "found" | "edited">, read?: Read): Pick<ImportRunInput, "radarr_lists" | "sonarr_lists"> {
  const of = (source: Source) =>
    listsShown(arr, read ?? null, source)
      .filter((one) => canTick(one) && listTicked(arr, source, one, read))
      .map(({ name }) => name);
  return { radarr_lists: of("radarr"), sonarr_lists: of("sonarr") };
}

/** Whether a list asks for a kind of Title here that its app did not: no ticked list of the other app is the same one. */
export function takesMore(arr: Ticks & Pick<Arr, "found" | "edited">, source: Source, one: SourceList, read?: Read): boolean {
  const other = source === "radarr" ? "sonarr" : "radarr";
  return !one.left_out && !listsShown(arr, read ?? null, other).some((theirs) => theirs.reads === one.reads && listTicked(arr, other, theirs, read));
}

/** What a list's line says of its import, a note each; one here already only says so. */
export function listNotes(one: SourceList, source: Source, more: boolean): string[] {
  if (one.left_out) return [];
  if (one.here) return [IMPORTED_LABEL];
  return [one.needs_key ? LIST_NEEDS_KEY : one.off && LIST_COMES_OFF, more && LIST_TAKES_TOO[source], ...(one.root_folder ? listFolder(one.root_folder) : [])].filter((note) => note !== false);
}
