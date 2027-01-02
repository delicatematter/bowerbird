// Automations as their pages edit, order and test them.
// node --test runs this file, and node needs the extension on a runtime import.
import { same } from "./draft.ts";
import { conditionsWhole, factInfo, FACTS, filledRule, renumbered, trimmed, type Condition, type Rule } from "./conditions.ts";
import { type FreeText, joinedText } from "./free-text.ts";
import { REQUIRED } from "./words.ts";
import type { Action, ScriptError, SettingsSaveInput, Trigger, WebhookRequest } from "./types";

export const AUTOMATION = "automation";

export const AUTOMATIONS_PATH = "/settings/automations";
/** The add page's id. */
export const NEW = "new";
export const automationPage = (id: string) => `${AUTOMATIONS_PATH}/${encodeURIComponent(id)}`;

/** What an Automation does, each by the name of its script function. Add tag holds its facts apart, in `tag_add_facts`. */
export type Actions = { tag_add?: string[]; tag_add_facts?: string[]; tag_remove?: string[]; cleanup_mark?: boolean; webhook_send?: boolean };
/** `headers`: the Secret each value is kept as, by the header's name. */
export type Webhook = { url: string; headers?: Record<string, string> };
export type Automation = Rule & { name: string; enabled?: boolean; priority?: number; triggers: Trigger[]; actions?: Actions; description?: string; webhook?: Webhook; code?: string };
/** An Automation with its id. */
export type AutomationOf = { id: string; automation: Automation };

/** In the order a Title meets them. */
export const TRIGGERS: Trigger[] = ["title.requested", "title.identified", "title.metadata_refreshed", "title.matched", "title.download_started", "title.download_stalled", "title.placed", "title.enumerated", "season.enumerated"];

/** A trigger in words. Its name stands beside them wherever they are shown. */
export const TRIGGER_WORDS: Record<Trigger, string> = {
  "title.requested": "New want added",
  "title.identified": "Match picked",
  "title.metadata_refreshed": "Details looked up",
  "title.matched": "Release chosen",
  "title.download_started": "Download started",
  "title.download_stalled": "Download stalled",
  "title.placed": "Files placed",
  "title.enumerated": "Each film and show in turn",
  "season.enumerated": "Each season in turn",
};

/** Each trigger as a select offers it. */
export const TRIGGER_CHOICES = Object.fromEntries(TRIGGERS.map((one) => [one, `${TRIGGER_WORDS[one]} · ${one}`]));

/** What a form can do, by the name every page gives it, the likeliest first. */
export const ACTIONS = { tag_add: "Add tag", tag_remove: "Remove tag", cleanup_mark: "Mark for cleanup", webhook_send: "Send webhook" };
export type ActionName = keyof typeof ACTIONS;

export const ACTION_NAMES = Object.keys(ACTIONS) as ActionName[];

/** An action that is done or not, with no values of its own. */
export const isSwitch = (action: ActionName): action is "cleanup_mark" | "webhook_send" => action === "cleanup_mark" || action === "webhook_send";

/** Whether `actions` say what `action` is to do. */
export const doesAction = (actions: Actions, action: ActionName): boolean =>
  isSwitch(action) ? actions[action] === true : [...(actions[action] ?? []), ...(action === "tag_add" ? (actions.tag_add_facts ?? []) : [])].length > 0;

/** The Tags that are both added and removed, which no save takes. */
export const addedAndRemoved = ({ tag_add = [], tag_remove = [] }: Actions) => tag_remove.filter((tag) => tag_add.includes(tag));

/** Whether a trigger is of one thing held, as `Trigger::is_enumerated`. */
const isEnumerated = (trigger: Trigger) => trigger === "title.enumerated" || trigger === "season.enumerated";

/** As `Trigger::knows`. */
function knows(trigger: Trigger, fact: string): boolean {
  if (trigger === "title.requested") return ["kind", "year", "tag", "list"].includes(fact);
  if (fact === "ongoing") return trigger === "season.enumerated";
  if (fact === "new_episodes") return trigger === "title.enumerated";
  return isEnumerated(trigger) || factInfo(fact)?.holds !== "held";
}

/** The facts a form can test at every one of `triggers`. */
export const factsAt = (triggers: Trigger[]): string[] => FACTS.flatMap(({ fact }) => (triggers.every((one) => knows(one, fact)) ? [fact] : []));

/** Why `triggers` cannot carry `action`. */
export const barredAt = (triggers: Trigger[], action: ActionName): string | undefined =>
  action === "cleanup_mark" && !triggers.every(isEnumerated) ? `only at ${TRIGGER_WORDS["title.enumerated"]} or ${TRIGGER_WORDS["season.enumerated"]}` : undefined;

