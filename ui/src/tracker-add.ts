// Type-only imports, so `node --test` runs its test without a bundler.
import type { ListedScript } from "./types";

/** `at(item, "script")` from tree.ts, copied: node cannot resolve its extensionless runtime import. */
const scriptOf = (item: unknown) =>
  item !== null && typeof item === "object" ? (item as { script?: unknown }).script : undefined;

/** The named scripts no Tracker uses yet, as its id or its `script`. */
export function offeredScripts(scripts: ListedScript[], items: { id: string; item: unknown }[]): ListedScript[] {
  const taken = new Set(items.flatMap(({ id, item }) => [id, scriptOf(item)]));
  return scripts.filter((script) => script.name && !taken.has(script.id));
}

/** A named script as a new Tracker: its address, and each Access name's Secret to fill in. */
export function newTracker(script: ListedScript): unknown {
  return {
    script: script.id,
    site: { url: script.url, access: Object.fromEntries(script.access.map((name) => [name, ""])) },
  };
}
