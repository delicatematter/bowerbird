// Type-only imports, so `node --test` runs its test without a bundler.
import type { ListedAdapter } from "./types";

/** `at(item, "adapter")` from tree.ts, copied: node cannot resolve its extensionless runtime import. */
const adapterOf = (item: unknown) =>
  item !== null && typeof item === "object" ? (item as { adapter?: unknown }).adapter : undefined;

/** The named Adapters no Tracker uses yet, as its id or its `adapter`. */
export function offeredAdapters(adapters: ListedAdapter[], items: { id: string; item: unknown }[]): ListedAdapter[] {
  const taken = new Set(items.flatMap(({ id, item }) => [id, adapterOf(item)]));
  return adapters.filter((adapter) => adapter.name && !taken.has(adapter.id));
}

/** A named Adapter as a new Tracker: its address, and each Access name's Secret to fill in. */
export function newTracker(adapter: ListedAdapter): unknown {
  return {
    adapter: adapter.id,
    site: { url: adapter.url, access: Object.fromEntries(adapter.access.map((name) => [name, ""])) },
  };
}

/**
 * A saved Tracker switched to `adapter`: its Access names, each keeping the Secret it names now and a new one left
 * to fill in. A name the new Adapter does not read goes. A name the draft dropped takes its Secret from `saved`, so
 * switching back restores it.
 */
export function switchedAdapter(item: unknown, adapter: ListedAdapter, saved?: unknown): unknown {
  const tracker = asTracker(item);
  const access = tracker.site?.access ?? {};
  const kept = asTracker(saved).site?.access ?? {};
  return {
    ...tracker,
    adapter: adapter.id,
    site: { ...tracker.site, access: Object.fromEntries(adapter.access.map((name) => [name, access[name] ?? kept[name] ?? ""])) },
  };
}

const asTracker = (item: unknown) => (item !== null && typeof item === "object" ? (item as { site?: { access?: Record<string, unknown> } }) : {});
