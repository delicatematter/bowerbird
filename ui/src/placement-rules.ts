import { same } from "./draft.ts";

/** The Kinds a placement rule may name, also the broad Tags (Rust `Tag::broad`); `show` matches every show. */
export const RULE_KINDS = ["film", "show"] as const;

export type RuleKind = (typeof RULE_KINDS)[number];

/** A kind as a page names its Titles: `films`. */
export const kindsWord = (kind: string) => `${kind}s`;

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

type Library = Record<string, unknown>;

/** A Media path as the Library lists it: the Kinds it takes, and its Tags, each entry one a Title must have or several it must all have. */
type LibraryPath = { id?: unknown; films?: unknown; shows?: unknown; tags?: unknown };

/** The key of a Media path that says whether it takes a Kind. */
const kindKey = (kind: RuleKind) => `${kind}s` as const;

/** A Media path's Tags. */
export const tagEntries = (mediaPath?: { tags?: unknown }) => (Array.isArray(mediaPath?.tags) ? mediaPath.tags : []) as string[][];

/** A Media path with these Tags; none leaves the key out, as Config writes it. */
export function withTags<T extends LibraryPath>(mediaPath: T, tags: string[][]): T {
  const { tags: _, ...rest } = mediaPath;
  return { ...rest, ...(tags.length > 0 && { tags }) } as T;
}

const pathsOf = (library: Library) => (Array.isArray(library.media_paths) ? library.media_paths : []) as LibraryPath[];

/** Whether a Media path takes Titles of `kind`. */
export const takes = (mediaPath: LibraryPath, kind: RuleKind) => mediaPath[kindKey(kind)] === true;

/** The Kinds both take: between two Media paths, order decides only for these. */
export const sharedKinds = (a: LibraryPath, b: LibraryPath) => RULE_KINDS.filter((kind) => takes(a, kind) && takes(b, kind));

/** The last Media path that takes `kind`: it takes what no Tag above it does (Rust `Library::default_for`). */
export const lastFor = <T extends LibraryPath>(mediaPaths: T[], kind: RuleKind): T | undefined => mediaPaths.filter((one) => takes(one, kind)).at(-1);

const untagged = (mediaPath: LibraryPath) => tagEntries(mediaPath).length === 0;

/** A Media path switched on or off for a Kind. Its Tags stay. */
export function kindSwitched<T extends LibraryPath>(mediaPath: T, kind: RuleKind, on: boolean): T {
  const { [kindKey(kind)]: _, ...rest } = mediaPath;
  return { ...rest, ...(on && { [kindKey(kind)]: true }) } as T;
}

/** Whether another Media path takes `kind` too: alone, one takes everything of it and asks for no Tag. */
export const shares = (library: Library, id: unknown, kind: RuleKind) => pathsOf(library).some((one) => one.id !== id && takes(one, kind));

/** Whether a Media path needs a Tag: it is not the last for every Kind it takes. */
export const needsTag = (library: Library, mediaPath: LibraryPath) => RULE_KINDS.some((kind) => takes(mediaPath, kind) && lastFor(pathsOf(library), kind)?.id !== mediaPath.id);

/** What a Media path still has to give before a save takes it, as Rust refuses it. */
export function lacking(library: Library, mediaPath: LibraryPath & { download_folder?: unknown }): ("download_folder" | "kind" | "tags")[] {
  const folder = typeof mediaPath.download_folder === "string" && mediaPath.download_folder.trim() !== "";
  return [
    ...(!folder ? (["download_folder"] as const) : []),
    ...(RULE_KINDS.some((kind) => takes(mediaPath, kind)) ? [] : (["kind"] as const)),
    ...(untagged(mediaPath) && needsTag(library, mediaPath) ? (["tags"] as const) : []),
  ];
}

/**
 * One press of a Media path's arrow: `past` is the next one that way, none at that end. `asks`: the one of the two the
 * move takes out of the last place of a Kind with no Tag, so its editor opens for one.
 */
export function stepPast<T extends LibraryPath>(mediaPaths: T[], one: T, by: -1 | 1): { past: T; asks?: T } | undefined {
  const at = mediaPaths.indexOf(one);
  const past = mediaPaths[at + by];
  if (!past) return undefined;
  const upper = by < 0 ? one : past;
  return { past, asks: untagged(upper) && sharedKinds(one, past).length > 0 ? upper : undefined };
}

