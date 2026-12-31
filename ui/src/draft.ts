// A page's unsaved edits, as values, and the one settings_save (and a schedule_set per edited
// Schedule) that sends them. Each input turns what a person types or picks into the value it
// drafts.
// node --test runs this file, and node needs the extension on a runtime import.
import { at, withAt } from "./tree.ts";
import type { Field, GivenSecret, SettingsSaveInput } from "./types";

function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((key) => [key, canonical((value as Record<string, unknown>)[key])]),
    );
  }
  return value;
}

/** Equal as values: key order and a missing key against null do not count. */
export const same = (a: unknown, b: unknown) => JSON.stringify(canonical(a ?? null)) === JSON.stringify(canonical(b ?? null));

export const lastKey = (key: string) => key.slice(key.lastIndexOf(".") + 1);

/** A new value for `field`: its default, else each key's default, else empty. */
export function defaults(field: Field): unknown {
  if (field.default !== null && field.default !== undefined) return field.default;
  switch (field.shape) {
    case "group": {
      const out: Record<string, unknown> = {};
      for (const child of field.fields) {
        const value = defaults(child);
        if (value !== null || child.required) out[lastKey(child.key)] = value;
      }
      return out;
    }
    case "text":
      return field.nullable ? null : "";
    case "span":
      return field.nullable ? null : "0s";
    case "size":
      return field.nullable ? null : "0B";
    case "rate":
      return field.nullable ? null : "0B/h";
    case "size_per":
      return field.nullable ? null : "0B/d";
    case "percent":
      return field.nullable ? null : "0%";
    case "frequency":
      return field.nullable ? null : "0/m";
    case "integer":
    case "number":
      return field.nullable ? null : Math.max(field.minimum ?? 0, 0);
    case "switch":
      return field.nullable ? null : false;
    case "choice":
      return field.nullable ? null : (field.choices[0] ?? "");
    case "secret":
      return null;
    case "list":
      return [];
    case "map":
      return {};
    default:
      return null;
  }
}

/** `value` as `field` reads it: a key left out is its default, and a Switch with none is off. A null stays: it is unset. */
function filled(field: Field, value: unknown): unknown {
  const held = value === undefined ? (field.default ?? null) : value;
  if (field.shape === "switch") return held ?? false;
  if (field.shape === "list" || field.shape === "map") return held ?? defaults(field);
  // Unset, a group that takes null is not its keys' defaults.
  if (field.shape !== "group" || (held === null && field.nullable)) return held;
  return { ...(held as object | null), ...Object.fromEntries(field.fields.map((child) => [lastKey(child.key), filled(child, at(held, lastKey(child.key)))])) };
}

const fieldAt = (fields: Field[], key: string): Field | undefined => {
  const field = fields.find((one) => one.key === key || key.startsWith(`${one.key}.`));
  return field && field.key !== key ? fieldAt(field.fields, key) : field;
};

/**
 * `item` with `value` under `key`. A key, or its group, that `original` leaves out is left out again once it reads the
 * same: a Switch turned on and off is no change.
 */
export function withEdit(fields: Field[], item: unknown, original: unknown, key: string, value: unknown): unknown {
  const next = withAt(item, key, value);
  // A new item has nothing to go back to.
  if (original == null) return next;
  const parts = key.split(".");
  const out = parts.map((_, i) => parts.slice(0, i + 1).join(".")).find((one) => at(original, one) === undefined);
  const field = out === undefined ? undefined : fieldAt(fields, out);
  return out !== undefined && field && same(filled(field, at(next, out)), filled(field, undefined)) ? withAt(next, out, undefined) : next;
}

/** What a typed-in field drafts from `text`: a number stays text when it is none, so the save refuses it by its words. */
export function fromText(field: Field, text: string): unknown {
  switch (field.shape) {
    case "integer":
    case "number": {
      const raw = text.trim();
      if (raw === "") return null;
      const number = Number(raw);
      return Number.isFinite(number) ? number : raw;
    }
    case "span":
    case "size":
    case "rate":
    case "size_per":
    case "percent":
    case "frequency":
      return text.trim() === "" && field.nullable ? null : text.trim();
    default:
      return text === "" && field.nullable ? null : text;
  }
}

/** A choice's option: the empty one is unset. */
export const chosen = (option: string): string | null => (option === "" ? null : option);

/** A list with row `index` replaced, removed, or a new row of `item` added last. */
export const rowSet = (rows: unknown[], index: number, next: unknown) => rows.map((old, i) => (i === index ? next : old));
export const rowRemoved = (rows: unknown[], index: number) => rows.filter((_, i) => i !== index);
export const rowAdded = (rows: unknown[], item: Field) => [...rows, defaults(item)];

/** `original`: the item as it was when its edits began, undefined for a new one. The save changes only what differs from it. */
export type ItemDraft = { kind: string; id: string; item: unknown; original?: unknown };

/** Settings by dotted key; a key's draft covers every key under it. Undefined resets it. */
export type SettingsDraft = Record<string, unknown>;

/** Whole Config items by `kind/id`; a null item deletes. */
export type ItemsDraft = Record<string, ItemDraft>;

