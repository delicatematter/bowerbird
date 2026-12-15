// Type-only imports: node --test has no bundler.
import type { Resolution, TitleSort } from "./types";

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

export const SORTS: { label: string; value: TitleSort }[] = [
  { label: "By name", value: "name" },
  { label: "By year", value: "year" },
  { label: "Recently added", value: "added" },
  { label: "Largest", value: "size" },
];

/** The Library's filters and sort, as its address holds them (`/?media_path=movies&sort=added`). */
export type LibraryFilter = { name: string; mediaPath: string; tags: string[]; quality: string; sort: TitleSort };

export function filterOf(query: URLSearchParams): LibraryFilter {
  const quality = query.get("quality") ?? "";
  return {
    name: query.get("name") ?? "",
    mediaPath: query.get("media_path") ?? "",
    tags: query.getAll("tag"),
    quality: QUALITIES.some((q) => q.value === quality) ? quality : "",
    sort: SORTS.find((s) => s.value === query.get("sort"))?.value ?? "name",
  };
}

/** Defaults stay out of the address. */
export function addressOf(filter: LibraryFilter): string {
  const query = new URLSearchParams();
  if (filter.name) query.set("name", filter.name);
  if (filter.mediaPath) query.set("media_path", filter.mediaPath);
  for (const tag of filter.tags) query.append("tag", tag);
  if (filter.quality) query.set("quality", filter.quality);
  if (filter.sort !== "name") query.set("sort", filter.sort);
  const search = query.toString();
  return search ? `/?${search}` : "/";
}

/** `title_list`'s input for the filter, the Library being what is held. */
export function askOf(filter: LibraryFilter) {
  return {
    held: true,
    media_path_id: filter.mediaPath || undefined,
    name: filter.name || undefined,
    tags: filter.tags,
    ...QUALITIES.find((q) => q.value === filter.quality)?.ask,
    sort: filter.sort,
  };
}