/** Whether an Automation does something its triggers cannot carry. */
export const isBarred = ({ actions = {}, triggers }: Pick<Automation, "actions" | "triggers">): boolean => ACTION_NAMES.some((action) => doesAction(actions, action) && barredAt(triggers, action));

/** An Automation as its file holds it. The server leaves a refused value out, so each one a page reads gets a blank. */
export function filledAutomation(item: object): Automation {
  const { name, triggers, match, conditions, actions, description, webhook, code, ...rest } = item as { [key in keyof Automation]?: Automation[key] | null };
  return {
    ...(rest as Pick<Automation, "enabled" | "priority">),
    name: name ?? "",
    triggers: triggers ?? [],
    ...(match && { match }),
    ...(conditions && filledRule({ conditions })),
    ...(actions && { actions }),
    ...(description != null && { description }),
    ...(webhook && { webhook: { ...(webhook.headers && { headers: webhook.headers }), url: webhook.url ?? "" } }),
    ...(code != null && { code }),
  };
}

// ---- The order

export const inRunOrder = (all: AutomationOf[]): AutomationOf[] =>
  [...all].sort((a, b) => (a.automation.priority ?? 0) - (b.automation.priority ?? 0) || (a.id < b.id ? -1 : 1));

/** Every Automation after a move of `id` one place; undefined where it cannot move. */
export function movedAutomations(all: AutomationOf[], id: string, by: -1 | 1): AutomationOf[] | undefined {
  const changed = renumbered(inRunOrder(all).map((one) => ({ id: one.id, priority: one.automation.priority })), id, by);
  if (changed.size === 0) return undefined;
  return all.map((one) => ({ id: one.id, automation: { ...one.automation, priority: changed.get(one.id) ?? one.automation.priority } }));
}

/** The save that makes the order `was` the order `now`. */
export const orderSave = (now: AutomationOf[], was: AutomationOf[]): SettingsSaveInput => ({
  config: now.flatMap(({ id, automation }) => {
    const before = was.find((one) => one.id === id)?.automation;
    return before?.priority === automation.priority ? [] : [{ kind: AUTOMATION, id, item: automation, was: before }];
  }),
});

/** A new one's priority: after every other. */
export const nextPriority = (all: AutomationOf[]) => 1 + Math.max(0, ...all.map(({ automation }) => automation.priority ?? 0));

// ---- The form

export const blankAutomation = (priority: number): Automation => ({ name: "", enabled: true, priority, triggers: ["title.identified", "title.metadata_refreshed"], conditions: [{ fact: "", test: "is", values: [] }] });

/** With another When. A condition on a fact not known then says so and asks for one again: without it, the rest would hold for more Titles. */
export function withTriggers(automation: Automation, triggers: Trigger[]): Automation {
  const next = { ...automation, triggers: TRIGGERS.filter((one) => triggers.includes(one)) };
  return next.code === undefined ? fitted(next) : next;
}

/** `automation` with conditions its triggers take. Beside edited code they stay as they were, so Reset fits them to a When changed since. */
export function fitted(automation: Automation): Automation {
  const { conditions, triggers } = automation;
  if (!conditions) return automation;
  const fit = (one: Condition): Condition => {
    const unknowing = one.fact === "" ? undefined : triggers.find((trigger) => !knows(trigger, one.fact));
    return unknowing ? { fact: "", test: "is", values: [], cleared: `${factInfo(one.fact)?.word ?? one.fact} cleared: not known at ${TRIGGER_WORDS[unknowing]}` } : one;
  };
  return { ...automation, conditions: conditions.map(fit) };
}

/** What the code is made from, as it is sent: nothing empty is written. */
export function trimmedForm({ match, conditions, actions = {} }: Automation): Pick<Automation, "match" | "conditions" | "actions"> {
  const { tag_add = [], tag_add_facts = [], tag_remove = [], cleanup_mark, webhook_send } = actions;
  const held: Actions = {
    ...(tag_add.length > 0 && { tag_add }),
    ...(tag_add_facts.length > 0 && { tag_add_facts }),
    ...(tag_remove.length > 0 && { tag_remove }),
    ...(cleanup_mark && { cleanup_mark }),
    ...(webhook_send && { webhook_send }),
  };
  return { ...trimmed({ match, conditions }), ...(!doesNothing(held) && { actions: held }) };
}

export const doesNothing = (actions: Actions): boolean => !ACTION_NAMES.some((action) => doesAction(actions, action));

/** Whether an Automation has a form: code alone has none. */
export const hasForm = ({ code, conditions = [], actions = {} }: Automation): boolean => code === undefined || conditions.length > 0 || !doesNothing(actions);

/** What a form needs before it is saved. */
export const isWholeForm = ({ conditions, actions = {} }: Pick<Automation, "conditions" | "actions">): boolean => conditionsWhole({ conditions }) && addedAndRemoved(actions).length === 0 && !doesNothing(actions);

