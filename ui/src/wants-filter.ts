// Type-only imports, so `node --test` runs its test without a bundler.
import type { WantSort, WantState } from "./types";

/** Which Wants the list shows: Open (title_list_wanted's default, vocabulary's Open), All, or one state. */
export type Shown = "open" | "all" | WantState;

export const SORTS: { label: string; value: WantSort }[] = [
  { label: "By state", value: "state" },
  { label: "By name", value: "name" },
  { label: "By date added", value: "added" },
  { label: "By out date", value: "released" },
  { label: "By last search", value: "attempted" },
  { label: "By next search", value: "next" },
];

/** `missing`: only Wants with a film or episode missing, whatever their state says first, as No Tracker does before setup's Tracker step. */
export type WantsFilter = { name: string; shown: Shown; sort: WantSort; missing?: boolean };

/** `every` is each WantState, so an address naming no state reads as Open. */
export function filterOf(query: URLSearchParams, every: readonly WantState[]): WantsFilter {
  const state = query.get("state");
  const known = every.includes(state as WantState) ? TAB_OF[state as WantState] ?? (state as WantState) : undefined;
  const shown: Shown = state === "all" ? "all" : known ?? "open";
  return {
    name: query.get("name") ?? "",
    shown,
    sort: SORTS.find((s) => s.value === query.get("sort"))?.value ?? "state",
    missing: query.has("missing"),
  };
}

/** `/wants?name=…&state=missing&sort=name`, the first page; defaults stay out of it. */
export function addressOf(filter: WantsFilter): string {
  const query = new URLSearchParams();
  if (filter.name) query.set("name", filter.name);
  if (filter.shown !== "open") query.set("state", filter.shown);
  if (filter.sort !== "state") query.set("sort", filter.sort);
  if (filter.missing) query.set("missing", "1");
  const search = query.toString();
  return search ? `/wants?${search}` : "/wants";
}

/** A state that reads another's word lists under that one's tab: Off target reads In Library. */
export const TAB_OF: Partial<Record<WantState, WantState>> = { off_target: "available" };

/** title_list_wanted's `states`: none for Open, so the server's default holds. */
export function statesOf(shown: Shown, every: readonly WantState[]): WantState[] | undefined {
  switch (shown) {
    case "open":
      return undefined;
    case "all":
      return [...every];
    default:
      return [shown, ...every.filter((state) => TAB_OF[state] === shown)];
  }
}
