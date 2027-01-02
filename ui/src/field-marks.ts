import type { AnyText } from "./free-text.ts";
import type { Field, GivenSecret } from "./types";

/** A Field that one input holds. */
export const scalar = (field: Field) =>
  ["text", "integer", "number", "span", "size", "rate", "size_per", "percent", "frequency", "choice", "switch", "secret", "profile", "media_path"].includes(field.shape);

/**
 * A value the person must give: the schema's `required`, less what always holds one anyway (a default, a
 * Switch, a list).
 */
export const mustGive = (field: Field): boolean => field.required && field.default == null && !field.nullable && scalar(field) && field.shape !== "switch";

/** One state a row or group head has: its word, and the fact its question mark says. */
export type StateWord = { word: "Prowlarr" | "Restarts"; why: AnyText };

/** Why a save of a Field restarts Bowerbird, if it does. A group's is not repeated on its keys. */
export const restartsMark = (field: Field, above?: Field): StateWord | undefined =>
  field.restarts && !above?.restarts ? { word: "Restarts", why: field.restarts } : undefined;

/** A key the save reads in Prowlarr: its field shows the mask, and its question mark says why. */
export const takenMark = (given?: GivenSecret): StateWord | undefined =>
  typeof given === "object" ? { word: "Prowlarr", why: "the value it has for this site" } : undefined;
