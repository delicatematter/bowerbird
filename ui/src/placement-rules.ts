import type { PlacementRule } from "./types";
import { same } from "./draft.ts";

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

/** What Tags are compared by, as Rust compares them: `stand-up` and `standup` are one Tag. */
const tagKey = (tag: string) => tagOf(tag).replaceAll("-", "");

export const hasTag = (tags: string[], tag: string) => tags.some((other) => tagKey(other) === tagKey(tag));

/** Typed Tags, split at commas alone, each once in its first spelling: `talk show` is the one Tag `talk-show`. */
export const tagsOf = (typed: string) =>
  typed
    .split(",")
    .map(tagOf)
    .filter((tag, index, all) => tag !== "" && all.findIndex((other) => tagKey(other) === tagKey(tag)) === index);

/** Tags as a field shows them, read back by `tagsOf`. */
export const tagsText = (tags: string[]) => tags.join(", ");

/** A rule of `kind` needing every typed Tag; `tags` left out when there are none, as Config writes it. */
export const ruleOf = (kind: RuleKind, typed: string): PlacementRule => {
  const tags = tagsOf(typed);
  return tags.length > 0 ? { kind, tags } : { kind };
};

/** `rules` with those of `kind` replaced by `next`; the others keep their places. */
export function withRulesOf(rules: PlacementRule[], kind: RuleKind, next: PlacementRule[]): PlacementRule[] {
  const left = [...next];
  return [...rules.flatMap((rule) => (rule.kind === kind ? left.splice(0, 1) : [rule])), ...left];
}

type Library = Record<string, unknown>;

/** A Media path as the Library lists it. */
type LibraryPath = { id?: unknown; placement?: unknown };

const rulesOf = (mediaPath?: LibraryPath) => (Array.isArray(mediaPath?.placement) ? (mediaPath.placement as PlacementRule[]) : []);

/** Whether a Media path takes Titles of `kind`: by a rule, or as its Default. */
export const takes = (library: Library, mediaPath: LibraryPath, kind: RuleKind) => library[defaultKey(kind)] === mediaPath.id || names(mediaPath, kind);

/**
 * A Media path switched on or off for a Kind, and the Default that changes with it. Off drops the Kind's rules, and a
 * Default goes to the first other Media path. On brings back `own`: what `saved` had for the Kind, else one rule to fill in.
 */
export function kindSwitched<T extends LibraryPath>(library: Library, saved: Library, mediaPath: T, kind: RuleKind, on: boolean, own?: PlacementRule[]): { mediaPath: T; defaults: Record<string, unknown> } {
  const key = defaultKey(kind);
  const listed = (Array.isArray(saved.media_paths) ? saved.media_paths : []) as LibraryPath[];
  const before = listed.find((one) => one.id === mediaPath.id);
  const [rules, kept] = [rulesOf(mediaPath), rulesOf(before)];
  const had = kept.filter((rule) => rule.kind === kind);
  const wasDefault = saved[key] === mediaPath.id;
  const next = withRulesOf(rules, kind, !on ? [] : (own ?? (had.length > 0 || wasDefault ? had : [{ kind }])));
  // All back as saved: in the saved order, so nothing reads changed.
  const back = next.length === kept.length && kept.every((rule) => next.some((other) => same(other, rule)));
  const { placement: _, ...rest } = mediaPath;
  const placement = back ? before?.placement : next.length > 0 ? next : undefined;
  const defaults = on ? (wasDefault ? { [key]: mediaPath.id } : {}) : library[key] === mediaPath.id ? { [key]: listed.find((one) => one.id !== mediaPath.id)?.id } : {};
  return { mediaPath: { ...rest, ...(placement !== undefined && { placement }) } as T, defaults };
}

/** Whether another Media path takes `kind` too: alone, one takes everything of it and asks for no Tag. */
export const shares = (library: Library, id: unknown, kind: RuleKind) =>
  ((Array.isArray(library.media_paths) ? library.media_paths : []) as LibraryPath[]).some((one) => one.id !== id && takes(library, one, kind));

/** The keys a Media path still has to give before a save takes it, as Rust refuses them. `asked`: a download client is set. */
export function lacking(library: Library, mediaPath: LibraryPath & { download_folder?: unknown }, asked: boolean): ("download_folder" | "placement")[] {
  const kinds = RULE_KINDS.filter((kind) => takes(library, mediaPath, kind));
  const untagged = kinds.some((kind) => library[defaultKey(kind)] !== mediaPath.id && rulesOf(mediaPath).some((rule) => rule.kind === kind && !rule.tags?.length));
  const folder = typeof mediaPath.download_folder === "string" && mediaPath.download_folder.trim() !== "";
  return [...(asked && !folder ? (["download_folder"] as const) : []), ...(kinds.length === 0 || untagged ? (["placement"] as const) : [])];
}

