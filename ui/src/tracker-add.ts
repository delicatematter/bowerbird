// Imports only what `node --test` resolves without a bundler.
import SECTIONS from "./tracker-sections.json" with { type: "json" };
import type { Field, ListedAdapter } from "./types";

/** `at(item, "adapter")` from tree.ts, copied: node cannot resolve its extensionless runtime import. */
const adapterOf = (item: unknown) =>
  item !== null && typeof item === "object" ? (item as { adapter?: unknown }).adapter : undefined;

/** The named Adapters no Tracker uses yet, as its id or its `adapter`. */
export function offeredAdapters(adapters: ListedAdapter[], items: { id: string; item: unknown }[]): ListedAdapter[] {
  const taken = new Set(items.flatMap(({ id, item }) => [id, adapterOf(item)]));
  return adapters.filter((adapter) => adapter.name && !taken.has(adapter.id));
}

/** A Tracker's keys that are no sign-in value. */
const OWN_KEYS = Object.values(SECTIONS).flat();

const signIn = (item: unknown): Record<string, unknown> =>
  item !== null && typeof item === "object" ? Object.fromEntries(Object.entries(item).filter(([key]) => !OWN_KEYS.includes(key))) : {};

/** The Field of each sign-in value: those the Adapter names, then any `item` still holds that it does not. */
export function signInFields(fields: Field[], names: string[], item: unknown): Field[] {
  const each = fields.find((field) => field.key === "*");
  const unread = Object.keys(signIn(item)).filter((key) => !names.includes(key));
  return each ? [...names, ...unread].map((key) => ({ ...each, key, required: names.includes(key) })) : [];
}

/** A named Adapter as a new Tracker: its address, and each sign-in value to fill in. */
export function newTracker(adapter: ListedAdapter): unknown {
  return { adapter: adapter.id, url: adapter.url, ...Object.fromEntries(adapter.access.map((name) => [name, ""])) };
}

/**
 * A saved Tracker switched to `adapter`: its sign-in values, each keeping the Secret it names now and a new one left
 * to fill in. One the new Adapter does not read goes. One the draft dropped takes its Secret from `saved`, so
 * switching back restores it.
 */
export function switchedAdapter(item: unknown, adapter: ListedAdapter, saved?: unknown): unknown {
  const held = signIn(item);
  const kept = signIn(saved);
  const own = Object.entries(item as object).filter(([key]) => !(key in held));
  return {
    ...Object.fromEntries(own),
    adapter: adapter.id,
    ...Object.fromEntries(adapter.access.map((name) => [name, held[name] ?? kept[name] ?? ""])),
  };
}
