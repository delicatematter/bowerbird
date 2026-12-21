// The unit after a field (design language rule 43): a menu where the value has more than one, else plain text. The
// stored form never changes shape: 1.5 typed in hours stores `1h30m`. Only `UnitInput` converts.
import type { Field } from "./types.ts";
import { percentValue, rateBytes, sizeBytes, spanSeconds } from "./words.ts";

export type Unit = {
  /** What stands after the field: `hrs`, `GB/h`, `%`. */
  word: string;
  /** The stored value's number in this unit; null when it does not read. */
  number: (stored: string) => number | null;
  /** The value to store for a number typed in this unit. */
  stored: (number: number) => string;
  /** Whole numbers only: a count of calls or a port. */
  whole?: boolean;
  /** A length of time: its unit letter (`h`), so its word is singular for 1. */
  letter?: string;
  /** Its name in `menu`. */
  key?: string;
  /** The units the field offers instead; none where the value is only ever written in this one. */
  menu?: Menu;
};

type Menu = {
  keys: string[];
  unit: (key: string) => Unit;
  /** The unit a stored value opens in; null when it does not read. */
  of: (stored: string) => string | null;
};

/** The unit `stored` opens in; `unit` for an empty one, or where there is no menu. */
export function fittingUnit(stored: string | null | undefined, unit: Unit): Unit {
  const key = stored ? unit.menu?.of(stored) : null;
  return unit.menu && key ? unit.menu.unit(key) : unit;
}

/** What `unit`'s menu offers, itself included; empty where it is plain text. */
export function menuUnits(unit: Unit): Unit[] {
  const { menu, key } = unit;
  if (!menu || !key) return [];
  return (menu.keys.includes(key) ? menu.keys : [key, ...menu.keys]).map(menu.unit);
}

const SPAN_PARTS: [letter: string, seconds: number][] = [
  ["w", 604_800],
  ["d", 86_400],
  ["h", 3_600],
  ["m", 60],
  ["s", 1],
];

/** Time units are words (design language rule 45): singular for 1, else plural. Data sizes and rates keep their short forms. */
const TIME_WORDS: Record<string, [one: string, many: string]> = {
  s: ["sec", "secs"],
  m: ["min", "mins"],
  h: ["hr", "hrs"],
  d: ["day", "days"],
  w: ["week", "weeks"],
  o: ["month", "months"],
  y: ["year", "years"],
};

/** The word for a time unit letter (`s m h d w`, `o` months, `y`): plural unless `count` is 1. */
export function timeWord(letter: string, count = 2): string {
  const [one, many] = TIME_WORDS[letter] ?? [letter, letter];
  return count === 1 ? one : many;
}

/** The unit after a field showing `shown`: a time unit is singular when the field reads 1 (`1 day`), as a shown duration is. */
export function wordAfter(unit: Unit, shown: string): string {
  return unit.letter ? timeWord(unit.letter, Number(shown.trim()) === 1 ? 1 : 2) : unit.word;
}

/** A shown duration part: `1 hr`, `41 secs`. */
export const timeAmount = (count: number, letter: string) => `${count} ${timeWord(letter, count)}`;

/** Whole seconds as a Span, in `letter` when they divide evenly, else largest part first: `1h30m`. */
function spanOf(seconds: number, letter: string): string {
  const size = SPAN_PARTS.find(([l]) => l === letter)?.[1] ?? 1;
  if (seconds % size === 0) return `${seconds / size}${letter}`;
  let rest = seconds;
  return SPAN_PARTS.slice(1)
    .map(([l, s]) => {
      const part = Math.floor(rest / s);
      rest -= part * s;
      return part > 0 ? `${part}${l}` : "";
    })
    .join("");
}

/** A length of time in `letter` (`w`, `d`, `h`, `m` or `s`). Part of a second is rounded off: a Span holds none. */
export function spanUnit(letter: string): Unit {
  const size = SPAN_PARTS.find(([l]) => l === letter)?.[1] ?? 1;
  return {
    word: timeWord(letter),
    letter,
    key: letter,
    menu: SPANS,
    number: (stored) => {
      const seconds = spanSeconds(stored);
      return seconds === null ? null : seconds / size;
    },
    stored: (number) => spanOf(Math.round(number * size), letter),
  };
}