/** `list` with `item` just before `past` (`by` -1) or just after it (1): a card moved past its neighbor in a column. */
export function movedPast<T>(list: T[], item: T, past: T, by: -1 | 1): T[] {
  const rest = list.filter((other) => other !== item);
  const at = rest.indexOf(past) + (by > 0 ? 1 : 0);
  return [...rest.slice(0, at), item, ...rest.slice(at)];
}

/** The Library without one Media path; `defaults` names the next default for each Kind it was the default for. */
export function libraryWithout(item: Record<string, unknown>, id: string, defaults: Record<string, string>): Record<string, unknown> {
  const has = (Array.isArray(item.media_paths) ? item.media_paths : []) as { id?: unknown }[];
  return { ...item, ...defaults, media_paths: has.filter((one) => one.id !== id) };
}

/** Whether a Media path's rules name `kind`. */
const names = (mediaPath: { placement?: unknown }, kind: RuleKind) =>
  Array.isArray(mediaPath.placement) && mediaPath.placement.some((rule: PlacementRule) => rule.kind === kind);

/**
 * `mediaPaths` with `entry` in place of the one of its id; a new id goes last. One given its first rule of a Kind
 * enters that column last: with no rule before, the engine moves it below those with one (Rust `Library::settle`); with
 * one of the other Kind, the ones after it in the new column go above it, up to one in both, so the other column keeps
 * its order.
 */
export function put<T extends { id?: unknown; placement?: unknown }>(mediaPaths: T[], entry: T): T[] {
  const index = mediaPaths.findIndex((other) => other.id === entry.id);
  if (index < 0) return [...mediaPaths, entry];
  const [before, after] = [mediaPaths.slice(0, index), mediaPaths.slice(index + 1)];
  const entered = RULE_KINDS.filter((kind) => names(entry, kind) && !names(mediaPaths[index], kind));
  const above: T[] = [];
  if (entered.length === 1) {
    const both = after.findIndex((other) => RULE_KINDS.every((kind) => names(other, kind)));
    const free = both < 0 ? after : after.slice(0, both);
    above.push(...free.filter((other) => names(other, entered[0])));
  }
  return [...before, ...above, entry, ...after.filter((other) => !above.includes(other))];
}

/**
 * The datalist for a Tags input: what is typed so far, then each known Tag not yet typed. One being typed with a space
 * is offered with spaces: the browser lists only what holds the typed text.
 */
export function tagSuggestions(typed: string, known: string[]): string[] {
  const parts = typed.split(",").map((part) => part.trimStart());
  const typing = parts.pop() ?? "";
  const before = parts.map((part) => part.trimEnd()).filter(Boolean);
  return known
    .filter((tag) => !hasTag(before, tag) && tagKey(tag).startsWith(tagKey(typing)) && !(RULE_KINDS as readonly string[]).includes(tag))
    .map((tag) => tagsText([...before, /\s/.test(typing) ? tag.replaceAll("-", " ") : tag]));
}

type PathEntry = { id?: unknown };

/** What an edited Library changes: its Media paths, those in a new place too, and Defaults to mark, and how many changes in all, with those removed. */
export function libraryChanges(from: Record<string, unknown>, item: Record<string, unknown>) {
  const listOf = (library: Record<string, unknown>) => (Array.isArray(library.media_paths) ? (library.media_paths as PathEntry[]) : []);
  const [was, now] = [listOf(from), listOf(item)];
  const inBoth = (list: PathEntry[], other: PathEntry[]) => list.map((entry) => entry.id).filter((id) => other.some((entry) => entry.id === id));
  const [before, after] = [inBoth(was, now), inBoth(now, was)];
  const paths = now.filter((entry) => !same(entry, was.find((one) => one.id === entry.id)) || before.indexOf(entry.id) !== after.indexOf(entry.id)).map((entry) => entry.id);
  const defaults = RULE_KINDS.filter((kind) => !same(from[defaultKey(kind)], item[defaultKey(kind)]));
  return { paths, defaults, count: paths.length + defaults.length + was.length - before.length };
}
