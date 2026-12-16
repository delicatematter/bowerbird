// node --test has no bundler: imports name the file.
import type { Found, Known, TitleMetadata } from "./types";
import { isShow, minutesLabel } from "./words.ts";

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

/**
 * Each list is best first: they take turns, so the best film and the best show lead. A
 * result whose whole name is the one typed, and its year the one typed, leads either way.
 */
export function alternate(lists: Found[][], name: string, year?: number): Found[] {
  const exact = ({ title }: Found) => comparable(title.name) === comparable(name) && (year === undefined || title.year === year);
  const merged: Found[] = [];
  for (const turns of [lists.map((list) => list.filter(exact)), lists.map((list) => list.filter((found) => !exact(found)))]) {
    for (let i = 0; merged.length < FOUND && turns.some((list) => i < list.length); i++) {
      for (const list of turns) if (list[i] && merged.length < FOUND) merged.push(list[i] as Found);
    }
  }
  return merged;
}

/**
 * One more fact for each row whose Kind, name and year another row shares, by row key: a
 * film's running time, a show's network.
 */
export function apart(rows: Row[]): Map<string, string> {
  const shared = new Map<string, number>();
  for (const { result } of rows) shared.set(nameKey(result.title), (shared.get(nameKey(result.title)) ?? 0) + 1);
  const facts = new Map<string, string>();
  for (const { key, result } of rows) {
    const { title } = result;
    if ((shared.get(nameKey(title)) ?? 0) < 2) continue;
    const minutes = isShow(title.kind) ? undefined : title.parts[0]?.running_minutes;
    const network = isShow(title.kind) ? title.facts.studios[0] : undefined;
    const fact = minutes ? minutesLabel(minutes) : network;
    if (fact) facts.set(key, fact);
  }
  return facts;
}

/** Where a result Bowerbird holds or wants opens: the Library's page while held, else its Want. */
export function knownPath(known: Known): string | undefined {
  if (!known.held && !known.want_id) return undefined;
  if (!known.held && known.want_id) return `/wants/${known.want_id}`;
  return `/titles/${known.title_id}`;
}
