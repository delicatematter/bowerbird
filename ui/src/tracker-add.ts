// Imports only what `node --test` resolves without a bundler.
import SECTIONS from "./tracker-sections.json" with { type: "json" };
import type { DirectSite, Field, GivenSecret, InProwlarr, ListedAdapter, Variable } from "./types";

type Values = Record<string, unknown>;

const valuesOf = (item: unknown): Values => (item !== null && typeof item === "object" ? (item as Values) : {});

/** The Adapters a new Tracker can use: each with a name, used or not, since one serves any number of Trackers. */
export const offeredAdapters = (adapters: ListedAdapter[]) => adapters.filter((adapter) => adapter.name);

/** A Tracker's keys that are no sign-in value. */
const OWN_KEYS = Object.values(SECTIONS).flat();

const signIn = (item: unknown): Values => Object.fromEntries(Object.entries(valuesOf(item)).filter(([key]) => !OWN_KEYS.includes(key)));

const plainValues = (item: unknown) => valuesOf(valuesOf(item).variables);

/** A row of a Tracker's page: a Field, with its variable's own words where its Adapter names it. */
export type VariableRow = { field: Field; label?: string; help?: string; /** An API key not every site of the Adapter has. */ keyless?: boolean };

const PLAIN = "variables.";

/** One row for each variable of the Adapter that the site does not tell, in its order, then one for each value `item` still holds that it does not name. */
export function variableRows(fields: Field[], variables: Variable[], item: unknown): VariableRow[] {
  const secret = fields.find((field) => field.key === "*");
  const text = fields.find((field) => field.key === "variables")?.item;
  if (!secret || !text) return [];
  const named = variables.filter((variable) => !variable.found).map((variable): VariableRow => {
    const { name, label, help, choices = [] } = variable;
    const required = !variable.optional;
    const words = { label, ...(help && { help }) };
    if (variable.secret) return { field: { ...secret, key: name, required, nullable: !required }, ...words, ...(isKeyless(variable) && { keyless: true }) };
    const field: Field = {
      ...text,
      key: `${PLAIN}${name}`,
      required,
      default: variable.default ?? null,
      example: variable.example ?? null,
      // An optional choice offers none; an emptied text is left out by `variableValue`.
      ...(choices.length > 0 && { shape: "choice" as const, choices, choice_names: choices, nullable: !required }),
    };
    return { field, ...words };
  });
  const held = [...Object.keys(signIn(item)).map((key) => ({ ...secret, key })), ...Object.keys(plainValues(item)).map((name) => ({ ...text, key: PLAIN + name }))];
  return [...named, ...held.filter(({ key }) => isUnread(key, variables)).map((field) => ({ field: { ...field, required: false } }))];
}

/** Whether `key` is a value of a Tracker that no variable names. */
export const isUnread = (key: string, variables: Variable[]) =>
  (key.startsWith(PLAIN) || !OWN_KEYS.includes(key.split(".")[0])) && !variables.some(({ name, secret }) => key === (secret ? name : PLAIN + name));

/** An API key not every site of its Adapter has, which No API key answers. */
const isKeyless = (variable: Variable) => variable.secret && !!variable.optional && variable.name === "api_key";

/** What an edit of `key` writes: a variable emptied is left out, so its default or its absence holds. A key No API key answers keeps "" for one to come. */
export const variableValue = (key: string, value: unknown, variables: Variable[]) =>
  (value === "" || value === null) && (key.startsWith(PLAIN) || variables.some((variable) => variable.optional && variable.name === key && !(value === "" && isKeyless(variable)))) ? undefined : value;

/** The Secrets a new Tracker is asked for. */
export const askedKeys = (variables: Variable[]) => variables.filter((variable) => variable.secret && (!variable.optional || isKeyless(variable)));

const needed = (variables: Variable[]) => variables.filter((variable) => variable.secret && !variable.optional);

/** A named Adapter as a new Tracker: its address if it has one, and each Secret it needs to fill in. */
export function newTracker(adapter: ListedAdapter, name?: unknown): unknown {
  return {
    adapter: adapter.id,
    ...(name ? { name } : {}),
    url: adapter.url ?? "",
    ...Object.fromEntries(needed(adapter.variables).map((variable) => [variable.name, ""])),
  };
}

/**
 * A saved Tracker switched to `adapter`: each value both Adapters ask for stays, and a new Secret is left to fill in.
 * One the new Adapter does not ask for goes. One the draft dropped comes from `saved`, so switching back restores it.
 */
