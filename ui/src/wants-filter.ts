// Type-only imports, so `node --test` runs its test without a bundler.
import type { WantSort, WantState } from "./types";

/** Which Wants the list shows. Open is want_list's default: all but Done and Cancelled. */
export type Shown = "open" | "done" | "cancelled" | "all";

export const SHOWN: { label: string; value: Shown }[] = [
  { label: "Open", value: "open" },
  { label: "Done", value: "done" },
  { label: "Cancelled", value: "cancelled" },
  { label: "All", value: "all" },
];

export const SORTS: { label: string; value: WantSort }[] = [
  { label: "By state", value: "state" },
  { label: "By out date", value: "out" },
];

export type WantsFilter = { name: string; shown: Shown; sort: WantSort };

export function filterOf(query: URLSearchParams): WantsFilter {
  return {
    name: query.get("name") ?? "",
    shown: SHOWN.find((s) => s.value === query.get("state"))?.value ?? "open",
    sort: SORTS.find((s) => s.value === query.get("sort"))?.value ?? "state",
  };
}

/** `/wants?name=…&state=done&sort=out`, the first page; defaults stay out of it. */
export function addressOf(filter: WantsFilter): string {
  const query = new URLSearchParams();
  if (filter.name) query.set("name", filter.name);
  if (filter.shown !== "open") query.set("state", filter.shown);
  if (filter.sort !== "state") query.set("sort", filter.sort);
  const search = query.toString();
  return search ? `/wants?${search}` : "/wants";
}

/** want_list's `states`: none for Open, so the server's default holds. */
export function statesOf(shown: Shown, every: WantState[]): WantState[] | undefined {
  switch (shown) {
    case "open":
      return undefined;
    case "done":
      return ["available"];
    case "cancelled":
      return ["cancelled"];
    case "all":
      return every;
  }
}