// ---- The webhook

/** Whether its webhook has a place on the page: in a form it is one of the action's, and code can always send it. */
export const showsWebhook = ({ actions, webhook }: Automation, state: CodeState): boolean =>
  state === "edited" || state === "own" || actions?.webhook_send === true || (state === "unedited" && webhook !== undefined);

/** With what it does changed. A webhook goes with its action. */
export function withActions(automation: Automation, change: Actions): Automation {
  const { webhook, ...rest } = automation;
  const kept = webhook && !("webhook_send" in change && !change.webhook_send) ? { webhook } : {};
  return { ...rest, ...kept, actions: { ...automation.actions, ...change } };
}

/** Whether its webhook needs a URL. In code none is asked for: a `webhook_send()` without one is refused by the server. */
export const needsUrl = ({ actions, code }: Automation, rows: HeaderRow[]): boolean => (code === undefined && actions?.webhook_send === true) || rows.length > 0;

/** A header as its row edits it. `secret`: what its stored value is kept as; `typed`: a new value. */
export type HeaderRow = { name: string; secret?: string; typed: string };

export const headerRows = (webhook: Webhook | undefined): HeaderRow[] => Object.entries(webhook?.headers ?? {}).map(([name, secret]) => ({ name, ...(secret && { secret }), typed: "" }));

/** `TAKEN` in `crates/bowerbird-automations/src/webhook.rs` is the same. */
const HEADERS_TAKEN = ["connection", "content-length", "content-type", "expect", "host", "te", "transfer-encoding", "upgrade", "x-bb-sig"];

/** The header that carries the signature, as the docs write it. */
export const SIGNATURE_HEADER = "X-BB-Sig";

/** Why no header can have the name of row `at`. Names compare without case. */
export function headerRefusal(rows: HeaderRow[], at: number): string | undefined {
  const { name } = rows[at];
  if (name === "") return REQUIRED;
  if (!/^[a-z0-9_-]{1,64}$/i.test(name)) return "Letters, digits, - and _";
  if (HEADERS_TAKEN.includes(name.toLowerCase())) return "Bowerbird sets this header";
  return rows.some((one, index) => index < at && one.name.toLowerCase() === name.toLowerCase()) ? "Already above" : undefined;
}

/** Whether each header can be sent. */
export const areWholeHeaders = (rows: HeaderRow[]): boolean => rows.every(({ secret, typed }, at) => headerRefusal(rows, at) === undefined && (secret !== undefined || typed !== ""));

/** `automation` with the headers of `rows`, and the values to store, by Secret. A webhook with neither a URL nor a header is none. */
export function withHeaders(automation: Automation, rows: HeaderRow[], id: string): { automation: Automation; secrets: Record<string, string> } {
  const { webhook } = automation;
  if (!webhook) return { automation, secrets: {} };
  if (webhook.url === "" && rows.length === 0) {
    const { webhook: _, ...rest } = automation;
    return { automation: rest, secrets: {} };
  }
  const kept = rows.map(({ name, secret = `${AUTOMATION}.${id}.webhook.headers.${name.toLowerCase()}`, typed }) => ({ name, secret, typed }));
  const headers = Object.fromEntries(kept.map(({ name, secret }) => [name, secret]));
  return {
    automation: { ...automation, webhook: { url: webhook.url, ...(rows.length > 0 && { headers }) } },
    secrets: Object.fromEntries(kept.flatMap(({ secret, typed }) => (typed === "" ? [] : [[secret, typed]]))),
  };
}

// ---- The code

export type View = "form" | "code";

/** `unedited`: what the form makes. `edited`: it differs from that. `own`: there is no form. */
export type CodeState = "form" | "unedited" | "edited" | "own";

export function codeState(automation: Automation, view: View): CodeState {
  if (!hasForm(automation)) return "own";
  if (automation.code !== undefined) return "edited";
  return view === "form" ? "form" : "unedited";
}

/** Where an Automation opens, and how a list shows it. */
export const opensIn = ({ code }: Automation): View => (code === undefined ? "form" : "code");

/** With `text` typed: code is held only while it differs from what the form makes. */
export function withCode(automation: Automation, text: string, generated: string | undefined): Automation {
  const { code: _, ...form } = automation;
  return hasForm(automation) && text === generated ? form : { ...form, code: text };
}

export const resetCode = ({ code: _, ...automation }: Automation): Automation => fitted(automation);

// ---- A save

/** What is saved. */
export function toSave(automation: Automation): Automation {
  const { name, enabled = true, priority = 0, triggers, description = "", webhook, code } = automation;
  return {
    name: name.trim(),
    enabled,
    priority,
    triggers,
    ...trimmedForm(automation),
    ...(description.trim() && { description: description.trim() }),
    ...(webhook && { webhook: { ...webhook, url: webhook.url.trim() } }),
    ...(code !== undefined && { code }),
  };
}

