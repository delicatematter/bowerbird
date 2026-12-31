import type { Field, GivenSecret } from "./types";
import type { FieldMark } from "./words.ts";

/** A Field that one input holds. */
export const scalar = (field: Field) =>
  ["text", "integer", "number", "span", "size", "rate", "size_per", "percent", "frequency", "choice", "switch", "secret", "profile", "media_path"].includes(field.shape);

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

/** A Field's Origin: its word, and the fact its question mark says. */
export type OriginMark = { origin: FieldMark; why: string };

/**
 * Where a simple Field's value comes from, when its `?` says so: a file. `origin` is
 * settings_get's for the key; an edit no longer reads from the file.
 */
export function originMark(changed: boolean, origin?: string | null): OriginMark | undefined {
  if (!changed && origin?.startsWith("file ")) return { origin: "File", why: origin.slice(5) };
  return undefined;
}

/** A key the save reads in Prowlarr: its field shows the mask, and its question mark says why. */
export const takenMark = (given?: GivenSecret): OriginMark | undefined =>
  typeof given === "object" ? { origin: "Prowlarr", why: "the value it has for this site" } : undefined;
