import type { Field } from "./types";
import type { FieldMark } from "./words.ts";

/** A Field that one input holds. */
export const scalar = (field: Field) =>
  ["text", "integer", "number", "span", "rate", "percent", "frequency", "choice", "switch", "secret", "profile", "media_path"].includes(field.shape);

/**
 * A value the person must give: the schema's `required`, less what always holds one anyway (a default, a
 * Switch, a list) and what nobody can give (pinned).
 */
export const mustGive = (field: Field): boolean =>
  field.required && field.default == null && !field.nullable && field.pinned == null && scalar(field) && field.shape !== "switch";

/** Why a Field's row says pinned or Restarts, if it does. A group's mark is not repeated on its keys. */
export function marks(field: Field, above?: Field): { pinned?: string; restarts?: string } {
  return {
    pinned: field.pinned && !above?.pinned ? field.pinned : undefined,
    restarts: field.restarts && !above?.restarts ? field.restarts : undefined,
  };
}

/** A Field's Origin mark: its word, and the fact behind its question mark. */
export type OriginMark = { origin: FieldMark; why?: string };

/** A value that follows its default: left out, or null where the Field has one. */
const followsDefault = (field: Field, value: unknown) => value === undefined || (value === null && field.default != null);

/**
 * The one mark beside a simple Field's key (#2008): pinned, else its Origin. `origin` is settings_get's for the
 * key, null for none. A Config item serves no Origins, so `value` says whether it holds the default; so does an edit.
 */
export function originMark(field: Field, value: unknown, changed: boolean, origin?: string | null, above?: Field): OriginMark | undefined {
  const pinned = marks(field, above).pinned;
  if (pinned) return { origin: "Pinned", why: pinned };
  if (!changed && origin?.startsWith("file ")) return { origin: "File", why: origin.slice(5) };
  const unset = changed || origin === undefined ? followsDefault(field, value) : origin === null;
  return unset && field.default != null ? { origin: "Default" } : undefined;
}