// ---- As a file

const emptied = ({ url, headers }: Webhook): Webhook => ({ url, ...(headers && { headers: Object.fromEntries(Object.keys(headers).map((name) => [name, ""])) }) });

/** An Automation's file, for Export: its order is this install's own, and so are its header values, each left empty. */
export function automationFile(automation: Automation): string {
  const { priority: _, webhook, ...kept } = toSave(automation);
  return `${JSON.stringify({ ...kept, ...(webhook && { webhook: emptied(webhook) }) }, null, 2)}\n`;
}

const isObject = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
const isWords = (value: unknown) => value === undefined || (Array.isArray(value) && value.every((one) => typeof one === "string"));
const isTriggers = (triggers: unknown): triggers is Trigger[] => Array.isArray(triggers) && triggers.length > 0 && triggers.every((one) => TRIGGERS.includes(one));
const isWebhook = (webhook: unknown): webhook is Webhook => isObject(webhook) && typeof webhook.url === "string" && (webhook.headers === undefined || isObject(webhook.headers));
const isConditions = (conditions: unknown): boolean => conditions === undefined || (Array.isArray(conditions) && conditions.every((one) => isObject(one) && isWords(one.values)));
const isActions = (actions: unknown): boolean => isObject(actions) && [actions.tag_add, actions.tag_add_facts, actions.tag_remove].every(isWords);

/** The Automation in an exported file; undefined when it is none. What it may say, the server judges. */
export function importedFrom(text: string): Automation | undefined {
  let read: unknown;
  try {
    read = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (!isObject(read)) return undefined;
  const { name, enabled = true, triggers, match, conditions, actions, description, webhook, code } = read;
  const isText = (value: unknown) => value === undefined || typeof value === "string";
  const sound = typeof name === "string" && typeof enabled === "boolean" && isTriggers(triggers) && isText(description) && isText(code) && (webhook === undefined || isWebhook(webhook)) && isConditions(conditions) && (actions === undefined ? code !== undefined : isActions(actions));
  return sound ? filledAutomation({ name, enabled, triggers, match, conditions, actions, description, webhook: webhook && emptied(webhook as Webhook), code }) : undefined;
}

export type ChangedParts = Record<"name" | "enabled" | "triggers" | "conditions" | "actions" | "description" | "url" | "headers" | "code", boolean>;

/** `rows`: the headers of `now` where they were edited. */
export function changedParts(now: Automation, from: Automation, rows?: HeaderRow[]): ChangedParts {
  const [a, b] = [trimmedForm(now), trimmedForm(from)];
  return {
    name: now.name !== from.name,
    enabled: (now.enabled ?? true) !== (from.enabled ?? true),
    triggers: !same(now.triggers, from.triggers),
    conditions: !same([a.match, a.conditions], [b.match, b.conditions]),
    actions: !same(a.actions, b.actions),
    description: (now.description ?? "") !== (from.description ?? ""),
    url: (now.webhook?.url ?? "") !== (from.webhook?.url ?? ""),
    headers: !same(rows ?? headerRows(now.webhook), headerRows(from.webhook)),
    code: now.code !== from.code,
  };
}

export const countChanged = (changed: ChangedParts) => Object.values(changed).filter(Boolean).length;

// ---- A test

/** What the actions of one event come to. */
export const outcomeOf = (actions: Action[]) => ({
  tag_add: actions.flatMap((one) => (one.action === "tag_add" ? [one.tag] : [])),
  tag_remove: actions.flatMap((one) => (one.action === "tag_remove" ? [one.tag] : [])),
  too_long: actions.flatMap((one) => (one.action === "tag_too_long" ? [one.tag] : [])),
  cleanup_mark: actions.some((one) => one.action === "cleanup_mark"),
  webhook: actions.flatMap((one): WebhookRequest[] => (one.action === "webhook_send" ? [one.request] : [])).at(0),
});

type Failure = Pick<ScriptError, "line" | "column" | "message">;

/** "7:24 no field nme". */
export const errorLine = ({ line, column, message }: Failure) => (line == null ? message : joinedText([column == null ? `${line}` : `${line}:${column}`, message], " "));

/** What each line of the code is marked with. */
export function errorMarks(errors: (Failure | null | undefined)[]): Map<number, FreeText[]> {
  const marks = new Map<number, FreeText[]>();
  for (const error of errors) {
    if (error?.line == null) continue;
    const said = marks.get(error.line) ?? [];
    if (!said.includes(errorLine(error))) marks.set(error.line, [...said, errorLine(error)]);
  }
  return marks;
}
