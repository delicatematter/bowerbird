// Tag rules as their pages edit, order and preview them (BEHAVIORS 5.50).
// node --test runs this file, and node needs the extension on a runtime import.
import { same } from "./draft.ts";
import { hasTag } from "./placement-rules.ts";
import { ruleChanges } from "./rule-changes.ts";
import { countOf, sizeTextLabel, typedName } from "./words.ts";

export type TagCondition = { fact: string; test: string; values: string[] };
export type TagRule = { name: string; match?: "all" | "any"; conditions?: TagCondition[]; add?: string[]; add_facts?: string[]; remove?: string[] };
export type TagRuleSet = { name: string; enabled?: boolean; priority?: number; rules?: TagRule[] };
/** A rule set with its id. */
export type SetOf = { id: string; set: TagRuleSet };

export const TAG_RULE_SET = "tag_rule_set";
/** The set each build ships: on or off, and nothing else. It always runs first. */
export const BUILT_IN = "built-in";

export const isOn = (set: TagRuleSet) => set.enabled !== false;

/** The sets in the order they run, as the engine sorts them. */
export const inOrder = (sets: SetOf[]): SetOf[] =>
  [...sets].sort((a, b) => Number(b.id === BUILT_IN) - Number(a.id === BUILT_IN) || (a.set.priority ?? 1) - (b.set.priority ?? 1) || (a.id < b.id ? -1 : 1));

/** The sets a move of `id` one place changes, each with its new priority; none where it cannot move. */
export function movedSets(sets: SetOf[], id: string, by: -1 | 1): SetOf[] {
  const own = inOrder(sets).filter((one) => one.id !== BUILT_IN);
  const from = own.findIndex((one) => one.id === id);
  const to = from + by;
  if (from < 0 || to < 0 || to >= own.length) return [];
  [own[from], own[to]] = [own[to], own[from]];
  return own.flatMap((one, index) => (one.set.priority === index + 1 ? [] : [{ id: one.id, set: { ...one.set, priority: index + 1 } }]));
}

/** A new set's priority: after every other. */
export const lastPriority = (sets: SetOf[]) => 1 + Math.max(0, ...sets.map((one) => one.set.priority ?? 1));