/** The time units a duration field offers after it, largest first. */
export const TIME_MENU = ["d", "h", "m", "s"];

const SPANS: Menu = { keys: TIME_MENU, unit: spanUnit, of: (stored) => (spanSeconds(stored) ? fittingLetter(stored, "s") : null) };

/** The largest menu unit in which a stored Span is a whole number (`3h` reads `h`, `36h` reads `h`, `90m` reads `m`); `fallback` for an empty or zero one. */
export function fittingLetter(stored: string | null | undefined, fallback: string): string {
  const seconds = stored ? spanSeconds(stored) : null;
  if (!seconds) return fallback;
  return TIME_MENU.find((letter) => seconds % (SPAN_PARTS.find(([l]) => l === letter)?.[1] ?? 1) === 0) ?? "s";
}

/** The letter of a Span's largest part other than 0: `1h30m` reads `h`, `0s` reads `s`. */
export function spanLetter(span: string): string | null {
  if (spanSeconds(span) === null) return null;
  const parts = [...span.matchAll(/(\d+)([wdhms])/g)];
  return (parts.find((part) => Number(part[1]) > 0) ?? parts.at(-1))?.[2] ?? null;
}

const SIZE_UNITS = ["TB", "GB", "MB", "KB"];
const SIZE_POWERS: Record<string, number> = { TB: 12, GB: 9, MB: 6, KB: 3 };
/** A typed number as a Size's digits: never in exponent form, and no part of a byte, which a Size does not read. */
const digits = (number: number, power = 9) => String(Number(number.toFixed(power)));

/** A size in `size` (`GB`), or with `perHour` a Rate in `GB/h`. */
export function sizeUnit(size: string, perHour = false): Unit {
  const bytes = 10 ** (SIZE_POWERS[size] ?? 9);
  const per = perHour ? "/h" : "";
  return {
    word: `${size}${per}`,
    key: size,
    menu: perHour ? RATES : SIZES,
    number: (stored) => {
      const read = perHour ? rateBytes(stored) : sizeBytes(stored);
      return read === null ? null : read / bytes;
    },
    stored: (number) => `${digits(number, SIZE_POWERS[size] ?? 9)}${size}${per}`,
  };
}

const writtenSize = (stored: string) => SIZE_UNITS.find((size) => stored.replace(/\/h$/, "").endsWith(size)) ?? null;
const SIZES: Menu = { keys: ["TB", "GB", "MB"], unit: (size) => sizeUnit(size), of: writtenSize };
/** No TB/h: no video plays that fast. */
const RATES: Menu = { keys: ["GB", "MB"], unit: (size) => sizeUnit(size, true), of: writtenSize };

export const MINUTES = spanUnit("m");
export const HOURS = spanUnit("h");
export const GB = sizeUnit("GB");
export const GB_PER_HOUR = sizeUnit("GB", true);
export const PERCENT: Unit = { word: "%", number: percentValue, stored: (number) => `${digits(number)}%` };

/** A Frequency counted per `letter`: `40/10s` on a per-minute key reads 240. A part of a call widens the period: 0.5 is `5/10m`. */
export function frequencyUnit(letter: string): Unit {
  const size = SPAN_PARTS.find(([l]) => l === letter)?.[1] ?? 60;
  return {
    word: `/${timeWord(letter, 1)}`,
    key: letter,
    menu: FREQUENCIES,
    number: (stored) => {
      const match = /^(\d+)\/(.+)$/.exec(stored);
      const per = match && spanSeconds(/^[wdhms]$/.test(match[2]) ? `1${match[2]}` : match[2]);
      return match && per ? (Number(match[1]) * size) / per : null;
    },
    stored: (number) => {
      let scale = 1;
      while (!Number.isInteger(Number((number * scale).toFixed(6))) && scale < 1e6) scale *= 10;
      const count = Math.round(number * scale);
      return scale === 1 ? `${count}/${letter}` : `${count}/${scale}${letter}`;
    },
  };
}

