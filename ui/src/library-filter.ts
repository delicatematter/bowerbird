// node --test has no bundler: imports name the file.
import type { Kind, ListedTitle, Resolution, TitleSort } from "./types";
import { hasTag } from "./placement-rules.ts";
import { comparable } from "./search-results.ts";

const RESOLUTIONS: Resolution[] = ["480p", "576p", "720p", "1080p", "2160p"];

/** `resolution` is a held Title's lowest; null when one of its files has none read, which is below every level. */
const atLeast = (level: Resolution) => (row: ListedTitle) =>
  row.held && row.resolution !== null && RESOLUTIONS.indexOf(row.resolution) >= RESOLUTIONS.indexOf(level);
const below = (level: Resolution) => (row: ListedTitle) => row.held && !atLeast(level)(row);

/** The address's `quality`, and the rows it keeps, as `title_list`'s resolution filters keep them. */
export const QUALITIES: { label: string; value: string; keeps: (row: ListedTitle) => boolean }[] = [
  { label: "Any quality", value: "", keeps: () => true },
  { label: "720p or better", value: "720p", keeps: atLeast("720p") },
  { label: "1080p or better", value: "1080p", keeps: atLeast("1080p") },
  { label: "2160p", value: "2160p", keeps: atLeast("2160p") },
  { label: "Below 1080p", value: "below-1080p", keeps: below("1080p") },
  { label: "Below 2160p", value: "below-2160p", keeps: below("2160p") },
  { label: "Quality unknown", value: "unknown", keeps: (row) => row.held && row.resolution === null },
];

/** The address's `state`, and the rows it keeps. Complete as `PartCounts::complete` says it. */
export const STATES: { label: string; value: string; keeps: (row: ListedTitle) => boolean }[] = [
  { label: "Any state", value: "", keeps: () => true },
  { label: "Complete", value: "complete", keeps: (row) => row.parts_available >= row.parts_out_all },
  { label: "Incomplete", value: "incomplete", keeps: (row) => row.parts_available < row.parts_out_all },
  { label: "Wants better", value: "wants-better", keeps: (row) => row.wants_better },
];

export const KINDS: { label: string; value: Kind | "" }[] = [
  { label: "Films and shows", value: "" },
  { label: "Films", value: "film" },
  { label: "Shows", value: "show" },
];

export const SORTS: { label: string; value: TitleSort }[] = [
  { label: "Recently added", value: "added" },
  { label: "By name", value: "name" },
  { label: "By year", value: "year" },
  { label: "Largest", value: "size" },
];

/** Where an address names no sort. */
const DEFAULT_SORT: TitleSort = "added";

/** The sort by the last play, only while watch data syncs. */
export const WATCHED_SORT: { label: string; value: TitleSort } = { label: "Last watched", value: "watched" };

/** The row's Library Doctor findings that count: those not ignored. */
export const liveFindings = (row: ListedTitle) => row.findings.filter((finding) => !finding.ignored);

/** A sort the page alone has: Library Doctor's, only in Organize. */
export type LibrarySort = TitleSort | "findings";

/** Titles with a finding not ignored first, then Recently added. */
export const FINDINGS_SORT: { label: string; value: LibrarySort } = { label: "Findings first", value: "findings" };

/** The Library's filters and sort, as its address holds them (`/?media_path=movies&sort=added`). */
export type LibraryFilter = {
  name: string;
  mediaPath: string;
  tags: string[];
  quality: string;
  kind: Kind | "";
  state: string;
  profile: string;
  /** `1994` or `1990s`; anything else is no year. */
  year: string;
  locked: boolean;
  warned: boolean;
  /** Only Titles never watched; only while watch data syncs. */
  unwatched: boolean;
  sort: LibrarySort;
  /** The Organize mode: a mode, not a filter, so no chip. */
  organize: boolean;
  /** The row of filters is open. */
  open: boolean;
};

/** The years `year` spans, both ends in: `1990s` is 1990 to 1999. */
export function yearsOf(year: string): { min_year: number; max_year: number } | undefined {
  const one = /^(\d{4})$/.exec(year);
  if (one) return { min_year: Number(one[1]), max_year: Number(one[1]) };
  const decade = /^(\d{3}0)s$/.exec(year);
  if (decade) return { min_year: Number(decade[1]), max_year: Number(decade[1]) + 9 };
  return undefined;
}

export function filterOf(query: URLSearchParams): LibraryFilter {
  const pick = <V extends string>(param: string, options: { value: V }[]): V | "" => {
    const asked = query.get(param) ?? "";
    return options.find((option) => option.value === asked)?.value ?? "";
  };
  const year = query.get("year") ?? "";
  return {
    name: query.get("name") ?? "",
    mediaPath: query.get("media_path") ?? "",
    tags: query.getAll("tag"),
    quality: pick("quality", QUALITIES),
    kind: pick("kind", KINDS),
    state: pick("state", STATES),
    profile: query.get("profile") ?? "",
    year: yearsOf(year) ? year : "",
    locked: query.has("locked"),
    warned: query.has("warned"),
    unwatched: query.has("unwatched"),
    sort: [...SORTS, WATCHED_SORT, FINDINGS_SORT].find((s) => s.value === query.get("sort"))?.value ?? DEFAULT_SORT,
    organize: query.has("organize"),
    open: query.has("filters"),
  };
}