export function switchedAdapter(item: unknown, adapter: ListedAdapter, saved?: unknown): unknown {
  const held = { ...signIn(saved), ...signIn(item) };
  const plain = { ...plainValues(saved), ...plainValues(item) };
  const own = Object.entries(valuesOf(item)).filter(([key]) => OWN_KEYS.includes(key) && key !== "variables");
  const secrets = adapter.variables.filter((variable) => variable.secret && (!variable.optional || held[variable.name] !== undefined));
  const kept = adapter.variables.filter((variable) => !variable.secret && plain[variable.name] !== undefined);
  return {
    ...Object.fromEntries(own),
    adapter: adapter.id,
    ...Object.fromEntries(secrets.map(({ name }) => [name, held[name] ?? ""])),
    ...(kept.length > 0 && { variables: Object.fromEntries(kept.map(({ name }) => [name, plain[name]])) }),
  };
}

/**
 * `held` as a Tracker that reads its site without Prowlarr: `adapter`, at its own address if it has one, and what is known of the site, each key left to
 * type, and the rest as it was. A feed keeps its name in Prowlarr, as a site can have many.
 */
export function directTracker(held: unknown, adapter: ListedAdapter, { url, variables }: DirectSite): unknown {
  const own = Object.entries(valuesOf(held)).filter(([key]) => OWN_KEYS.includes(key) && key !== "prowlarr" && key !== "variables");
  const asked = adapter.variables.filter(isKeyless).map(({ name }) => [name, ""]);
  const feed = adapter.id === "rss" && { prowlarr_feed: valuesOf(held).name };
  return { ...Object.fromEntries(own), ...(newTracker(adapter) as object), ...Object.fromEntries(asked), url: adapter.url ?? url, ...(variables && { variables }), ...feed };
}

/** `directTracker` as the Tracker `id`, with each key Prowlarr has for its site, `from`, taken from there. */
export function directDraft(id: string, held: unknown, adapter: ListedAdapter, direct: DirectSite, from: InProwlarr | undefined): { item: unknown; secrets: Record<string, GivenSecret> } {
  const item = directTracker(held, adapter, direct) as object;
  if (!from) return { item, secrets: {} };
  const taken = adapter.variables.filter(({ name, secret }) => secret && direct.keys?.includes(name)).map(({ name }) => [name, `${under(id)}${name}`]);
  return { item: { ...item, ...Object.fromEntries(taken) }, secrets: Object.fromEntries(taken.map(([, name]) => [name, from])) };
}

/** The Trackers `names` holds a Secret for. A removed one leaves its own, which a new site must not be sent. */
export const idsWithSecrets = (names: string[]) => names.flatMap((name) => /^tracker\.([^.]+)\./.exec(name)?.[1] ?? []);

/** A new Tracker's id: its typed name in the id's charset, else its Adapter's id, numbered while `taken`. The add page is at `new`. */
export function newTrackerId(name: unknown, adapter: string, taken: string[]): string {
  const slug = (typeof name === "string" ? name : "")
    .normalize("NFKD")
    .toLowerCase()
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 40)
    .replace(/^-|-$/g, "");
  const base = slug || adapter;
  const used = [...taken, "new"];
  let id = base;
  for (let n = 2; used.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** Of the typed `secrets`, those `item` names: `indexer_test` refuses any other. */
export const secretsOf = (item: unknown, secrets: Record<string, GivenSecret>) => {
  const named = Object.values(valuesOf(item));
  return Object.fromEntries(Object.entries(secrets).filter(([name]) => named.includes(name)));
};

const under = (id: string) => `tracker.${id}.`;

/** `item` drafted as the Tracker `from`, as `to`: the Secrets named for it take its new id. */
export const renamedTracker = (item: unknown, from: string, to: string): unknown =>
  Object.fromEntries(Object.entries(valuesOf(item)).map(([key, value]) => [key, value === `${under(from)}${key}` ? `${under(to)}${key}` : value]));

/** The typed Secrets of the Tracker `from`: each name, its name under `to`, and its value. */
export const renamedSecrets = (secrets: Record<string, GivenSecret>, from: string, to: string) =>
  Object.entries(secrets)
    .filter(([name]) => name.startsWith(under(from)))
    .map(([name, value]) => ({ from: name, to: under(to) + name.slice(under(from).length), value }));
