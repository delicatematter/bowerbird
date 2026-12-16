import type { PlacementRule } from "./types";

/** The Kinds a placement rule may name, also the broad Tags (Rust `Tag::broad`); `show` matches every show. */
export const RULE_KINDS = ["film", "show"] as const;

export type RuleKind = (typeof RULE_KINDS)[number];

/** A Tag as Rust `Tag::new` makes it: lowercase, words joined by `-`; empty when nothing is left. */
export const tagOf = (raw: string) =>
  raw
    .toLowerCase()
    .replace(/[^\p{Alphabetic}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "");

/** The most characters a Tag a person adds may hold (Rust `Tag::MAX_CHARS`). */
export const TAG_MAX_CHARS = 40;

/** Past `TAG_MAX_CHARS` in its saved form, counted in code points as Rust counts chars. */
export const tagTooLong = (tag: string) => [...tag].length > TAG_MAX_CHARS;

/** Typed Tags, split at spaces and commas, each once. */
export const tagsOf = (typed: string) => [...new Set(typed.split(/[\s,]+/).map(tagOf).filter(Boolean))];

/** A rule of `kind` needing every typed Tag; `tags` left out when there are none, as Config writes it. */
export const ruleOf = (kind: RuleKind, typed: string): PlacementRule => {
  const tags = tagsOf(typed);
  return tags.length > 0 ? { kind, tags } : { kind };
};

/** `list` with the item at `index` swapped with its neighbor `by` away. */
export function moved<T>(list: T[], index: number, by: -1 | 1): T[] {
  const to = index + by;
  const next = [...list];
  [next[index], next[to]] = [next[to], next[index]];
  return next;
}

/** `mediaPaths` with `entry` in place of the one of its id; a new id goes last. */
export function put<T extends { id?: unknown }>(mediaPaths: T[], entry: T): T[] {
  const index = mediaPaths.findIndex((other) => other.id === entry.id);
  return index < 0 ? [...mediaPaths, entry] : mediaPaths.map((other, at) => (at === index ? entry : other));
}

/** Each Kind's catch-all: the first Media path with a rule naming that Kind and no Tag. */
export function catchAlls(mediaPaths: { id: string; placement: PlacementRule[] }[]): Record<RuleKind, string | undefined> {
  const catchAll = (kind: RuleKind) =>
    mediaPaths.find((mediaPath) => mediaPath.placement.some((rule) => rule.kind === kind && (rule.tags ?? []).length === 0))?.id;
  return { film: catchAll("film"), show: catchAll("show") };
}

/** The datalist for a Tags input: what is typed so far, then each known Tag not yet typed. */
export function tagSuggestions(typed: string, known: string[]): string[] {
  const words = typed.split(/[\s,]+/);
  const last = tagOf(words.pop() ?? "");
  const before = words.filter(Boolean);
  const have = new Set(before.map(tagOf));
  return known
    .filter((tag) => !have.has(tag) && tag.startsWith(last) && !(RULE_KINDS as readonly string[]).includes(tag))
    .map((tag) => [...before, tag].join(" "));
}
