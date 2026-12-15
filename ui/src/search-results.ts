// Type-only imports: node --test has no bundler.
import type { Found, Known, TitleMetadata } from "./types";

/** #346: the local answer at every key, the metadata source after this pause. */
export const PAUSE_MS = 500;
export const FOUND = 8;

/** "dune 2021": the name, and a trailing year to narrow by. */
export function parse(text: string): { name: string; year?: number } {
  const match = /^(.*\S)\s+((?:19|20)\d\d)$/.exec(text.trim());
  return match?.[1] && match[2] ? { name: match[1], year: Number(match[2]) } : { name: text.trim() };
}

/** Near enough to `title::comparable` to tell one title in two answers. */
function comparable(name: string): string {
  return name
    .toLowerCase()
    .replace(/&/g, "and")
    .replace(/ß/g, "ss")
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .replace(/[^\p{L}\p{N}]/gu, "");
}

const idKey = (title: TitleMetadata) =>
  title.ids.tmdb_id != null
    ? `tmdb:${title.kind}:${title.ids.tmdb_id}`
    : title.ids.tvdb_id != null
      ? `tvdb:${title.kind}:${title.ids.tvdb_id}`
      : undefined;
const nameKey = (title: TitleMetadata) => `name:${title.kind}:${comparable(title.name)}:${title.year ?? ""}`;

/** A result, under the key it first showed with, and which answers listed it. */
export type Row = { key: string; result: Found; from: "local" | "metadata" | "both" };

/**
 * The local answer in its order, then the metadata source's titles it lacks. A metadata
 * result for a listed title fills that row in where it is, so nothing moves under the
 * pointer. One title: the same TMDB or TVDB id, else Kind, name and year for a Title not matched yet.
 */
export function merge(local: Found[], found: Found[]): Row[] {
  const rows: Row[] = local.map((result) => ({
    key: idKey(result.title) ?? result.known?.title_id ?? nameKey(result.title),
    result,
    from: "local",
  }));
  for (const result of found) {
    const id = idKey(result.title);
    const same = rows.find(
      ({ result: { title } }) =>
        (id !== undefined && idKey(title) === id) || (idKey(title) === undefined && nameKey(title) === nameKey(result.title)),
    );
    if (!same) {
      rows.push({ key: id ?? nameKey(result.title), result, from: "metadata" });
    } else if (same.from === "local") {
      same.result = { title: result.title, known: same.result.known ?? result.known };
      same.from = "both";
    }
  }
  return rows;
}

/** Each list is best first: they take turns, so the best film and the best show lead. */
export function alternate(lists: Found[][]): Found[] {
  const merged: Found[] = [];
  for (let i = 0; merged.length < FOUND && lists.some((list) => i < list.length); i++) {
    for (const list of lists) if (list[i] && merged.length < FOUND) merged.push(list[i] as Found);
  }
  return merged;
}

/** Where a result Bowerbird holds or wants opens: the Library's page while held, else its Want. */
export function knownPath(known: Known): string | undefined {
  if (!known.held && !known.want_id) return undefined;
  if (!known.held && known.want_id) return `/wants/${known.want_id}`;
  return `/titles/${known.title_id}`;
}
