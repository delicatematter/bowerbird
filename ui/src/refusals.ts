// Why a value is refused before any save, and when a form says so. Its fields draw it (`useRefusal`, form-hold.tsx).
// node --test runs this file, and node needs the extension on a runtime import.
import { mustGive } from "./field-marks.ts";
import type { AnyText } from "./free-text.ts";
import { at } from "./tree.ts";
import type { Field, SaveFieldError } from "./types";
import { A_NUMBER, durationLabel, isFrequency, percentValue, rateBytes, sizePerBytes, REQUIRED, sizeBytes, spanSeconds } from "./words.ts";

/** Why a whole number past what its key holds, or past what a page holds exactly, is refused. */
export function outOfRange(number: number, { minimum, maximum }: Partial<Pick<Field, "minimum" | "maximum">>): string | undefined {
  const most = Math.min(maximum ?? Infinity, Number.MAX_SAFE_INTEGER);
  const least = Math.max(minimum ?? -Infinity, Number.MIN_SAFE_INTEGER);
  return number > most ? `A whole number, at most ${most}` : number < least ? `A whole number, at least ${least}` : undefined;
}

/** Why a simple field refuses `value`: what it takes. A value left out follows its default. */
export function valueRefusal(field: Field, value: unknown): AnyText | undefined {
  if (value === undefined) return undefined;
  if (value === null) return field.nullable ? undefined : field.required ? REQUIRED : field.expects;
  // As settings_save refuses it: an emptied required text is missing, not text.
  if (value === "" && field.required && field.shape === "text") return REQUIRED;
  if (field.shape === "integer") {
    // Digits too many for a number stay text (`fromText`), and read as Infinity.
    const range = outOfRange(Number(value), field);
    if (range) return range;
  }
  if (field.shape === "span") {
    const seconds = typeof value === "string" ? spanSeconds(value) : null;
    if (seconds === null) return field.minimum == null ? A_NUMBER : `A number, at least ${durationLabel(field.minimum)}`;
    if (field.minimum != null && seconds < field.minimum) return `At least ${durationLabel(field.minimum)}`;
    return field.maximum != null && seconds > field.maximum ? `At most ${durationLabel(field.maximum)}` : undefined;
  }
  const within = (n: number) => (field.minimum == null || n >= field.minimum) && (field.maximum == null || n <= field.maximum);
  const percent = typeof value === "string" ? percentValue(value) : null;
  const fits =
    field.shape === "integer"
      ? typeof value === "number" && Number.isInteger(value)
      : field.shape === "number"
        ? typeof value === "number" && within(value)
        : field.shape === "choice"
          ? typeof value === "string" && field.choices.includes(value)
          : field.shape === "size"
              ? typeof value === "string" && (sizeBytes(value) ?? -1) >= (field.minimum ?? 0)
              : field.shape === "rate"
                ? typeof value === "string" && rateBytes(value) !== null
                : field.shape === "size_per"
                  ? typeof value === "string" && sizePerBytes(value) !== null
                  : field.shape === "percent"
                    ? percent !== null && within(percent)
                    : field.shape === "frequency"
                      ? typeof value === "string" && isFrequency(value)
                      : true;
  if (fits) return undefined;
  // The field holds a bare number, so the served words, which show the stored form, would mislead.
  if (field.shape === "size" && field.minimum) return "A number, more than 0";
  if (field.shape === "frequency") return "A whole number";
  return ["size", "rate", "size_per"].includes(field.shape) ? A_NUMBER : field.expects;
}

export type Refusal = { field: string; message: AnyText };

/**
 * Every refusal in `value`, keyed as settings_save keys its own: a list's row under its place, a map's entry under its
 * key. `whole`: a key left out is judged too, as in a new item. A Secret is judged by its own input, which knows what is stored.
 */
export function refusalsIn(field: Field, value: unknown, whole = false, key = field.key): Refusal[] {
  if (field.shape === "secret") return [];
  const under = (item: Field, held: unknown, place: string): Refusal[] =>
    item.shape === "group" ? item.fields.flatMap((child) => refusalsIn(child, at(held, child.key), true, `${place}.${child.key}`)) : refusalsIn(item, held, true, place);
  const item = field.item;
  if (field.shape === "list" && item && Array.isArray(value)) return value.flatMap((row, index) => under(item, row, `${key}.${index}`));
  if (field.shape === "map" && item && value !== null && typeof value === "object") return Object.entries(value).flatMap(([name, held]) => under(item, held, `${key}.${name}`));
  const message = value === undefined && whole && mustGive(field) ? REQUIRED : ["list", "map", "group"].includes(field.shape) ? undefined : valueRefusal(field, value);
  return message === undefined ? [] : [{ field: key, message }];
}

/** Whether a refusal shows: an empty value's once its field is left or a save tried, a wrong one's also once typing `paused`. */
export const refusalShows = (refusal: AnyText | undefined, { left, paused, tried }: { left: boolean; paused: boolean; tried: boolean }) =>
  refusal !== undefined && (left || tried || (paused && refusal !== REQUIRED));

const near = (a: string, b: string) => a === b || a.startsWith(`${b}.`) || b.startsWith(`${a}.`);

/** settings_save judges these against each other, so an edit of one may answer a refusal of another. */
const JUDGED_TOGETHER = [["auth"], ["server.public_url", "server.custom_certificate"]];

/** Whether an edit of setting `key` may answer the refusal of setting `refused`: a new save has to say. */
export const mayAnswer = (key: string, refused: string): boolean =>
  near(key, refused) || JUDGED_TOGETHER.some((parts) => [key, refused].every((one) => parts.some((part) => near(one, part))));

/** The refusals an edit leaves standing: one whose own value `read` gives as before. */
export const standing = <T>(refusals: SaveFieldError[], read: (tree: T, refusal: SaveFieldError) => unknown, before: T, after: T) =>
  refusals.filter((refusal) => JSON.stringify(read(before, refusal)) === JSON.stringify(read(after, refusal)));
