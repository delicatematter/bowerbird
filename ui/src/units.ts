// The unit after a field (design language rule 43): a menu where the value has more than one, else plain text. The
// stored form never changes shape: 1.5 typed in hours stores `1h30m`. Only `UnitInput` converts.
import type { Field } from "./types.ts";
import { NOT_SET, percentValue, rateBytes, sizeBytes, sizePerBytes, spanSeconds } from "./words.ts";

export type Unit = {
  /** What stands after the field: `hrs`, `per min`, `GB/h`, `%`. */
  word: string;
  /** The stored value's number in this unit; null when it does not read. */
  number: (stored: string) => number | null;
  /** The value to store for a number typed in this unit. */
  stored: (number: number) => string;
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

/** A size in a day or a week, `key` as it is stored: `GB/d`. */
function sizePerUnit(key: string): Unit {
  const [size, per] = key.split("/");
  return {
    word: `${size} per ${timeWord(per, 1)}`,
    key,
    menu: SIZES_PER,
    number: (stored) => {
      const read = sizePerBytes(stored);
      return read === null ? null : read / 10 ** SIZE_POWERS[size];
    },
    stored: (number) => `${digits(number, SIZE_POWERS[size])}${key}`,
  };
}

const SIZES_PER: Menu = {
  keys: ["TB/d", "GB/d", "TB/w", "GB/w"],
  unit: sizePerUnit,
  of: (stored) => /(?:TB|GB|MB|KB)\/[dw]$/.exec(stored)?.[0] ?? null,
};

export const GB = sizeUnit("GB");
export const GB_PER_HOUR = sizeUnit("GB", true);
export const PERCENT: Unit = { word: "%", number: percentValue, stored: (number) => `${digits(number)}%` };

/** A Frequency counted per `letter`: `40/10s` on a per-minute key reads 240. A part of a call widens the period: 0.5 is `5/10m`. */
export function frequencyUnit(letter: string): Unit {
  const size = SPAN_PARTS.find(([l]) => l === letter)?.[1] ?? 60;
  return {
    word: `per ${timeWord(letter, 1)}`,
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
/** A Frequency as a person reads it, with the unit its field shows: `10/m` reads "10 per min". */
export function frequencyWords(frequency: string): string {
  return unitWords(frequency, frequencyUnit(frequencyLetter(frequency) ?? "m"));
}

const FREQUENCIES: Menu = { keys: TIME_MENU, unit: frequencyUnit, of: frequencyLetter };

/**
 * A Field's unit while it is empty: the unit of its default value, else of its served example. Undefined for a field
 * that has none. A size or rate with neither reads GB.
 */
export function unitOf(field: Field): Unit | undefined {
  const given = [field.default, field.example].find((value): value is string => typeof value === "string");
  switch (field.shape) {
    case "span":
      return spanUnit((given && spanLetter(given)) || "h");
    case "size":
      return sizeUnit((given && writtenSize(given)) || "GB");
    case "rate":
      return sizeUnit(SIZE_UNITS.find((size) => given?.endsWith(`${size}/h`)) ?? "GB", true);
    case "size_per":
      return sizePerUnit((given && SIZES_PER.of(given)) || "GB/d");
    case "percent":
      return PERCENT;
    case "frequency":
      // The server takes these in one period alone.
      if (field.key.endsWith(".daily")) return { ...frequencyUnit("d"), menu: undefined };
      if (field.key === "auth.password.tries") return { ...frequencyUnit("m"), menu: undefined };
      if (field.key === "auth.password.hourly_tries") return { ...frequencyUnit("h"), menu: undefined };
      return frequencyUnit((given && frequencyLetter(given)) || "m");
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

/**
 * Typed text that brings its own unit, as the number and the unit a reload shows: `250MB` in a GB field is 250 in MB.
 * Null for a bare number, for text that does not read, and for a period the key does not take.
 */
export function unitTyped(text: string, unit: Unit): { text: string; unit: Unit } | null {
  const typed = text.trim();
  if (unit.number(typed) === null || (unit.key && !unit.menu && !typed.endsWith(`/${unit.key}`))) return null;
  const own = fittingUnit(typed, unit);
  return { text: shownNumber(typed, own), unit: own };
}

/** A value with its unit, as a read-only place writes it: `1.5 hrs`. */
export const unitWords = (stored: string, unit: Unit) => {
  const shown = shownNumber(stored, unit);
  return `${shown} ${wordAfter(unit, shown)}`;
};

/**
 * The value an emptied input goes back to once left: the Field's default, shown as any value is. None for a
 * nullable Field, where empty is a choice of none.
 */
export const defaultOf = (field: Field) => (!field.nullable && (typeof field.default === "string" || typeof field.default === "number") ? String(field.default) : undefined);

/** What an empty input with no default value shows. */
export const placeholderOf = (field: Field) => (defaultOf(field) !== undefined ? undefined : field.nullable && field.default != null ? NOT_SET : (field.example ?? (field.nullable ? NOT_SET : undefined)));

/** An address, a path or a name format, by its key, example or default, never by what is typed: its input is long (rule 44). */
export const isLong = (field: Field) =>
  ["url", "proxy"].includes(field.key.split(".").at(-1) ?? "") || field.key.startsWith("naming.") || [field.example, field.default].some((text) => typeof text === "string" && /[/\\]/.test(text));