/** The period's unit of a Frequency: `10/m` and `40/10s` read `m` and `s`, `15/10h` reads `h`. */
const frequencyLetter = (frequency: string) => {
  const per = /^\d+\/(.+)$/.exec(frequency)?.[1];
  return per === undefined ? null : /^[wdhms]$/.test(per) ? per : spanSeconds(per) ? fittingLetter(per, "s") : null;
};
const FREQUENCIES: Menu = { keys: TIME_MENU, unit: frequencyUnit, of: frequencyLetter };

/** A plain number whose key names its unit: `engine.poll_interval_seconds` is in seconds. */
const NAMED: [suffix: string, word: string][] = [
  ["_seconds", timeWord("s")],
  ["_minutes", timeWord("m")],
  ["_hours", timeWord("h")],
  ["_days", timeWord("d")],
];

const plain = (word: string, whole: boolean): Unit => ({ word, number: (stored) => (stored.trim() === "" ? null : Number(stored)), stored: (number) => String(number), whole });

/**
 * A Field's unit while it is empty: the unit of its built-in value, else of its served example. Undefined for a field
 * that has none. A size or rate with neither reads GB.
 */
export function unitOf(field: Field): Unit | undefined {
  const given = [field.default, field.example].find((value): value is string => typeof value === "string");
  switch (field.shape) {
    case "span":
      return spanUnit((given && spanLetter(given)) || "h");
    case "rate":
      return sizeUnit(SIZE_UNITS.find((size) => given?.endsWith(`${size}/h`)) ?? "GB", true);
    case "percent":
      return field.key === "ask_before_dropping_more_than" ? { ...PERCENT, word: "% of files" } : PERCENT;
    case "frequency":
      // The server takes a quota per day alone.
      if (field.key.endsWith(".daily")) return { ...frequencyUnit("d"), menu: undefined };
      return frequencyUnit((given && frequencyLetter(given)) || "m");
    case "integer":
    case "number": {
      const word = NAMED.find(([suffix]) => field.key.endsWith(suffix))?.[1];
      return word ? plain(word, field.shape === "integer") : undefined;
    }
    default:
      return undefined;
  }
}

/** The number a stored value shows: at most three decimals; the stored text itself when it does not read. */
export function shownNumber(stored: string | null | undefined, unit: Unit): string {
  if (stored == null || stored === "") return "";
  const number = unit.number(stored);
  return number === null ? stored : String(Number(number.toFixed(3)));
}

/** What a typed number stores; the text as typed when it is not a number at or above 0, so the field refuses it. */
export function storedOf(text: string, unit: Unit): string | undefined {
  const typed = text.trim();
  if (typed === "") return undefined;
  const number = Number(typed);
  return Number.isFinite(number) && number >= 0 && /^[0-9.]+$/.test(typed) ? unit.stored(number) : typed;
}

/** A value with its unit, as a read-only place writes it: `1.5 hrs`. */
export const unitWords = (stored: string, unit: Unit) => `${shownNumber(stored, unit)} ${unit.word}`;

/** A text input's width (rule 44): an address or a path is wide; a name or a word is as wide as the longest of its example, default and value. */
export type TextWidth = "short" | "mid" | "wide";

export function textWidthOf(field: Field, text: string): TextWidth {
  const seen = [field.example, field.default, text].filter((value): value is string => typeof value === "string");
  if (seen.some((value) => /[/\\]/.test(value))) return "wide";
  const longest = Math.max(0, ...seen.map((value) => value.length));
  return longest <= 14 ? "short" : longest <= 26 ? "mid" : "wide";
}

/** The width steps, in digits: a few, so fields on a page line up (design language rule 44). */
export const DIGIT_STEPS = [4, 6, 10] as const;
export type Digits = (typeof DIGIT_STEPS)[number];

/** How wide a field is: its built-in value's and its upper bound's digits, room for a decimal, at the next step. */
export function digitsOf(field: Field, unit: Unit | undefined): Digits {
  const shown = (value: unknown) => (typeof value === "number" ? String(value) : typeof value === "string" && unit ? shownNumber(value, unit) : "");
  const longest = Math.max(shown(field.default).length, field.maximum == null ? 0 : String(field.maximum).length);
  if (longest === 0) return 6;
  const wanted = longest + (unit?.whole || field.shape === "integer" ? 0 : 2);
  return DIGIT_STEPS.find((step) => step >= wanted) ?? 10;
}
