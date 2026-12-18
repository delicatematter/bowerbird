import type { PlacementRule } from "./types";

/** The Kinds a placement rule may name, also the broad Tags (Rust `Tag::broad`); `show` matches every show. */
export const RULE_KINDS = ["film", "show"] as const;

export type RuleKind = (typeof RULE_KINDS)[number];

/** A kind as a page names its Titles: `films`. */
export const kindsWord = (kind: string) => `${kind}s`;

/** The Library key naming a kind's default Media path. */
export const defaultKey = (kind: string) => `default_for_${kindsWord(kind)}`;

/** A Tag as Rust `Tag::new` makes it, held to it by `tag_forms.json`; empty when nothing is left. */
export const tagOf = (raw: string) =>
  [...raw]
    .map((c) => c.toLowerCase())
    .join("")
    .replace(/[^\p{Alphabetic}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "");

/** A Tag as typed so far, in the form it is saved in; a hyphen just typed stays, as a name's does. */
export const typedTag = (raw: string) => {
  const form = tagOf(raw);
  return form !== "" && /[^\p{Alphabetic}\p{N}]$/u.test(raw) ? `${form}-` : form;
};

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

/** `list` with `item` just before `past` (`by` -1) or just after it (1): a card moved past its neighbor in a column. */
export function movedPast<T>(list: T[], item: T, past: T, by: -1 | 1): T[] {
  const rest = list.filter((other) => other !== item);
  const at = rest.indexOf(past) + (by > 0 ? 1 : 0);
  return [...rest.slice(0, at), item, ...rest.slice(at)];
}

/** `mediaPaths` with `entry` in place of the one of its id; a new id goes last. */
export function put<T extends { id?: unknown }>(mediaPaths: T[], entry: T): T[] {
  const index = mediaPaths.findIndex((other) => other.id === entry.id);
  return index < 0 ? [...mediaPaths, entry] : mediaPaths.map((other, at) => (at === index ? entry : other));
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
