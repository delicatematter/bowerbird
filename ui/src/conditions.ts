// What a form tests of a Title and does to its Tags, as every page edits and words it.
// node --test runs this file, and node needs the extension on a runtime import.
import { gbOf, gbText, typedName } from "./words.ts";

export type Condition = { fact: string; test: string; values: string[]; /** Why the page emptied it. It has no fact then, so no save sends it. */ cleared?: string };
export type Rule = { match?: "all" | "any"; conditions?: Condition[]; add?: string[]; add_facts?: string[]; remove?: string[] };

/** The new priority of each of `ordered` that a move of `id` one place changes; none where it cannot move. */
export function renumbered(ordered: { id: string; priority?: number }[], id: string, by: -1 | 1): Map<string, number> {
  const rows = [...ordered];
  const from = rows.findIndex((one) => one.id === id);
  const to = from + by;
  if (from < 0 || to < 0 || to >= rows.length) return new Map();
  [rows[from], rows[to]] = [rows[to], rows[from]];
  return new Map(rows.flatMap((one, index) => (one.priority === index + 1 ? [] : [[one.id, index + 1] as const])));
}

/** A new item's id: its name in the id's charset, numbered while taken; `unnamed` where the charset takes none of it. */
export function newItemId(name: string, taken: string[], unnamed: string): string {
  const base = typedName(name) || unnamed;
  // `new` is the add page's address.
  const used = [...taken, "new"];
  let id = base;
  for (let n = 2; used.includes(id); n++) id = `${base}-${n}`;
  return id;
}

export type FactInfo = { fact: string; word: string; sample: string; of: "Films and shows" | "Films" | "Shows"; /** `held`: known only of what is held, one film, show or season at a time. */ holds: "text" | "word" | "language" | "country" | "number" | "held" | "tag" | "list"; words?: string[]; /** A number of GB, typed in any of `SIZE_WORDS`. */ size?: true };

export const SIZE_WORDS = ["TB", "GB", "MB"];

export const FACTS: FactInfo[] = [
  { fact: "kind", word: "Kind", sample: "film, show", of: "Films and shows", holds: "word", words: ["film", "show"] },
  { fact: "genre", word: "Genre", sample: "Animation, Comedy, Drama", of: "Films and shows", holds: "text" },
  { fact: "genre_or_keyword", word: "Genre or keyword", sample: "kids, documentary", of: "Films and shows", holds: "text" },
  { fact: "original_language", word: "Original language", sample: "English, Japanese", of: "Films and shows", holds: "language" },
  { fact: "country", word: "Country", sample: "Japan, Norway", of: "Films and shows", holds: "country" },
  { fact: "year", word: "Year", sample: "2016", of: "Films and shows", holds: "number" },
  { fact: "rating", word: "Rating", sample: "7.8", of: "Films and shows", holds: "number" },
  { fact: "votes", word: "Votes", sample: "1200", of: "Films and shows", holds: "number" },
  { fact: "tag", word: "Tag", sample: "kids, bbc", of: "Films and shows", holds: "tag" },
  { fact: "list", word: "List", sample: "friends, sunday-films", of: "Films and shows", holds: "list" },
  { fact: "keyword", word: "Keyword", sample: "adult animation, christmas", of: "Films", holds: "text" },
  { fact: "studio", word: "Studio", sample: "Pixar, A24", of: "Films", holds: "text" },
  { fact: "network", word: "Network", sample: "BBC One, HBO", of: "Shows", holds: "text" },
  { fact: "show_type", word: "Show type", sample: "Miniseries, Talk show, News", of: "Shows", holds: "word", words: ["scripted", "miniseries", "talk_show", "news", "reality", "documentary"] },
  { fact: "status", word: "Status", sample: "Continuing, Ended", of: "Shows", holds: "word", words: ["continuing", "ended"] },
  { fact: "ongoing", word: "Ongoing", sample: "Yes, No", of: "Shows", holds: "held", words: ["yes", "no"] },
  { fact: "new_episodes", word: "New episodes wanted", sample: "Yes, No", of: "Shows", holds: "held", words: ["yes", "no"] },
  { fact: "wanted", word: "Wanted", sample: "Yes, No", of: "Films and shows", holds: "held", words: ["yes", "no"] },
  { fact: "days_since_played", word: "Days since last play", sample: "365", of: "Films and shows", holds: "held" },
  { fact: "days_since_added", word: "Days since added", sample: "90", of: "Films and shows", holds: "held" },
  { fact: "episodes_in_library", word: "Episodes in the library", sample: "10", of: "Films and shows", holds: "held" },
  { fact: "episodes_total", word: "Total episodes", sample: "24", of: "Films and shows", holds: "held" },
  { fact: "episodes_played", word: "Episodes played", sample: "12", of: "Films and shows", holds: "held" },
  { fact: "episodes_unplayed", word: "Episodes not played", sample: "3", of: "Films and shows", holds: "held" },
  { fact: "size_gb", word: "Size", sample: "40 GB", of: "Films and shows", holds: "held", size: true },
];