/** Defaults stay out of the address. */
export function addressOf(filter: LibraryFilter): string {
  const query = new URLSearchParams();
  if (filter.name) query.set("name", filter.name);
  if (filter.mediaPath) query.set("media_path", filter.mediaPath);
  for (const tag of filter.tags) query.append("tag", tag);
  if (filter.quality) query.set("quality", filter.quality);
  if (filter.kind) query.set("kind", filter.kind);
  if (filter.state) query.set("state", filter.state);
  if (filter.profile) query.set("profile", filter.profile);
  if (filter.year) query.set("year", filter.year);
  if (filter.locked) query.set("locked", "");
  if (filter.warned) query.set("warned", "");
  if (filter.unwatched) query.set("unwatched", "");
  if (filter.sort !== DEFAULT_SORT) query.set("sort", filter.sort);
  if (filter.organize) query.set("organize", "");
  if (filter.open) query.set("filters", "");
  // `locked=` reads as `locked`; so `organize=`.
  const search = query.toString().replace(/=(?=&|$)/g, "");
  return search ? `/?${search}` : "/";
}

/** Each active filter as one chip, and the filter without it. The Media path is a tab, not a chip. `watching`: watch data syncs. */
export function chipsOf(filter: LibraryFilter, watching = false): { key: string; label: string; without: Partial<LibraryFilter> }[] {
  const label = <V>(options: { label: string; value: V }[], value: V) =>
    options.find((option) => option.value === value)?.label ?? String(value);
  return [
    filter.name && { key: "name", label: `“${filter.name}”`, without: { name: "" } },
    filter.kind && { key: "kind", label: label(KINDS, filter.kind), without: { kind: "" as const } },
    filter.state && { key: "state", label: label(STATES, filter.state), without: { state: "" } },
    ...filter.tags.map((tag) => ({ key: `tag:${tag}`, label: tag, without: { tags: filter.tags.filter((t) => t !== tag) } })),
    filter.quality && { key: "quality", label: label(QUALITIES, filter.quality), without: { quality: "" } },
    filter.profile && { key: "profile", label: filter.profile, without: { profile: "" } },
    filter.year && { key: "year", label: filter.year, without: { year: "" } },
    filter.locked && { key: "locked", label: "Locked", without: { locked: false } },
    filter.warned && { key: "warned", label: "Warning", without: { warned: false } },
    watching && filter.unwatched && { key: "unwatched", label: "Never watched", without: { unwatched: false } },
  ].filter((chip) => !!chip);
}

/** Whether `row` passes every filter but the Media path tab. `watching`: watch data syncs. */
function kept(row: ListedTitle, filter: LibraryFilter, watching: boolean, name: string): boolean {
  const { title } = row;
  const years = yearsOf(filter.year);
  return (
    (!name || comparable(title.name).includes(name)) &&
    (!filter.kind || title.kind === filter.kind) &&
    filter.tags.every((tag) => hasTag(title.tags, tag)) &&
    (!filter.profile || title.profile_id === filter.profile) &&
    (!years || (title.year !== null && title.year >= years.min_year && title.year <= years.max_year)) &&
    (!filter.locked || title.locked) &&
    (!filter.warned || row.warned) &&
    (!watching || !filter.unwatched || row.watched === null) &&
    (QUALITIES.find((q) => q.value === filter.quality)?.keeps(row) ?? true) &&
    (STATES.find((s) => s.value === filter.state)?.keeps(row) ?? true)
  );
}

/** A name as the name sort reads it: a leading The, A or An aside, case aside. */
const sortName = (name: string) => name.replace(/^(the|an|a) /i, "").toLowerCase();

const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** Present first, newest first. */
const newestFirst = (a: string | null, b: string | null) => (a === b ? 0 : a === null ? 1 : b === null ? -1 : byText(b, a));

/** `title_list`'s orders (`TitleSort::order_by`). */
const ORDERS: Partial<Record<LibrarySort, (a: ListedTitle, b: ListedTitle) => number>> = {
  name: (a, b) => byText(sortName(a.title.name), sortName(b.title.name)) || (a.title.year ?? -1) - (b.title.year ?? -1) || byText(a.title.id, b.title.id),
  year: (a, b) =>
    (a.title.year === null ? 1 : 0) - (b.title.year === null ? 1 : 0) || (b.title.year ?? 0) - (a.title.year ?? 0) || ORDERS.name!(a, b),
  added: (a, b) => newestFirst(a.added_at, b.added_at) || byText(b.title.id, a.title.id),
  size: (a, b) => b.bytes - a.bytes || ORDERS.name!(a, b),
  // Watched with no date sorts after every dated one and before never watched.
  watched: (a, b) => newestFirst(a.watched ? (a.watched.at ?? "") : null, b.watched ? (b.watched.at ?? "") : null) || ORDERS.name!(a, b),
  findings: (a, b) => Number(liveFindings(b).length > 0) - Number(liveFindings(a).length > 0) || ORDERS.added!(a, b),
};

/**
 * The Library's rows for `filter`, filtered and sorted in the page: `shown` in the tab picked, and how many each
 * Media path's tab and Everything would show. `watching`: watch data syncs, so its filter and its sort exist.
 */
export function libraryView(rows: ListedTitle[], filter: LibraryFilter, watching = false) {
  const name = comparable(filter.name);
  const passing = rows.filter((row) => kept(row, filter, watching, name));
  const tabs = new Map<string, number>();
  for (const row of passing) if (row.media_path_id) tabs.set(row.media_path_id, (tabs.get(row.media_path_id) ?? 0) + 1);
  const asked = filter.sort === FINDINGS_SORT.value ? filter.organize : watching || filter.sort !== WATCHED_SORT.value;
  const sort = asked ? filter.sort : DEFAULT_SORT;
  const shown = (filter.mediaPath ? passing.filter((row) => row.media_path_id === filter.mediaPath) : passing).sort(ORDERS[sort]);
  return { shown, tabs, all: passing.length };
}