/** `settings` with `key` at `value`; one back at `original` drops out, so it is no change. */
export function draftSetting(settings: SettingsDraft, key: string, value: unknown, original: unknown): SettingsDraft {
  const next = { ...settings };
  const above = Object.keys(next).find((k) => key.startsWith(`${k}.`));
  if (above) {
    next[above] = withAt(next[above], key.slice(above.length + 1), value);
    return next;
  }
  for (const k of Object.keys(next)) if (k.startsWith(`${key}.`)) delete next[k];
  if (value === undefined ? original === undefined : same(value, original)) delete next[key];
  else next[key] = value;
  return next;
}

/**
 * `read` as [`draftSetting`] drafts `key`: what each drafted key read when its edits began, which the save names, so one
 * saved elsewhere since is refused.
 */
export function draftRead(read: SettingsDraft, key: string, value: unknown, original: unknown): SettingsDraft {
  if (Object.keys(read).some((k) => key.startsWith(`${k}.`))) return read;
  const next = Object.fromEntries(Object.entries(read).filter(([k]) => !k.startsWith(`${key}.`)));
  if (value === undefined ? original === undefined : same(value, original)) delete next[key];
  else if (!(key in next)) next[key] = original ?? null;
  return next;
}

/**
 * `read` after a save of `sent`. A key sent and edited again meanwhile names nothing: the server may have written what
 * was sent its own way.
 */
export function readLeft(read: SettingsDraft, sent: SettingsDraft): SettingsDraft {
  return Object.fromEntries(Object.entries(read).filter(([key]) => !(key in sent)));
}

/** Keys one control writes together: the Relay switch sets both. */
const ONE_ROW: Record<string, string> = { "metadata.shows": "metadata.films" };

/** How many rows the settings' edits mark: keys one control writes are one, and so is a Secret with the setting that names it. `listed`: the rows of a setting that is a list of them. */
export function settingChanges(settings: SettingsDraft, secrets: Record<string, GivenSecret>, listed: Record<string, number> = {}): number {
  const rows = new Set(Object.keys(settings).map((key) => ONE_ROW[key] ?? key));
  const named = new Set(Object.values(settings));
  return [...rows].reduce((sum, key) => sum + (listed[key] ?? 1), 0) + Object.keys(secrets).filter((name) => !named.has(name)).length;
}

/**
 * `items` with one Config item drafted whole; one back at `original` drops out. One already drafted keeps the original
 * its edits began on: a newer one holds what somebody else saved since, which the draft would undo.
 */
export function draftItem(items: ItemsDraft, kind: string, id: string, item: unknown, saved: unknown): ItemsDraft {
  const next = { ...items };
  const name = `${kind}/${id}`;
  const original = items[name]?.original ?? saved;
  if (original !== undefined && same(item, original)) delete next[name];
  else next[name] = { kind, id, item, original };
  return next;
}

/** `items` with an edited one whose file is gone as a new one, for a save to put back. */
export function draftAnew(items: ItemsDraft, kind: string, id: string): ItemsDraft {
  const name = `${kind}/${id}`;
  return name in items ? { ...items, [name]: { ...items[name], original: undefined } } : items;
}

/** `items` once `sent` is saved: what was edited again meanwhile stays, now an edit of what was sent. */
export const itemsLeft = (items: ItemsDraft, sent: ItemsDraft): ItemsDraft =>
  Object.fromEntries(
    Object.entries(items)
      .filter(([name, edit]) => edit !== sent[name])
      .map(([name, edit]) => [name, name in sent ? { ...edit, original: sent[name].item ?? undefined } : edit]),
  );

/** How many rows an item's edit marks: one per top-level key that differs, one for an added or removed item. */
export function itemChanges({ item, original }: ItemDraft): number {
  const keyed = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === "object" && !Array.isArray(value);
  if (!keyed(item) || !keyed(original)) return 1;
  const keys = new Set([...Object.keys(item), ...Object.keys(original)]);
  return Math.max(1, [...keys].filter((key) => !same(item[key], original[key])).length);
}

/** A Schedule's row as edited: `when` as typed. */
export type ScheduleEdit = { enabled: boolean; when: string };

/** Schedule rows by id, each sent by its own schedule_set. */
export type SchedulesDraft = Record<string, ScheduleEdit>;

/** `schedules` with one row edited; one back at `original` drops out. */
export function draftSchedule(schedules: SchedulesDraft, id: string, edit: ScheduleEdit, original: ScheduleEdit): SchedulesDraft {
  const next = { ...schedules };
  if (edit.enabled === original.enabled && edit.when.trim() === original.when) delete next[id];
  else next[id] = edit;
  return next;
}

/** Those typed: only a Tracker's comes from Prowlarr. */
export const typedSecrets = (secrets: Record<string, GivenSecret>): Record<string, string> =>
  Object.fromEntries(Object.entries(secrets).flatMap(([name, given]) => (typeof given === "string" ? [[name, given]] : [])));

/** The one settings_save a Save sends. `read`: from [`draftRead`]. */
export function saveInput(settings: SettingsDraft, items: ItemsDraft, secrets: Record<string, GivenSecret>, read: SettingsDraft = {}): Required<Omit<SettingsSaveInput, "plan" | "search" | "test_client">> {
  return {
    values: Object.fromEntries(Object.entries(settings).filter(([, value]) => value !== undefined)),
    reset: Object.keys(settings).filter((key) => settings[key] === undefined),
    was: read,
    config: Object.values(items).map(({ kind, id, item, original }) => ({ kind, id, item, ...(original != null && { was: original }) })),
    secrets,
  };
}
