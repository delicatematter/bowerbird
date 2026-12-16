import type { Field } from "./types";

/** A Field that one input holds. */
export const scalar = (field: Field) =>
  ["text", "integer", "number", "span", "rate", "percent", "frequency", "choice", "switch", "secret", "profile", "media_path"].includes(field.shape);

/**
 * A value the person must give: the schema's `required`, less what always holds one anyway (a default, a
 * Switch, a list) and what nobody can give (locked).
 */
export const mustGive = (field: Field): boolean =>
  field.required && field.default == null && !field.nullable && field.locked == null && scalar(field) && field.shape !== "switch";

/** Why a Field's row says locked or Restarts, if it does. A group's mark is not repeated on its keys. */
export function marks(field: Field, above?: Field): { locked?: string; restarts?: string } {
  return {
    locked: field.locked && !above?.locked ? field.locked : undefined,
    restarts: field.restarts && !above?.restarts ? field.restarts : undefined,
  };
}
