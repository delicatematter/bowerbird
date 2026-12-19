// Type-only imports: node --test has no bundler.
import type { Kind, Resolution, TitleSort } from "./types";

/** The address's `quality`, and what it asks `title_list` for. */
export const QUALITIES: {
  label: string;
  value: string;
  ask: { min_resolution?: Resolution; below_resolution?: Resolution; resolution_unknown?: boolean };
}[] = [
  { label: "Any quality", value: "", ask: {} },
  { label: "720p or better", value: "720p", ask: { min_resolution: "720p" } },
  { label: "1080p or better", value: "1080p", ask: { min_resolution: "1080p" } },
  { label: "2160p", value: "2160p", ask: { min_resolution: "2160p" } },
  { label: "Below 1080p", value: "below-1080p", ask: { below_resolution: "1080p" } },
  { label: "Below 2160p", value: "below-2160p", ask: { below_resolution: "2160p" } },
  { label: "Quality unknown", value: "unknown", ask: { resolution_unknown: true } },
];

/** The address's `state`, and what it asks `title_list` for. */
export const STATES: {
  label: string;
  value: string;
  ask: { complete?: boolean; wants_better?: boolean };
}[] = [
  { label: "Any state", value: "", ask: {} },
  { label: "Complete", value: "complete", ask: { complete: true } },
  { label: "Incomplete", value: "incomplete", ask: { complete: false } },
  { label: "Wants better", value: "wants-better", ask: { wants_better: true } },
];

export const KINDS: { label: string; value: Kind | "" }[] = [
  { label: "Films and shows", value: "" },
  { label: "Films", value: "film" },
  { label: "Shows", value: "show" },
];

export const SORTS: { label: string; value: TitleSort }[] = [
  { label: "By name", value: "name" },
  { label: "By year", value: "year" },
  { label: "Recently added", value: "added" },
  { label: "Largest", value: "size" },
];

/** The sort that exists only with the Watched column. */
export const WATCHED_SORT: { label: string; value: TitleSort } = { label: "Last watched", value: "watched" };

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
  /** Only Titles never watched; only while the Watched column exists. */
  unwatched: boolean;
  sort: TitleSort;
  /** The Organize mode: a mode, not a filter, so no chip and no `title_list` ask. */
  organize: boolean;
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
    sort: [...SORTS, WATCHED_SORT].find((s) => s.value === query.get("sort"))?.value ?? "name",
    organize: query.has("organize"),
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
  if (filter.sort !== "name") query.set("sort", filter.sort);
  if (filter.organize) query.set("organize", "");
  // `locked=` reads as `locked`; so `organize=`.
  const search = query.toString().replace(/=(?=&|$)/g, "");
  return search ? `/?${search}` : "/";
}

/** Each active filter as one chip, and the filter without it. The Media path is a tab, not a chip. `watching`: the Watched column exists. */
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

/** `title_list`'s input for the filter, the Library being what is held. Without `watching`, the watch filter and sort ask nothing. */
export function askOf(filter: LibraryFilter, watching = false) {
  return {
    held: true,
    media_path_id: filter.mediaPath || undefined,
    name: filter.name || undefined,
    tags: filter.tags,
    kinds: filter.kind ? [filter.kind] : [],
    profile_id: filter.profile || undefined,
    locked: filter.locked || undefined,
    warned: filter.warned || undefined,
    unwatched: (watching && filter.unwatched) || undefined,
    ...QUALITIES.find((q) => q.value === filter.quality)?.ask,
    ...STATES.find((s) => s.value === filter.state)?.ask,
    ...yearsOf(filter.year),
    sort: watching || filter.sort !== WATCHED_SORT.value ? filter.sort : "name",
  };
}
