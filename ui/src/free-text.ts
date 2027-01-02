import { capitalized, shownLine } from "./words.ts";

declare const text: unique symbol;

/**
 * An error, or what another program said. JSX shows it as it is, and nothing reads it: TypeScript refuses to match, cut,
 * compare or join one. What looks inside is in this file, and `scripts/free-text.test.ts` keeps it so.
 *
 * As a `symbol` it fits in no template or sum, and as an `Iterable`, which a string is, it is a ReactNode.
 */
export type FreeText = symbol & Iterable<never> & { readonly [text]: true; readonly toString: never };

/** The page's own words, or an answer's text. */
export type AnyText = FreeText | string;

const inside = (said: AnyText): string => said as unknown as string;

/** The page's own words where an answer's text can stand, such as an error a page raises itself. */
export const freeText = (words: string): FreeText => words as unknown as FreeText;

/** Whether it is a text, where an answer holds one or something else. */
export const isText = (said: unknown): said is FreeText => typeof said === "string";

/** Texts in one line, with `between` between them; an empty one is left out. */
export const joinedText = (parts: AnyText[], between: string): FreeText => freeText(parts.map(inside).filter(Boolean).join(between));

/** Its `code` spans, each odd part, for `withCode`. */
export const codeParts = (said: AnyText): string[] => inside(said).split("`");

/** As `capitalized` has the page's own words. */
export const capitalText = (said: FreeText): FreeText => freeText(capitalized(inside(said)));

/** An error without its code and with its constants in words, as `shownLine` writes it. */
export function shownError(said: FreeText): FreeText;
export function shownError(said: FreeText | null | undefined): FreeText | undefined;
export function shownError(said: FreeText | null | undefined): FreeText | undefined {
  return said == null ? undefined : freeText(shownLine(inside(said)));
}

/** An Automation's error, its place as its page writes it: "4:67 no field nme". */
export const runError = (said: FreeText): FreeText =>
  freeText(shownLine(inside(said).replace(/^line (\d+)(?:, column (\d+))?: /, (_, line, column) => (column ? `${line}:${column} ` : `${line} `))));

/** A text where only a string fits: an attribute, or what an Error is made with. */
export const quoted = (said: AnyText): string => inside(said);

/** A text that code still reads. `scripts/text-breaks.json` counts the uses in each file, and none may join. */
export function readToday(said: FreeText): string;
export function readToday<Nothing extends null | undefined>(said: FreeText | Nothing): string | Nothing;
export function readToday(said: FreeText | null | undefined): string | null | undefined {
  return said == null ? said : inside(said);
}
