// Automations as their pages edit, order and test them.
// node --test runs this file, and node needs the extension on a runtime import.
import { same } from "./draft.ts";
import { addedAndRemoved, conditionsWhole, factInfo, FACTS, filledRule, renumbered, trimmed, type Rule } from "./conditions.ts";
import { REQUIRED } from "./words.ts";
import type { Action, ScriptError, Trigger, WebhookRequest } from "./types";

export const AUTOMATION = "automation";

export const AUTOMATIONS_PATH = "/settings/automations";
/** The add page's id. */
export const NEW = "new";
export const automationPage = (id: string) => `${AUTOMATIONS_PATH}/${encodeURIComponent(id)}`;

export type AutomationForm = Rule & { cleanup_mark?: boolean; webhook?: boolean };
/** `headers`: the Secret each value is kept as, by the header's name. */
export type Webhook = { url: string; headers?: Record<string, string> };
export type Automation = { name: string; enabled?: boolean; priority?: number; triggers: Trigger[]; form?: AutomationForm; description?: string; webhook?: Webhook; code?: string };
/** An Automation with its id. */
export type AutomationOf = { id: string; automation: Automation };

/** In the order a Title meets them. */
export const TRIGGERS: Trigger[] = ["title.requested", "title.identified", "title.metadata_refreshed", "title.matched", "title.download_started", "title.download_stalled", "title.placed", "title.enumerated", "season.enumerated"];

