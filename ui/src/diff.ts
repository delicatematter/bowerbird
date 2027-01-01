// Only types are imported, so `node --test` runs its test without a bundler.
import type { ChangedValue } from "./types";

/** A line gone or new, or "…" where lines between two changes are left out. */
export type DiffLine = { sign: "−" | "+" | "…"; text: string };

/** What changed in one field, or in one entry of a list: `source`, `level 2160p`. */
export type DiffBlock = { of: string; lines: DiffLine[] };

/** A URL's `user:password@` is dropped: it is in no secret field. */
const shown = (text: string) => text.replace(/([a-z][a-z0-9+.-]*:\/\/)[^/@\s]*@/gi, "$1");

const isMap = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);

/** `value` as its config file has it: a text as its own lines, anything else as YAML. */
export function valueLines(value: unknown): string[] {
  if (value === null || value === undefined) return [];
  if (Array.isArray(value)) return value.flatMap((item) => valueLines(item).map((line, index) => `${index === 0 ? "- " : "  "}${line}`));
  if (!isMap(value)) return shown(String(value)).replace(/\n$/, "").split("\n");
  return Object.entries(value).flatMap(([key, item]) => {
    const lines = valueLines(item);
    const [only] = lines;
    if (only === undefined) return item === null || item === undefined ? [] : [`${key}: ${Array.isArray(item) ? "[]" : "{}"}`];
    return lines.length === 1 && typeof item !== "object" ? [`${key}: ${only}`] : [`${key}:`, ...lines.map((line) => `  ${line}`)];
  });
}

/** Past this many pairs to compare, all of the old goes and all of the new comes. */
const MOST_PAIRS = 4_000_000;

/** The lines only in `before` and only in `after`, in order. */
export function diffLines(before: string[], after: string[]): DiffLine[] {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let ends = 0;
  while (ends < before.length - start && ends < after.length - start && before[before.length - 1 - ends] === after[after.length - 1 - ends]) ends++;
  const old = before.slice(start, before.length - ends);
  const now = after.slice(start, after.length - ends);
  const wide = now.length + 1;
  // How many lines `old` from a row and `now` from a column still share.
  const shared = new Uint32Array(old.length * now.length > MOST_PAIRS ? 0 : (old.length + 1) * wide);
  const at = (row: number, column: number) => shared[row * wide + column] ?? 0;
  if (shared.length > 0)
    for (let row = old.length - 1; row >= 0; row--)
      for (let column = now.length - 1; column >= 0; column--)
        shared[row * wide + column] = old[row] === now[column] ? at(row + 1, column + 1) + 1 : Math.max(at(row + 1, column), at(row, column + 1));
  const lines: DiffLine[] = [];
  let [row, column, skipped] = [0, 0, false];
  const put = (sign: "−" | "+", text: string) => {
    if (skipped && lines.length > 0) lines.push({ sign: "…", text: "" });
    skipped = false;
    lines.push({ sign, text });
  };
  while (row < old.length || column < now.length) {
    const [gone, come] = [old[row], now[column]];
    if (shared.length > 0 && gone !== undefined && gone === come) {
      skipped = true;
      row++;
      column++;
    } else if (gone !== undefined && (come === undefined || at(row + 1, column) >= at(row, column + 1))) {
      put("−", gone);
      row++;
    } else if (come !== undefined) {
      put("+", come);
      column++;
    }
  }
  return lines;
}

/** What tells one entry of a list from the others. */
const ENTRY_KEYS = ["name", "id", "resolution", "language", "key", "kind"];

/** A list of groups by what each entry is called, counted where two share it; undefined for any other value. */
function entriesOf(value: unknown): Map<string, { name: string; item: unknown }> | undefined {
  if (value !== null && value !== undefined && !(Array.isArray(value) && value.every(isMap))) return undefined;
  const entries = new Map<string, { name: string; item: unknown }>();
  for (const item of (value ?? []) as Record<string, unknown>[]) {
    const name = String(ENTRY_KEYS.map((key) => item[key]).find((named) => typeof named === "string") ?? "");
    let nth = 1;
    while (entries.has(`${name} ${nth}`)) nth++;
    entries.set(`${name} ${nth}`, { name, item });
  }
  return entries;
}

/** What changed in the field `key`: in each entry that did for a list of groups, or else in the whole value. */
export function fieldDiff(key: string, from: unknown, to: unknown): DiffBlock[] {
  const [before, after] = [entriesOf(from), entriesOf(to)];
  if (before && after) {
    const one = key.slice(key.lastIndexOf(".") + 1).replace(/s$/, "").replace(/_/g, " ");
    const blocks = [...new Set([...before.keys(), ...after.keys()])]
      .map((id) => ({
        of: [one, (after.get(id) ?? before.get(id))?.name].filter(Boolean).join(" "),
        lines: diffLines(valueLines(before.get(id)?.item), valueLines(after.get(id)?.item)),
      }))
      .filter(({ lines }) => lines.length > 0);
    // None: only their order changed.
    if (blocks.length > 0) return blocks;
  }
  return [{ of: key, lines: diffLines(valueLines(from), valueLines(to)) }];
}

/** The diff of each of an event's changed fields. A secret, and a field whose event holds no value, says only that it changed. */
export function valuesDiff(keys: string[], values: ChangedValue[] | undefined): DiffBlock[] {
  if (!values?.length) return keys.map((of) => ({ of, lines: [] }));
  return values.flatMap(({ key, secret, from, to }) => (secret ? [{ of: key, lines: [] }] : fieldDiff(key, from, to)));
}
