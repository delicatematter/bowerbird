import type { Field } from "./types";

/** Why a Field's row says locked or Restarts, if it does. A group's mark is not repeated on its keys. */
export function marks(field: Field, above?: Field): { locked?: string; restarts?: string } {
  return {
    locked: field.locked && !above?.locked ? field.locked : undefined,
    restarts: field.restarts && !above?.restarts ? field.restarts : undefined,
  };
}