/** A trigger in words. Its name stands beside them wherever they are shown. */
export const TRIGGER_WORDS: Record<Trigger, string> = {
  "title.requested": "New Want added",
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
export const ACTIONS = { add: "Add Tag", remove: "Remove Tag", add_facts: "Add fact", cleanup_mark: "Mark for cleanup", webhook: "Send webhook" };
export type ActionName = keyof typeof ACTIONS;

export const ACTION_NAMES = Object.keys(ACTIONS) as ActionName[];

/** An action that is done or not, with no values of its own. */
export const isSwitch = (action: ActionName): action is "cleanup_mark" | "webhook" => action === "cleanup_mark" || action === "webhook";

/** What `action` of `form` is with nothing in it. */
export const isEmpty = (form: Pick<AutomationForm, ActionName>, action: ActionName): boolean => (isSwitch(action) ? !form[action] : (form[action] ?? []).length === 0);

/** Whether a trigger is of one thing held, as `Trigger::is_enumerated`. */
const isEnumerated = (trigger: Trigger) => trigger === "title.enumerated" || trigger === "season.enumerated";

/** As `Trigger::knows`. */
function knows(trigger: Trigger, fact: string): boolean {
  if (trigger === "title.requested") return ["kind", "year", "tag", "list"].includes(fact);
  if (fact === "finished_airing") return trigger === "season.enumerated";
  if (fact === "new_episodes") return trigger === "title.enumerated";
  return isEnumerated(trigger) || factInfo(fact)?.holds !== "held";
}

/** The facts a form can test at every one of `triggers`. */
export const factsAt = (triggers: Trigger[]): string[] => FACTS.flatMap(({ fact }) => (triggers.every((one) => knows(one, fact)) ? [fact] : []));

/** What a form can do at every one of `triggers`. */
export const actionsAt = (triggers: Trigger[]): ActionName[] => ACTION_NAMES.filter((action) => action !== "cleanup_mark" || triggers.every(isEnumerated));

/** An Automation as its file holds it. The server leaves a refused value out, so each one a page reads gets a blank. */
export function filledAutomation(item: object): Automation {
  const { name, triggers, form, description, webhook, code, ...rest } = item as { [key in keyof Automation]?: Automation[key] | null };
  return {
    ...(rest as Pick<Automation, "enabled" | "priority">),
    name: name ?? "",
    triggers: triggers ?? [],
    ...(form && { form: filledRule(form) }),
    ...(description != null && { description }),
    ...(webhook && { webhook: { ...(webhook.headers && { headers: webhook.headers }), url: webhook.url ?? "" } }),
    ...(code != null && { code }),
  };
}

// ---- The order

export const inRunOrder = (all: AutomationOf[]): AutomationOf[] =>
  [...all].sort((a, b) => (a.automation.priority ?? 0) - (b.automation.priority ?? 0) || (a.id < b.id ? -1 : 1));

/** The Automations a move of `id` one place changes, each with its new priority; none where it cannot move. */
export function movedAutomations(all: AutomationOf[], id: string, by: -1 | 1): AutomationOf[] {
  const changed = renumbered(inRunOrder(all).map((one) => ({ id: one.id, priority: one.automation.priority })), id, by);
  return all.flatMap((one) => {
    const priority = changed.get(one.id);
    return priority === undefined ? [] : [{ id: one.id, automation: { ...one.automation, priority } }];
  });
}

/** A new one's priority: after every other. */
export const nextPriority = (all: AutomationOf[]) => 1 + Math.max(0, ...all.map(({ automation }) => automation.priority ?? 0));

// ---- The form

export const blankAutomation = (priority: number): Automation => ({ name: "", enabled: true, priority, triggers: ["title.identified", "title.metadata_refreshed"], form: { conditions: [{ fact: "", test: "is", values: [] }] } });

/** With another When. A condition on a fact not known then asks for one again: without it, the rest would hold for more Titles. */
export function withTriggers(automation: Automation, triggers: Trigger[]): Automation {
  const { form, code } = automation;
  const inOrder = TRIGGERS.filter((one) => triggers.includes(one));
  return { ...automation, triggers: inOrder, ...(form && { form: code === undefined ? fittedForm(form, inOrder) : form }) };
}

/** `form` as `triggers` take it. Beside edited code a form stays as it was, so Reset fits it to a When changed since. */
export function fittedForm(form: AutomationForm, triggers: Trigger[]): AutomationForm {
  const known = factsAt(triggers);
  const { cleanup_mark, ...rest } = form;
  const fitted: AutomationForm = cleanup_mark && !actionsAt(triggers).includes("cleanup_mark") ? rest : form;
  if (!form.conditions) return fitted;
  return { ...fitted, conditions: form.conditions.map((one) => (known.includes(one.fact) ? one : { fact: "", test: "is", values: [] })) };
}

/** `form` as it is sent: nothing empty is written. */
export const trimmedForm = (form: AutomationForm): AutomationForm => ({ ...trimmed(form), ...(form.cleanup_mark && { cleanup_mark: true }), ...(form.webhook && { webhook: true }) });

/** Whether the server can make code of `form`. */
export const makesCode = (form: AutomationForm | undefined): form is AutomationForm => form !== undefined && conditionsWhole(form);

/** What a form needs before it is saved. */
export const isWholeForm = (form: AutomationForm | undefined): boolean =>
  makesCode(form) && addedAndRemoved(form).length === 0 && ACTION_NAMES.some((action) => !isEmpty(form, action));

// ---- The webhook

/** Whether its webhook has a place on the page: in a form it is one of the action's, and code can always send it. */
export const showsWebhook = ({ form, webhook }: Automation, state: CodeState): boolean =>
  state === "edited" || state === "own" || form?.webhook === true || (state === "unedited" && webhook !== undefined);

/** With what a form does changed. A webhook goes with its action. */
export function withActions(automation: Automation, change: Pick<AutomationForm, ActionName>): Automation {
  const { webhook, ...rest } = automation;
  const kept = webhook && !("webhook" in change && !change.webhook) ? { webhook } : {};
  return { ...rest, ...kept, form: { ...automation.form, ...change } };
}

/** Whether its webhook needs a URL. In code none is asked for: a `webhook_send()` without one is refused by the server. */
export const needsUrl = ({ form, code }: Automation, rows: HeaderRow[]): boolean => (code === undefined && form?.webhook === true) || rows.length > 0;

/** A header as its row edits it. `secret`: what its stored value is kept as; `typed`: a new value. */
export type HeaderRow = { name: string; secret?: string; typed: string };

export const headerRows = (webhook: Webhook | undefined): HeaderRow[] => Object.entries(webhook?.headers ?? {}).map(([name, secret]) => ({ name, ...(secret && { secret }), typed: "" }));

/** `TAKEN` in `crates/bowerbird-automations/src/webhook.rs` is the same. */
const HEADERS_TAKEN = ["connection", "content-length", "content-type", "expect", "host", "te", "transfer-encoding", "upgrade", "x-bb-sig"];

/** The header that carries the signature, as the docs write it. */
export const SIGNATURE_HEADER = "X-BB-Sig";

/** Why no header can have the name of row `at`. */
export function headerRefusal(rows: HeaderRow[], at: number): string | undefined {
  const { name } = rows[at];
  if (name === "") return REQUIRED;
  if (!/^[a-z0-9_-]{1,64}$/.test(name)) return "Letters, digits, - and _";
  if (HEADERS_TAKEN.includes(name.toLowerCase())) return "Bowerbird sets this header";
  return rows.some((one, index) => index < at && one.name === name) ? "Already above" : undefined;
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
  const kept = rows.map(({ name, secret = `${AUTOMATION}.${id}.webhook.headers.${name}`, typed }) => ({ name, secret, typed }));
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

export function codeState({ form, code }: Automation, view: View): CodeState {
  if (!form) return "own";
  if (code !== undefined) return "edited";
  return view === "form" ? "form" : "unedited";
}

/** Where an Automation opens, and how a list shows it. */
export const opensIn = ({ form, code }: Automation): View => (form && code === undefined ? "form" : "code");

/** With `text` typed: code is held only while it differs from what the form makes. */
export function withCode({ code: _, ...automation }: Automation, text: string, generated: string | undefined): Automation {
  return automation.form && text === generated ? automation : { ...automation, code: text };
}

export const resetCode = ({ code: _, form, ...automation }: Automation): Automation => ({ ...automation, ...(form && { form: fittedForm(form, automation.triggers) }) });

/** The server refuses a longer one. */
const DESCRIPTION_CHARS = 200;

/** Why the server refuses `description`. */
export const descriptionRefusal = (description: string): string | undefined => ([...description.trim()].length > DESCRIPTION_CHARS ? `one line of at most ${DESCRIPTION_CHARS} characters` : undefined);

// ---- A save

/** What is saved. */
export function toSave(automation: Automation): Automation {
  const { name, enabled = true, priority = 0, triggers, form, description = "", webhook, code } = automation;
  return {
    name: name.trim(),
    enabled,
    priority,
    triggers,
    ...(form && { form: trimmedForm(form) }),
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
const isForm = (form: unknown): boolean =>
  isObject(form) && [form.add, form.add_facts, form.remove].every(isWords) && (form.conditions === undefined || (Array.isArray(form.conditions) && form.conditions.every((one) => isObject(one) && isWords(one.values))));

/** The Automation in an exported file; undefined when it is none. What it may say, the server judges. */
export function importedFrom(text: string): Automation | undefined {
  let read: unknown;
  try {
    read = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (!isObject(read)) return undefined;
  const { name, enabled = true, triggers, form, description, webhook, code } = read;
  const isText = (value: unknown) => value === undefined || typeof value === "string";
  const sound = typeof name === "string" && typeof enabled === "boolean" && isTriggers(triggers) && isText(description) && isText(code) && (webhook === undefined || isWebhook(webhook)) && (form === undefined ? code !== undefined : isForm(form));
  return sound ? filledAutomation({ name, enabled, triggers, form, description, webhook: webhook && emptied(webhook as Webhook), code }) : undefined;
}

export type ChangedParts = Record<"name" | "enabled" | "triggers" | "conditions" | "actions" | "description" | "url" | "headers" | "code", boolean>;

/** `rows`: the headers of `now` where they were edited. */
export function changedParts(now: Automation, from: Automation, rows?: HeaderRow[]): ChangedParts {
  const [a, b] = [trimmedForm(now.form ?? {}), trimmedForm(from.form ?? {})];
  return {
    name: now.name !== from.name,
    enabled: (now.enabled ?? true) !== (from.enabled ?? true),
    triggers: !same(now.triggers, from.triggers),
    conditions: !same([a.match, a.conditions], [b.match, b.conditions]),
    actions: !same([a.add, a.add_facts, a.remove, a.cleanup_mark, a.webhook], [b.add, b.add_facts, b.remove, b.cleanup_mark, b.webhook]),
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
  add: actions.flatMap((one) => (one.action === "tag_add" ? [one.tag] : [])),
  remove: actions.flatMap((one) => (one.action === "tag_remove" ? [one.tag] : [])),
  cleanup_mark: actions.some((one) => one.action === "cleanup_mark"),
  webhook: actions.flatMap((one): WebhookRequest[] => (one.action === "webhook_send" ? [one.request] : [])).at(0),
});

type Failure = Pick<ScriptError, "line" | "column" | "message">;

/** "7:24 Function not found". */
export const errorLine = ({ line, column, message }: Failure) => (line == null ? message : `${column == null ? line : `${line}:${column}`} ${message}`);

/** What each line of the code is marked with. */
export function errorMarks(errors: (Failure | null | undefined)[]): Map<number, string[]> {
  const marks = new Map<number, string[]>();
  for (const error of errors) {
    if (error?.line == null) continue;
    const said = marks.get(error.line) ?? [];
    if (!said.includes(errorLine(error))) marks.set(error.line, [...said, errorLine(error)]);
  }
  return marks;
}

// ---- A refused save

export const UNFINISHED = "Not saved: finish the form";

/** Each part of the page by the field its error is at, the first that fits. */
const PARTS: [string, string][] = [
  ["name", "Name"],
  ["triggers", "When"],
  ["description", "Description"],
  ["code", "Code"],
  ["form.conditions", "If"],
  ["form", "Then"],
  ["webhook.url", "URL"],
  ["webhook.headers", "Headers"],
];

/** Which parts of the page a save was refused for; an error of no part says itself. */
export function refusedWords(fields: string[]): string {
  const parts = PARTS.filter(([at]) => fields.some((field) => partAt(field) === at)).map(([, word]) => word);
  return parts.length === 0 ? "Not saved" : `Not saved: check ${new Intl.ListFormat("en").format(parts)}`;
}

const partAt = (field: string) => PARTS.find(([at]) => field === at || field.startsWith(`${at}.`))?.[0];
