// A Tracker's or Adapter's `rate_limit`, optional as a whole: its rows write it, and emptying them all removes it.
import { lastKey, same } from "./draft.ts";
import type { Field } from "./types";

type Limit = Record<string, unknown>;

/** The keys that hold a value; undefined when none does, so the item loses `rate_limit`. */
function held(limit: unknown): Limit | undefined {
  const kept = Object.entries((limit ?? {}) as Limit).filter(([, value]) => value != null && value !== "");
  return kept.length > 0 ? Object.fromEntries(kept) : undefined;
}

export const isSet = (limit: unknown): boolean => held(limit) !== undefined;

/** `limit` with `key` at `value`; one back at `original` is `original` itself, so it is no change. */
export function withLimit(limit: unknown, original: unknown, key: string, value: unknown): unknown {
  const next = held({ ...(limit as Limit | null), [key]: value });
  return same(next, held(original)) ? original : next;
}

/**
 * A row's Field. With no limit set nothing is required, and the empty field shows `inForce`, the limit that applies
 * instead. An empty quota reads unset: the served example would read as a limit.
 */
export function limitField(field: Field, set: boolean, inForce?: object | null): Field {
  if (set) return field.nullable ? { ...field, example: null } : field;
  const applied = (inForce as Limit | null | undefined)?.[lastKey(field.key)];
  return { ...field, nullable: true, example: applied == null ? null : String(applied) };
}