/** A new set's id: its name in the id's charset, numbered while taken. */
export function newSetId(name: string, taken: string[]): string {
  const base = typedName(name) || "rules";
  // `new` is the add page's address.
  const used = [...taken, BUILT_IN, "new"];
  let id = base;
  for (let n = 2; used.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** Every Tag a set's rules add, each once. */
export const tagsAdded = (set: TagRuleSet) => [...new Set((set.rules ?? []).flatMap((rule) => rule.add ?? []))];

/** Every fact a set's rules add as a Tag, each once. */
export const factsAdded = (set: TagRuleSet) => [...new Set((set.rules ?? []).flatMap((rule) => rule.add_facts ?? []))];

// ---- One rule

export type FactInfo = { fact: string; word: string; sample: string; of: "Films and shows" | "Films" | "Shows"; holds: "text" | "word" | "language" | "country" | "number" | "tag" | "age" | "size"; words?: string[]; /** Only a Tidy rule reads it. */ tidy?: boolean };

export const FACTS: FactInfo[] = [
  { fact: "kind", word: "Kind", sample: "film, show", of: "Films and shows", holds: "word", words: ["film", "show"] },
  { fact: "genre", word: "Genre", sample: "Animation, Comedy, Drama", of: "Films and shows", holds: "text" },
  { fact: "genre_or_keyword", word: "Genre or Keyword", sample: "kids, documentary", of: "Films and shows", holds: "text" },
  { fact: "original_language", word: "Original language", sample: "English, Japanese", of: "Films and shows", holds: "language" },
  { fact: "country", word: "Country", sample: "Japan, Norway", of: "Films and shows", holds: "country" },
  { fact: "year", word: "Year", sample: "2016", of: "Films and shows", holds: "number" },
  { fact: "rating", word: "Rating", sample: "7.8", of: "Films and shows", holds: "number" },
  { fact: "votes", word: "Votes", sample: "1200", of: "Films and shows", holds: "number" },
  { fact: "tag", word: "Tag", sample: "kids, bbc", of: "Films and shows", holds: "tag" },
  { fact: "keyword", word: "Keyword", sample: "adult animation, christmas", of: "Films", holds: "text" },
  { fact: "studio", word: "Studio", sample: "Pixar, A24", of: "Films", holds: "text" },
  { fact: "network", word: "Network", sample: "BBC One, HBO", of: "Shows", holds: "text" },
  { fact: "show_type", word: "Show type", sample: "Miniseries, Talk show, News", of: "Shows", holds: "word", words: ["scripted", "miniseries", "talk_show", "news", "reality", "documentary"] },
  { fact: "status", word: "Status", sample: "Continuing, Ended", of: "Shows", holds: "word", words: ["continuing", "ended"] },
  { fact: "arrived", word: "Arrived", sample: "over 1 year ago", of: "Films and shows", holds: "age", tidy: true },
  { fact: "size", word: "Size", sample: "at least 60 GB", of: "Films and shows", holds: "size", tidy: true },
  { fact: "last_watched", word: "Last watched", sample: "over 6 months ago", of: "Films and shows", holds: "age", tidy: true },
  { fact: "watched", word: "Watched", sample: "Never, Part, All", of: "Films and shows", holds: "word", words: ["never", "part", "all"], tidy: true },
  { fact: "watched_by", word: "Watched by", sample: "a Jellyfin User", of: "Films and shows", holds: "text", tidy: true },
];

/** A fact a rule adds as a Tag, by its word. */
export const TAG_FACTS: Record<string, string> = {
  kind: "Kind",
  genre: "Genre",
  keyword: "Keyword",
  studio: "Studio",
  network: "Network",
  original_language: "Original language",
  country: "Country",
  show_type: "Show type",
  decade: "Decade",
};

/** Facts a Title has several of, each its own Tag. */
export const SEVERAL = ["genre", "keyword", "studio", "network", "country"];

const TESTS: Record<string, string> = { is: "is", is_not: "is not", contains: "contains", from: "at least", to: "at most", over: "over" };

export const factInfo = (fact: string) => FACTS.find((one) => one.fact === fact);
export const testWord = (test: string) => TESTS[test] ?? test;

/** The tests a fact takes, as `Fact::takes` in tag_rule.rs. */
export function testsOf(fact: string): string[] {
  const { holds, tidy } = factInfo(fact) ?? {};
  if (holds === "age") return ["over"];
  if (holds === "size") return ["from", "to"];
  if (tidy) return ["is"];
  if (holds === "number") return ["is", "is_not", "from", "to"];
  return holds === "text" || holds === "tag" ? ["is", "is_not", "contains"] : ["is", "is_not"];
}

/** Such a test compares with one number. */
export const takesOne = (test: string) => test === "from" || test === "to" || test === "over";

const NAMES = { language: new Intl.DisplayNames(["en"], { type: "language" }), country: new Intl.DisplayNames(["en"], { type: "region" }) };

const capital = (word: string) => word.charAt(0).toUpperCase() + word.slice(1).replace(/_/g, " ");

function named(kind: "language" | "country", code: string): string {
  try {
    return NAMES[kind].of(kind === "country" ? code.toUpperCase() : code) ?? code;
  } catch {
    return code;
  }
}

/** A condition's value as a person reads it: `ja` is Japanese, `talk_show` is Talk show. */
export function valueWord(fact: string, value: string): string {
  const holds = factInfo(fact)?.holds;
  if (holds === "word") return capital(value);
  if (holds === "age") return `${value} ago`;
  if (holds === "size") return sizeTextLabel(value);
  if (holds !== "language" && holds !== "country") return value;
  const name = named(holds, value);
  return name === value && value.length > 3 ? capital(value) : name;
}

const LETTERS = [..."abcdefghijklmnopqrstuvwxyz"];
const codes = (kind: "language" | "country") =>
  LETTERS.flatMap((a) => LETTERS.map((b) => a + b)).flatMap((code) => {
    const name = named(kind, code);
    return name.toLowerCase() === code || name === "Unknown Region" ? [] : [{ code: kind === "country" ? code.toUpperCase() : code, name }];
  });
const known: Partial<Record<string, { code: string; name: string }[]>> = {};

/** What is offered while a value is typed: languages and countries by name, and the known Tags. */
export function offered(fact: string, tags: string[]): string[] {
  const holds = factInfo(fact)?.holds;
  if (holds === "tag") return tags;
  if (holds !== "language" && holds !== "country") return [];
  return [...new Set((known[holds] ??= codes(holds)).map((one) => one.name))].sort();
}

/** `typed` as the rule holds it: a language or country by its code. */
export function valueOf(fact: string, typed: string): string {
  const text = typed.trim().replace(/\s+/g, " ");
  const holds = factInfo(fact)?.holds;
  if (holds !== "language" && holds !== "country") return text;
  return (known[holds] ??= codes(holds)).find((one) => one.name.toLowerCase() === text.toLowerCase())?.code ?? text;
}

/** A condition with another fact: a test and values it does not take go. */
export function withFact(condition: TagCondition, fact: string): TagCondition {
  const holds = (one: string) => factInfo(one)?.holds;
  return { fact, test: testsOf(fact).includes(condition.test) ? condition.test : testsOf(fact)[0], values: holds(fact) === holds(condition.fact) && holds(fact) !== "word" ? condition.values : [] };
}

export const withTest = (condition: TagCondition, test: string): TagCondition => ({ ...condition, test, values: takesOne(test) ? condition.values.slice(0, 1) : condition.values });

/** A set as its file holds it. The server leaves a refused value out, so each one a page reads gets a blank. */
export function filled(item: object): TagRuleSet {
  const { name, rules, ...rest } = item as Partial<TagRuleSet>;
  const condition = (one: Partial<TagCondition> | null): TagCondition => ({ ...one, fact: one?.fact ?? "", test: one?.test ?? "is", values: one?.values ?? [] });
  const rule = (one: Partial<TagRule> | null): TagRule => ({ ...one, name: one?.name ?? "", ...(one?.conditions && { conditions: one.conditions.map(condition) }) });
  return { priority: 0, ...rest, name: name ?? "", ...(rules && { rules: rules.map(rule) }) };
}

/** The Tags a rule both adds and removes, which no save takes. */
export const addedAndRemoved = ({ add = [], remove = [] }: TagRule) => remove.filter((tag) => add.includes(tag));

/** What a rule needs before the server is asked. */
export const isWhole = (rule: TagRule) =>
  addedAndRemoved(rule).length === 0 &&
  rule.name.trim() !== "" &&
  (rule.conditions ?? []).every((one) => one.fact !== "" && one.values.length > 0) &&
  [rule.add, rule.add_facts, rule.remove].some((some) => (some ?? []).length > 0);

/** `rule` as it is saved: nothing empty is written. */
export function trimmed(rule: TagRule): TagRule {
  const { name, match, conditions = [], add = [], add_facts = [], remove = [] } = rule;
  return {
    name: name.trim(),
    ...(match === "any" && { match }),
    ...(conditions.length > 0 && { conditions }),
    ...(add.length > 0 && { add }),
    ...(add_facts.length > 0 && { add_facts }),
    ...(remove.length > 0 && { remove }),
  };
}

/** `trimmed` drops what the server fills in, so a rule it answered with equals one made here. */
const alike = (a: TagRule, b: TagRule) => same(trimmed(a), trimmed(b));

/** Which of `rules` are new, edited or moved since `from`: one is known by its name, or by all but its name. */
export const changedRules = (rules: TagRule[], from: TagRule[]) =>
  ruleChanges(rules, from, [alike, (a, b) => a.name === b.name, (a, b) => alike({ ...a, name: "" }, { ...b, name: "" })]);

/** How many of a set's rows an edit marks: its name, its switch, each changed rule and each deleted one. */
export function setChanges(set: TagRuleSet, from: TagRuleSet): number {
  return Number(set.name !== from.name) + Number(isOn(set) !== isOn(from)) + changedRules(set.rules ?? [], from.rules ?? []).count;
}

/** A set that adds a Tag no Title has where `rule` holds: the Titles its plan gives it to are those the rule matches. */
export const PROBE = "rule-matches";
export const probeOf = (rule: TagRule): TagRuleSet => ({ name: PROBE, priority: 4_000_000_000, rules: [{ ...trimmed(rule), name: PROBE, add: [PROBE], add_facts: [], remove: [] }] });

type Change = { name: string; year?: number | null; before: string[]; after: string[] };

export const titleName = ({ name, year }: Pick<Change, "name" | "year">) => (year == null ? name : `${name} (${year})`);

/** The Titles a probe's plan matched; the rest of the plan is older saves' changes. */
export const matchedBy = (changes: Change[]) => changes.filter((one) => one.after.includes(PROBE)).map(titleName);

// ---- A set as a file

/** A set's file, for Export: its order is this install's own. */
export const setFile = ({ name, rules = [] }: TagRuleSet) => `${JSON.stringify({ name, rules }, null, 2)}\n`;

/** The set in an exported file; undefined when it is none. What a rule may hold, the server judges. */
export function setFrom(text: string): TagRuleSet | undefined {
  let read: unknown;
  try {
    read = JSON.parse(text);
  } catch {
    return undefined;
  }
  const { name, rules } = (read ?? {}) as Partial<TagRuleSet>;
  const isRule = (rule: unknown) => rule !== null && typeof rule === "object" && typeof (rule as TagRule).name === "string";
  return typeof name === "string" && Array.isArray(rules) && rules.every(isRule) ? { name, rules } : undefined;
}

// ---- The Preview

/** Where a Title's files are, or its next would go, and where its new Tags send them (`MediaPathShift`). */
type Shifts = { media_path: { from?: string | null; to?: string | null; has_files: boolean; refused?: string | null } };

/** Whether a Title's Media path changes with its Tags. */
export const shifts = ({ media_path: { from, to } }: Shifts) => to != null && from !== to;

/** Whether its files would move there. */
export const moves = (one: Shifts) => shifts(one) && one.media_path.has_files && one.media_path.refused == null;

/** The Preview's rows: only those that change Media path with `onlyShifts`, and those that move first once `moving` is ticked. */
export function previewOrder<T extends Shifts>(changes: T[], { onlyShifts, moving }: { onlyShifts: boolean; moving: boolean }): T[] {
  const shown = onlyShifts ? changes.filter(shifts) : changes;
  return moving ? [...shown.filter(moves), ...shown.filter((one) => !moves(one))] : shown;
}

export const moveLabel = (n: number) => `Move ${countOf(n, "Title")}`;

/** Which of a Title's Tags go, come and stay. */
export function tagsMarked({ before, after }: { before: string[]; after: string[] }) {
  const removed = before.filter((tag) => !hasTag(after, tag));
  const added = after.filter((tag) => !hasTag(before, tag));
  const kept = before.filter((tag) => hasTag(after, tag));
  return { removed, added, kept };
}

// ---- Why a Title has its Tags

type RuleRef = { rule_set: string; rule: string };
type RuledTag = { tag: string; origin: string; shown: boolean; given_by: RuleRef[]; taken_by?: RuleRef | null };

/** One line of why: `by` a rule, or a person without it. */
export type Why = { did: "given" | "added" | "removed"; by?: RuleRef };

const listed = (names: string[]) => (names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : (names[0] ?? ""));

const samePlace = (a: RuleRef, b: RuleRef) => a.rule_set === b.rule_set && a.rule === b.rule;

/** Each Tag with what gave it and what took it away, those the Title no longer has first. */
export function whyRows(tags: RuledTag[]): { tag: string; shown: boolean; why: Why[] }[] {
  const rows = tags.map(({ tag, shown, origin, given_by, taken_by }) => {
    // One line for each set: `Genres and Animation`.
    const once = given_by.filter((ref, at) => given_by.findIndex((other) => samePlace(ref, other)) === at);
    const given = [...new Set(once.map((ref) => ref.rule_set))].map((rule_set) => ({ rule_set, rule: listed(once.filter((ref) => ref.rule_set === rule_set).map((ref) => ref.rule)) }));
    if (!shown) {
      const why: Why[] = given.map((by) => ({ did: "added", by }));
      if (taken_by) why.push({ did: "removed", by: taken_by });
      if (origin === "removed") why.push({ did: "removed" });
      return { tag, shown, why };
    }
    const why: Why[] = origin === "added" || given.length === 0 ? [{ did: "added" }] : given.map((by) => ({ did: "given", by }));
    return { tag, shown, why };
  });
  return [...rows.filter((row) => !row.shown), ...rows.filter((row) => row.shown)];
}