/** The facts Add Tag offers beside the typed Tags, each with a Tag it gives, as saved. */
const TAG_FACTS = [
  { fact: "kind", word: "kind", sample: "film" },
  { fact: "genre", word: "genre", sample: "comedy" },
  { fact: "original_language", word: "original language", sample: "japanese" },
  { fact: "country", word: "country", sample: "jp" },
  { fact: "decade", word: "decade", sample: "1990s" },
  { fact: "keyword", word: "keyword", sample: "heist" },
  { fact: "studio", word: "studio", sample: "pixar" },
  { fact: "network", word: "network", sample: "hbo" },
  { fact: "show_type", word: "show type", sample: "miniseries" },
];

/** A fact's word inside a sentence or label. */
export const factInside = (fact: string) => factInfo(fact)?.word.toLowerCase();

export const tagFactWord = (fact: string) => TAG_FACTS.find((one) => one.fact === fact)?.word ?? fact;

/** The facts offered while `typed` stands in the box: those not in `held` with a word that starts so. "its" starts each, as it is shown. */
export const tagFactsFor = (typed: string, held: string[]) =>
  TAG_FACTS.filter(({ fact, word }) => !held.includes(fact) && ` its ${word}`.includes(` ${typed.replaceAll("-", " ").trim().toLowerCase()}`));

const TESTS: Record<string, string> = { is: "is", is_not: "is not", contains: "contains", from: "at least", to: "at most" };

export const factInfo = (fact: string) => FACTS.find((one) => one.fact === fact);
export const testWord = (test: string) => TESTS[test] ?? test;

/** The tests a fact takes, as `RuleFact::takes` in condition.rs. */
export function testsOf(fact: string): string[] {
  const { holds, words } = factInfo(fact) ?? {};
  if (holds === "held") return words ? ["is"] : ["is", "from", "to"];
  if (holds === "number") return ["is", "is_not", "from", "to"];
  return holds === "text" || holds === "tag" ? ["is", "is_not", "contains"] : ["is", "is_not"];
}

/** Such a test compares with one number. */
export const takesOne = (test: string) => test === "from" || test === "to";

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
  const { holds, words, size } = factInfo(fact) ?? {};
  if (words) return capital(value);
  if (size && Number(value) > 0) return gbText(Number(value));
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

/** `typed` as a condition holds it: a language or country by its code, a size in GB. */
export function valueOf(fact: string, typed: string, unit = "GB"): string {
  const text = typed.trim().replace(/\s+/g, " ");
  if (factInfo(fact)?.size && Number(text) > 0) return String(gbOf(`${text}${unit}`) ?? text);
  const holds = factInfo(fact)?.holds;
  if (holds !== "language" && holds !== "country") return text;
  return (known[holds] ??= codes(holds)).find((one) => one.name.toLowerCase() === text.toLowerCase())?.code ?? text;
}

/** A condition with another fact: a test and values it does not take go. */
export function withFact(condition: Condition, fact: string): Condition {
  const [now, was] = [factInfo(fact), factInfo(condition.fact)];
  return { fact, test: testsOf(fact).includes(condition.test) ? condition.test : "is", values: now?.holds === was?.holds && !now?.words && !was?.words ? condition.values : [] };
}

export const withTest = (condition: Condition, test: string): Condition => ({ ...condition, test, values: takesOne(test) ? condition.values.slice(0, 1) : condition.values });

/** A form as its file holds it. The server leaves a refused value out, so each one a page reads gets a blank. */
export function filledRule<T extends Rule>(rule: T): T {
  const condition = (one: Partial<Condition> | null): Condition => ({ ...one, fact: one?.fact ?? "", test: one?.test ?? "is", values: one?.values ?? [] });
  return { ...rule, ...(rule.conditions && { conditions: rule.conditions.map(condition) }) };
}

/** The Tags a rule both adds and removes, which no save takes. */
export const addedAndRemoved = ({ add = [], remove = [] }: Pick<Rule, "add" | "remove">) => remove.filter((tag) => add.includes(tag));

export const conditionsWhole = ({ conditions = [] }: Pick<Rule, "conditions">) => conditions.every((one) => one.fact !== "" && one.values.length > 0);

/** `rule` as it is saved: nothing empty is written. */
export const trimmed = ({ match, conditions = [], add = [], add_facts = [], remove = [] }: Rule): Rule => ({
  ...(match === "any" && { match }),
  ...(conditions.length > 0 && { conditions }),
  ...(add.length > 0 && { add }),
  ...(add_facts.length > 0 && { add_facts }),
  ...(remove.length > 0 && { remove }),
});