/** `list` with `item` just before `past` (`by` -1) or just after it (1): one moved past another. */
export function movedPast<T>(list: T[], item: T, past: T, by: -1 | 1): T[] {
  const rest = list.filter((other) => other !== item);
  const at = rest.indexOf(past) + (by > 0 ? 1 : 0);
  return [...rest.slice(0, at), item, ...rest.slice(at)];
}

/** The Library without one Media path. One left alone takes films and shows (Rust `Library::settle`). */
export function libraryWithout(item: Record<string, unknown>, id: string): Record<string, unknown> {
  const left = pathsOf(item).filter((one) => one.id !== id);
  return { ...item, media_paths: left.length === 1 ? [withEveryKind(left[0])] : left };
}

/** A Media path that takes films and shows. */
export const withEveryKind = <T extends LibraryPath>(mediaPath: T): T => ({ ...mediaPath, films: true, shows: true });

/** Whether every two Media paths that share a Kind stand in the same order in both lists. */
const sameOrder = (before: LibraryPath[], after: LibraryPath[]) => {
  const at = (one: LibraryPath) => after.findIndex((other) => other.id === one.id);
  return before.every((one, index) => before.slice(index + 1).every((other) => sharedKinds(one, other).length === 0 || at(one) < at(other)));
};

/**
 * `mediaPaths` with `entry` in place of the one of its id, or added. For a Kind it did not take before it goes above the
 * last that takes the Kind, so that one still takes the rest: a new one right above it, an edited one by the move that
 * changes no other order. It stays where it is when no such move is there.
 */
export function put<T extends LibraryPath>(mediaPaths: T[], entry: T): T[] {
  const old = mediaPaths.find((other) => other.id === entry.id);
  const lasts = RULE_KINDS.filter((kind) => takes(entry, kind) && !(old && takes(old, kind))).flatMap((kind) => lastFor(mediaPaths, kind) ?? []);
  if (!old) {
    const at = mediaPaths.findIndex((one) => lasts.includes(one));
    return at < 0 ? [...mediaPaths, entry] : [...mediaPaths.slice(0, at), entry, ...mediaPaths.slice(at)];
  }
  const placed = lasts.reduce((list, last) => {
    if (list.indexOf(old) < list.indexOf(last)) return list;
    return [movedPast(list, last, old, 1), movedPast(list, old, last, -1)].find((next) => sameOrder(mediaPaths, next)) ?? list;
  }, mediaPaths);
  return placed.map((one) => (one === old ? entry : one));
}

/** The least width of a Tag cut to its line, in pixels: a few letters and the ellipsis. */
const CUT_TAG = 56;

/**
 * How many of a Media path's Tags stand on one line `room` wide. A first one too long for it is cut, and counts while
 * `CUT_TAG` of it has room; else none stands there. `more` is the width of the count of the rest, there only when some
 * are left out, and `after` that of what always follows, 0 for nothing.
 */
export function tagsFitting(tags: number[], { room, gap, more, after }: { room: number; gap: number; more: number; after: number }): number {
  const fits = (shown: number) => {
    const line = [...(shown === 1 ? [Math.min(tags[0], CUT_TAG)] : tags.slice(0, shown)), shown < tags.length ? more : 0, after].filter((width) => width > 0);
    return line.reduce((sum, width) => sum + width, gap * (line.length - 1)) <= room;
  };
  let shown = tags.length;
  while (shown > 0 && !fits(shown)) shown--;
  return shown;
}

/** The id of the Media path `after` has and `before` lacks: `put` places one added above the last. */
export const addedId = (before: LibraryPath[], after: LibraryPath[]) => after.find((one) => before.every((other) => other.id !== one.id))?.id;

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

/** What an edited Library changes: its Media paths to mark, those in a new place too, and how many changes in all, with those removed. */
export function libraryChanges(from: Record<string, unknown>, item: Record<string, unknown>) {
  const [was, now] = [pathsOf(from), pathsOf(item)];
  const inBoth = (list: PathEntry[], other: PathEntry[]) => list.map((entry) => entry.id).filter((id) => other.some((entry) => entry.id === id));
  const [before, after] = [inBoth(was, now), inBoth(now, was)];
  const paths = now.filter((entry) => !same(entry, was.find((one) => one.id === entry.id)) || before.indexOf(entry.id) !== after.indexOf(entry.id)).map((entry) => entry.id);
  return { paths, count: paths.length + was.length - before.length };
}
