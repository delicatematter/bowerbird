// Inputs drawn from a Field (settings_get, config_schema), so no page names a key. A page's
// edits wait in one Draft until its Save sends them all in one settings_save.
import { createContext, useContext, useEffect, useId, useState, type KeyboardEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, announceChange, toOperationError, useLoad } from "./common";
import { ProfileSelect } from "./profile-select";
import { secretTyped, type SecretTyping } from "./secret-typed";
import { Switch } from "./switch";
import { setLeaveGuard } from "./router";
import { Help } from "./help";
import { at, withAt } from "./tree";
import type { Field, SaveFieldError, SecretListOutput, SettingsGetOutput, SettingsSaveOutput } from "./types";
import { choiceWords, groupWords, percentValue, rateBytes, sizeLabel, spanSeconds } from "./words";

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

const lastKey = (key: string) => key.slice(key.lastIndexOf(".") + 1);

/** Why a simple field refuses `value`, before any save: what it takes. */
function invalid(field: Field, value: unknown): string | undefined {
  if (value === undefined) return undefined;
  if (value === null) return field.nullable ? undefined : field.expects;
  const within = (n: number) => (field.minimum == null || n >= field.minimum) && (field.maximum == null || n <= field.maximum);
  const fits =
    field.shape === "integer"
      ? typeof value === "number" && Number.isInteger(value) && within(value)
      : field.shape === "number"
        ? typeof value === "number" && within(value)
        : field.shape === "choice"
          ? typeof value === "string" && field.choices.includes(value)
          : field.shape === "span"
            ? typeof value === "string" && spanSeconds(value) !== null
            : field.shape === "rate"
              ? typeof value === "string" && rateBytes(value) !== null
              : field.shape === "percent"
                ? typeof value === "string" && percentValue(value) !== null
                : true;
  return fits ? undefined : field.expects;
}

// ---- The Draft: every unsaved edit on a page.

type ItemDraft = { kind: string; id: string; item: unknown };

type Draft = {
  /** Settings by dotted key; a key's draft covers every key under it. Undefined resets it. */
  settings: Record<string, unknown>;
  /** Whole Config items by `kind/id`; null deletes. */
  items: Record<string, ItemDraft>;
  /** Secret values by name, sent once and never read back. */
  secrets: Record<string, string>;
  errors: SaveFieldError[];
  setSetting: (key: string, value: unknown, original: unknown) => void;
  setItem: (kind: string, id: string, item: unknown, original: unknown) => void;
  /** `undefined` drops it. */
  setSecret: (name: string, value: string | undefined) => void;
  /** A Secret a field stopped naming: removed after Save unless something still names it. */
  forgetSecret: (name: string) => void;
  changes: number;
  saving: boolean;
  /** A save that failed as a whole, not by field. */
  failed?: OperationError;
  save: () => void;
};

const DraftContext = createContext<Draft | null>(null);

export function useDraft(): Draft {
  const draft = useContext(DraftContext);
  if (!draft) throw new Error("useDraft outside DraftProvider");
  return draft;
}

const LEAVE = "Leave without saving?";

/** Until the new process answers `restarting: false`; a minute without one is a failed restart. */
export async function restarted(): Promise<void> {
  for (let tries = 0; tries < 60; tries++) {
    await new Promise((resolve) => setTimeout(resolve, 1000));
    const view = await call<SettingsGetOutput>("settings_get", {}).catch(() => undefined);
    if (view && !view.restarting) return;
  }
  throw new Error("Restart failed");
}

/**
 * Holds one page's edits, and its Save buttons at the top right and at the bottom. With `onSaved` it holds one form's
 * edits instead: the form draws its own Save (`DraftDialog`, `DraftPage`), and `onSaved` follows a save nothing refused.
 */
export function DraftProvider({ children, onSaved }: { children: ReactNode; onSaved?: () => void }) {
  const [settings, setSettings] = useState<Record<string, unknown>>({});
  const [items, setItems] = useState<Record<string, ItemDraft>>({});
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [forgotten, setForgotten] = useState<string[]>([]);
  const [errors, setErrors] = useState<SaveFieldError[]>([]);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  const [restarting, setRestarting] = useState(false);
  const [done, setDone] = useState(0);
  const changes = Object.keys(settings).length + Object.keys(items).length + Object.keys(secrets).length;

  useEffect(() => {
    if (changes === 0) return;
    const unload = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", unload);
    const before = setLeaveGuard(() => window.confirm(LEAVE));
    return () => {
      window.removeEventListener("beforeunload", unload);
      setLeaveGuard(before);
    };
  }, [changes]);

  // After the guard above is gone, so leaving a saved form does not ask.
  useEffect(() => {
    if (done > 0) onSaved?.();
  }, [done]);

  // An error is about the value it was given: a new one, or a reset, drops it.
  const near = (a: string, b: string) => a === b || a.startsWith(`${b}.`) || b.startsWith(`${a}.`);
  const setSetting = (key: string, value: unknown, original: unknown) => {
    setErrors((old) => old.filter((error) => error.kind != null || !near(error.field, key)));
    setSettings((draft) => {
      const next = { ...draft };
      const above = Object.keys(next).find((k) => key.startsWith(`${k}.`));
      if (above) {
        next[above] = withAt(next[above], key.slice(above.length + 1), value);
        return next;
      }
      for (const k of Object.keys(next)) if (k.startsWith(`${key}.`)) delete next[k];
      if (value === undefined ? original === undefined : same(value, original)) delete next[key];
      else next[key] = value;
      return next;
    });
  };

  const setItem = (kind: string, id: string, item: unknown, original: unknown) => {
    const before = items[`${kind}/${id}`]?.item ?? original;
    setErrors((old) =>
      old.filter((error) => error.kind !== kind || error.id !== id || (error.field !== "" && same(at(before, error.field), at(item, error.field)))),
    );
    setItems((draft) => {
      const next = { ...draft };
      const name = `${kind}/${id}`;
      if (original !== undefined && same(item, original)) delete next[name];
      else next[name] = { kind, id, item };
      return next;
    });
  };

  const setSecret = (name: string, value: string | undefined) => {
    setErrors((old) => old.filter((error) => error.kind != null || error.field !== name));
    setSecrets((draft) => {
      const next = { ...draft };
      if (value === undefined) delete next[name];
      else next[name] = value;
      return next;
    });
  };

  const forgetSecret = (name: string) => setForgotten((old) => (old.includes(name) ? old : [...old, name]));

  // After the save, and its restart: secret_remove reads what names a Secret from the saved settings.
  const removeUnused = (names: string[]) =>
    Promise.all(
      names.map((name) =>
        call("secret_remove", { name }).catch((error: unknown) => {
          // Still named, or never set: nothing to remove.
          const kind = toOperationError(error).kind;
          if (kind !== "conflict" && kind !== "not_found") throw error;
        }),
      ),
    );

  const save = () => {
    setSaving(true);
    setFailed(undefined);
    const config = Object.values(items).map(({ kind, id, item }) => ({ kind, id, item }));
    const values = Object.fromEntries(Object.entries(settings).filter(([, value]) => value !== undefined));
    const reset = Object.keys(settings).filter((key) => settings[key] === undefined);
    call<SettingsSaveOutput>("settings_save", { values, reset, config, secrets })
      .then((saved) => {
        setErrors(saved.errors);
        if (saved.errors.length > 0) return;
        setSettings({});
        setItems({});
        setSecrets({});
        setForgotten([]);
        setDone((n) => n + 1);
        announceChange();
        if (saved.restarting) setRestarting(true);
        const applied = saved.restarting ? restarted().finally(() => setRestarting(false)) : Promise.resolve();
        if (!saved.restarting && forgotten.length === 0) return;
        void applied
          .then(() => removeUnused(forgotten))
          .then(announceChange)
          .catch((error: unknown) => setFailed(toOperationError(error)));
      })
      .catch((error: unknown) => setFailed(toOperationError(error)))
      .finally(() => setSaving(false));
  };

  const bar = (where: string) =>
    restarting ? (
      <div className={`save-bar ${where}`}>
        <span className="pill">Restarting…</span>
      </div>
    ) : (
      changes > 0 && (
      <div className={`save-bar ${where}`}>
        <span className="changed-count">{changes} changed</span>
        <button type="button" className="primary" disabled={saving} onClick={save}>
          Save
        </button>
      </div>
      )
    );

  // Enter in a Field saves, as in a form; one in a form of its own, or an Add box, is not ours.
  const enter = (event: KeyboardEvent) => {
    const input = event.target;
    if (event.key !== "Enter" || event.defaultPrevented || event.nativeEvent.isComposing) return;
    if (!(input instanceof HTMLInputElement) || input.form || !input.closest(".field") || changes === 0 || saving || restarting) return;
    event.preventDefault();
    save();
  };

  return (
    <DraftContext.Provider
      value={{ settings, items, secrets, errors, setSetting, setItem, setSecret, forgetSecret, changes, saving, failed, save }}
    >
      {onSaved ? (
        children
      ) : (
        <div className="draft" onKeyDown={enter}>
          {bar("top")}
          {failed && <ErrorBox error={failed} />}
          {children}
          {errors.length > 0 && <p className="trouble">{errors.length} not saved</p>}
          {bar("bottom")}
        </div>
      )}
    </DraftContext.Provider>
  );
}

// ---- One editor per Field.

/** How an editor reads and writes values by a Field's key, and what it shows beside one. */
export type Access = {
  read: (key: string) => { value: unknown; original: unknown };
  /** `undefined` drops the key, so it follows its default. */
  write: (key: string, value: unknown) => void;
  /** Stored, even if equal to its default: a reset still has something to remove. */
  pinned?: (key: string) => boolean;
  errorOf: (key: string) => string | undefined;
  /** Origin: values beside the input. */
  note?: (field: Field) => ReactNode;
  /** Whether to draw a Field: a page draws only the keys it holds. */
  shows?: (field: Field) => boolean;
  /** What an unset group holds instead, such as a Rate limit from elsewhere. */
  inForce?: (field: Field) => ReactNode;
  disabled?: boolean;
  /** The ids a `media_path` Field picks from: the Library item's Media paths, as edited. */
  media_paths?: string[];
};

/** A Field and everything under it, labelled with its YAML key. `lockedAbove`: its group says locked, so it does not. */
export function FieldEditor({ field, access, label, lockedAbove }: { field: Field; access: Access; label?: string; lockedAbove?: boolean }) {
  const about = useId();
  if (access.shows && !access.shows(field)) return null;
  const name = label ?? lastKey(field.key);
  const described = field.description ? about : undefined;
  const read = access.read(field.key);
  // A key left out, or a choice set to null, holds its default: the input shows that, not unset.
  const fallback = (v: unknown) => ((v === undefined || (v === null && field.shape === "choice")) && field.default != null ? field.default : v);
  const value = fallback(read.value);
  const original = fallback(read.original);
  const lock = field.locked && !lockedAbove && <LockedPill why={field.locked} name={name} />;
  if (field.shape === "group") return <Group field={field} access={access} name={name} value={value} about={described} lock={lock} />;
  const changed = !same(value, original);
  const disabled = access.disabled || field.locked != null;
  const error = (changed ? invalid(field, value) : undefined) ?? access.errorOf(field.key);
  return (
    <div className={`field${changed ? " changed" : ""}${error ? " invalid" : ""}`} data-key={field.key}>
      <span className="field-key">
        <code>{name}</code>
        <HelpMark field={field} name={name} id={described} />
        {changed && <span className="visually-hidden"> changed</span>}
      </span>
      <div className="field-value">
        {/* A locked value reads whole: an input would clip it. Unset, its own pill is all. */}
        {lock && (value === null || value === undefined) ? null : field.locked && lockedText(field, value) !== undefined ? (
          <span className="locked-value">{lockedText(field, value)}</span>
        ) : (
          <Input
            field={field}
            value={value}
            disabled={disabled}
            label={field.key}
            describedBy={described}
            errorOf={access.errorOf}
            media_paths={access.media_paths}
            onChange={(v) => access.write(field.key, v)}
          />
        )}
        {simple(field) && !field.locked && (!field.required || field.default != null) && (
          <ResetButton field={field} value={value} disabled={disabled} pinned={!!access.pinned?.(field.key)} onReset={() => access.write(field.key, undefined)} />
        )}
        {lock}
        {access.note?.(field)}
        {error && <span className="field-error">{error}</span>}
      </div>
    </div>
  );
}

function LockedPill({ why, name }: { why: string; name: string }) {
  return (
    <>
      <span className="pill pill-off">locked</span>
      <Help text={why} about={`${name} locked`} />
    </>
  );
}

/** The key's description behind a question mark after its name: only its first paragraph, as later ones are for agents. */
export function HelpMark({ field, name, id }: { field: Field; name: string; id?: string }) {
  if (!field.description) return null;
  return <Help text={withCode(field.description.split("\n\n")[0])} about={name} id={id} />;
}

/** A doc comment's `code` spans as code. */
function withCode(text: string): ReactNode {
  return text.split("`").map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part));
}

const simple = (field: Field) => ["text", "integer", "number", "span", "rate", "percent", "choice", "switch", "profile", "media_path"].includes(field.shape);

/** An empty choice: an unset `filesystem` is the probe's, as the Add Media path form says. */
const unsetWord = (field: Field) => (field.key === "storage.filesystem" ? "Probe" : "unset");

/** A value as its input shows it, with the unit beside the input: "10 per minute", "on", "unset". */
function shownValue(field: Field, value: unknown): string {
  if (value === null || value === undefined) return unsetWord(field);
  if (field.shape === "switch") return value === true ? "on" : "off";
  if (field.shape === "choice" && typeof value === "string") return choiceWords(value);
  if (typeof value === "number") {
    const unit = unitOf(field.key);
    if (unit === "bytes") return sizeLabel(value);
    if (unit === "%") return `${value}%`;
    return unit ? `${value} ${unit}` : String(value);
  }
  return String(value);
}

/** A locked value as text, where it has one: a plain value, or a list of them. A switch stays a switch, disabled. */
function lockedText(field: Field, value: unknown): string | undefined {
  if (field.shape === "switch") return undefined;
  if (simple(field)) return shownValue(field, value);
  if (field.shape !== "list" || !field.item || !simple(field.item)) return undefined;
  const items = Array.isArray(value) ? value : [];
  const item = field.item;
  return items.length === 0 ? "none" : items.map((entry) => shownValue(item, entry)).join(", ");
}

function ResetButton(props: { field: Field; value: unknown; disabled: boolean; pinned: boolean; onReset: () => void }) {
  const fallback = props.field.default ?? null;
  const words = `Reset to: ${shownValue(props.field, fallback)}`;
  return (
    <button
      type="button"
      className="reset"
      title={words}
      aria-label={words}
      disabled={props.disabled || (same(props.value, fallback) && !props.pinned)}
      onClick={props.onReset}
    >
      ↺
    </button>
  );
}

function Group(props: { field: Field; access: Access; name: string; value: unknown; about?: string; lock: ReactNode }) {
  const { field, access, name, value, about, lock } = props;
  const unset = value === null || value === undefined;
  const disabled = access.disabled || field.locked != null;
  // Unset: one row like any key.
  if (unset) {
    return (
      <div className="field" data-key={field.key}>
        <span className="field-key">
          <code>{name}</code>
          <HelpMark field={field} name={name} id={about} />
        </span>
        <div className="field-value">
          {/* Locked here shows only its pill; under a locked group, the plain word. */}
          {access.inForce?.(field) ??
            (field.locked ? !lock && <span className="locked-value">{unsetWord(field)}</span> : <span className="pill pill-off">Unset</span>)}
          {field.nullable && !field.locked && (
            <button type="button" aria-label={`Set ${name}`} disabled={disabled} onClick={() => access.write(field.key, defaults(field))}>
              Set
            </button>
          )}
          {lock}
        </div>
      </div>
    );
  }
  return (
    <fieldset className="field-group" data-key={field.key}>
      <legend>
        <span>
          <span className="group-name">{groupWords(name)}</span>
          <HelpMark field={field} name={name} id={about} />
        </span>
        {field.nullable && !field.locked && (
          <button type="button" aria-label={`Remove ${name}`} disabled={disabled} onClick={() => access.write(field.key, null)}>
            Remove
          </button>
        )}
        {lock}
      </legend>
      {field.fields.map((child) => (
        <FieldEditor key={child.key} field={child} access={access} lockedAbove={field.locked != null} />
      ))}
    </fieldset>
  );
}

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
    case "rate":
      return field.nullable ? null : "0GB/h";
    case "percent":
      return field.nullable ? null : "0%";
    case "integer":
    case "number":
      return field.nullable ? null : (field.minimum ?? 0);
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

const UNIT = /_(ms|seconds|minutes|hours|days|bytes)$|_per_(minute|hour)$|^per_(minute|hour)$/;

function unitOf(key: string): string | undefined {
  const match = UNIT.exec(lastKey(key));
  if (!match) return undefined;
  if (match[2] || match[3]) return `per ${match[2] ?? match[3]}`;
  return match[1];
}

/** The input for one value; `label` names it for a screen reader and is its key, which `errorOf` takes for a map entry's fields. */
function Input(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  /** The id of the field's description, for a screen reader. */
  describedBy?: string;
  errorOf?: Access["errorOf"];
  media_paths?: string[];
  onChange: (value: unknown) => void;
}) {
  const { field, value, disabled, label, describedBy, errorOf, onChange } = props;
  switch (field.shape) {
    case "text": {
      const text = typeof value === "string" ? value : "";
      const placeholder = typeof field.default === "string" ? field.default : field.nullable ? "unset" : undefined;
      const set = (next: string) => onChange(next === "" && field.nullable ? null : next);
      return text.includes("\n") ? (
        <textarea aria-label={label} aria-describedby={describedBy} value={text} disabled={disabled} rows={Math.min(24, text.split("\n").length + 1)} onChange={(e) => set(e.target.value)} />
      ) : (
        <input type="text" aria-label={label} aria-describedby={describedBy} value={text} placeholder={placeholder} pattern={field.pattern ?? undefined} disabled={disabled} onChange={(e) => set(e.target.value)} />
      );
    }
    case "integer":
    case "number":
      return <NumberInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "span":
    case "rate":
    case "percent": {
      const placeholder = typeof field.default === "string" ? field.default : field.nullable ? "unset" : undefined;
      return (
        <input
          type="text"
          className="span"
          aria-label={label}
          aria-describedby={describedBy}
          spellCheck={false}
          value={typeof value === "string" ? value : ""}
          placeholder={placeholder}
          disabled={disabled}
          onChange={(e) => onChange(e.target.value.trim() === "" && field.nullable ? null : e.target.value.trim())}
        />
      );
    }
    case "switch":
      return <Switch on={value === true} label={label} describedBy={describedBy} disabled={disabled} onChange={onChange} />;
    case "choice":
      return (
        <select aria-label={label} aria-describedby={describedBy} value={typeof value === "string" ? value : ""} disabled={disabled} onChange={(e) => onChange(e.target.value === "" ? null : e.target.value)}>
          {/* With a default, unset is that default: one choice, not two. */}
          {((field.nullable && field.default == null) || typeof value !== "string") && <option value="">{unsetWord(field)}</option>}
          {field.choices.map((choice) => (
            <option key={choice} value={choice}>
              {choiceWords(choice)}
            </option>
          ))}
        </select>
      );
    case "profile":
      return <ProfileSelect label={label} describedBy={describedBy} value={typeof value === "string" ? value : ""} disabled={disabled} onChange={onChange} />;
    case "media_path": {
      const media_paths = props.media_paths ?? [];
      const id = typeof value === "string" ? value : "";
      return (
        <select aria-label={label} aria-describedby={describedBy} value={id} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
          {!media_paths.includes(id) && <option value={id}>{id === "" ? "No Media path" : id}</option>}
          {media_paths.map((media_path) => (
            <option key={media_path} value={media_path}>
              {media_path}
            </option>
          ))}
        </select>
      );
    }
    case "secret":
      return <SecretInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "list":
      return <ListInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "map":
      return <MapInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} errorOf={errorOf} onChange={onChange} />;
    case "group":
      return <ItemEditor field={field} value={value} disabled={disabled} label={label} errorOf={errorOf} onChange={onChange} />;
    default:
      return <AnyInput value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
  }
}

/** A number as typed; text that is none stays text, so the field and the save refuse it by its words. */
function parsed(text: string): unknown {
  const raw = text.trim();
  if (raw === "") return null;
  const number = Number(raw);
  return Number.isFinite(number) ? number : raw;
}

function NumberInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  onChange: (value: unknown) => void;
}) {
  const { field, value, onChange } = props;
  const [text, setText] = useState(value == null ? "" : String(value));
  // A value set from outside, by a reset or a reload, replaces what was typed.
  useEffect(() => {
    if (!same(parsed(text), value)) setText(value == null ? "" : String(value));
  }, [value]);
  const unit = unitOf(field.key);
  return (
    <span className="number">
      {/* Text, not number: a number input empties itself on "abc", and that would send null. */}
      <input
        type="text"
        inputMode={field.shape === "integer" ? "numeric" : "decimal"}
        aria-label={props.label}
        aria-describedby={props.describedBy}
        value={text}
        placeholder={typeof field.default === "number" ? String(field.default) : field.nullable ? "unset" : undefined}
        disabled={props.disabled}
        onChange={(event) => {
          setText(event.target.value);
          onChange(parsed(event.target.value));
        }}
      />
      {unit && <span className="muted">{unit}</span>}
      {unit === "bytes" && typeof value === "number" && <span className="muted">{sizeLabel(value)}</span>}
    </span>
  );
}

/** Where a Secret's field sits, so a new one is named for it: `<kind>.<id>.` in a Config item. */
const SecretPrefix = createContext("");
export const SecretNamesUnder = SecretPrefix.Provider;

/** A Secret name from a field's place, in the names' charset. */
function secretName(prefix: string, label: string): string {
  return `${prefix}${label}`
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^[^a-z0-9]+/, "")
    .slice(0, 128);
}

export const useSecretList = () => useLoad("secret_list", () => call<SecretListOutput>("secret_list", {}));

/** The field holds the Secret's name; a value typed waits in the Draft and is never shown again. */
function SecretInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  onChange: (value: unknown) => void;
}) {
  const draft = useDraft();
  const prefix = useContext(SecretPrefix);
  const list = useSecretList();
  const [replacing, setReplacing] = useState(false);
  const [before, setBefore] = useState<SecretTyping["before"]>();
  const named = typeof props.value === "string" && props.value !== "" ? props.value : null;
  const name = named ?? secretName(prefix, props.label);
  const pending = draft.secrets[name];
  const isSet = named !== null && list.status === "ready" && list.value.secrets.some((entry) => entry.name === named && entry.set);
  const type = (text: string) => {
    // `before` counts only while this Draft holds the typed value: a save or Reset ends it.
    const typed = secretTyped({ value: props.value, before: pending === undefined ? undefined : before }, secretName(prefix, props.label), text);
    draft.setSecret(typed.name, typed.pending);
    setBefore(typed.field.before);
    if (!same(typed.field.value, props.value)) props.onChange(typed.field.value);
  };
  const remove = () => {
    draft.setSecret(name, undefined);
    if (named !== null) draft.forgetSecret(named);
    setReplacing(false);
    setBefore(undefined);
    props.onChange(null);
  };
  const pill = <span className={isSet ? "pill" : "pill pill-off"}>{isSet ? "Set" : "Unset"}</span>;
  if (props.field.locked) return pill;
  return (
    <span className="secret">
      {pill}
      {isSet && !replacing && pending === undefined ? (
        <button type="button" disabled={props.disabled} onClick={() => setReplacing(true)}>
          Replace
        </button>
      ) : (
        <input
          type="password"
          autoComplete="new-password"
          aria-label={props.label}
          aria-describedby={props.describedBy}
          value={pending ?? ""}
          disabled={props.disabled}
          onChange={(e) => type(e.target.value)}
        />
      )}
      {(named !== null || pending !== undefined) && props.field.nullable && (
        <button type="button" disabled={props.disabled} onClick={remove}>
          Remove
        </button>
      )}
    </span>
  );
}

const scalar = (field: Field) => ["text", "integer", "number", "span", "rate", "percent", "choice", "switch", "secret", "profile", "media_path"].includes(field.shape);

function ListInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  onChange: (value: unknown) => void;
}) {
  const items = Array.isArray(props.value) ? props.value : [];
  const item = props.field.item;
  if (!item || !(scalar(item) || (item.shape === "group" && item.fields.every(scalar)))) {
    return <AnyInput value={props.value} disabled={props.disabled} label={props.label} describedBy={props.describedBy} onChange={props.onChange} />;
  }
  const set = (index: number, next: unknown) => props.onChange(items.map((old, i) => (i === index ? next : old)));
  const remove = (index: number) => props.onChange(items.filter((_, i) => i !== index));
  const add = <AddEntryButton label={props.label} disabled={props.disabled} onAdd={() => props.onChange([...items, defaults(item)])} />;
  if (item.shape === "group") {
    return (
      <div className="table-scroll" role="group" aria-label={props.label} aria-describedby={props.describedBy}>
        <table className="list rows">
          <thead>
            <tr>
              {item.fields.map((column) => (
                <th key={column.key}>
                  <code>{column.key}</code>
                  <HelpMark field={column} name={column.key} />
                </th>
              ))}
              <th />
            </tr>
          </thead>
          <tbody>
            {items.map((row, index) => (
              <tr key={index}>
                {item.fields.map((column) => (
                  <td key={column.key}>
                    <Input
                      field={column}
                      value={at(row, column.key)}
                      disabled={props.disabled}
                      label={`${props.label} ${index + 1} ${column.key}`}
                      onChange={(v) => set(index, withAt(row, column.key, v))}
                    />
                  </td>
                ))}
                <td>
                  <RemoveButton label={`${props.label} ${index + 1}`} disabled={props.disabled} onRemove={() => remove(index)} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {add}
      </div>
    );
  }
  return (
    <div className={`list-input${items.length > 0 ? " has-rows" : ""}`} role="group" aria-label={props.label} aria-describedby={props.describedBy}>
      {items.map((entry, index) => (
        <span key={index} className="list-row">
          <Input field={item} value={entry} disabled={props.disabled} label={`${props.label} ${index + 1}`} onChange={(v) => set(index, v)} />
          <RemoveButton label={`${props.label} ${index + 1}`} disabled={props.disabled} onRemove={() => remove(index)} />
        </span>
      ))}
      {add}
    </div>
  );
}

function MapInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  errorOf?: Access["errorOf"];
  onChange: (value: unknown) => void;
}) {
  const map = props.value !== null && typeof props.value === "object" && !Array.isArray(props.value) ? (props.value as Record<string, unknown>) : {};
  const item = props.field.item;
  if (!item) return <AnyInput value={props.value} disabled={props.disabled} label={props.label} onChange={props.onChange} />;
  const entries = Object.entries(map);
  const rename = (from: string, to: string) =>
    props.onChange(Object.fromEntries(entries.map(([key, value]) => [key === from ? to : key, value])));
  return (
    <div className="map-input" role="group" aria-label={props.label} aria-describedby={props.describedBy}>
      {entries.map(([key, value], index) => (
        <div key={index} className="map-row">
          <input type="text" className="map-key" aria-label={`${props.label} key ${index + 1}`} value={key} disabled={props.disabled} onChange={(e) => rename(key, e.target.value)} />
          <Input field={item} value={value} disabled={props.disabled} label={`${props.label}.${key}`} errorOf={props.errorOf} onChange={(v) => props.onChange({ ...map, [key]: v })} />
          <RemoveButton
            label={`${props.label}.${key}`}
            disabled={props.disabled}
            onRemove={() => props.onChange(Object.fromEntries(entries.filter(([k]) => k !== key)))}
          />
        </div>
      ))}
      <AddBox
        what="key"
        label={`${props.label} new key`}
        placeholder="key"
        taken={Object.keys(map)}
        onAdd={(key) => props.onChange({ ...map, [key]: defaults(item) })}
        className="map-row"
        inputClass="map-key"
        disabled={props.disabled}
      />
    </div>
  );
}

/** A group inside a list row or a map entry: its keys under it, saved with the whole. */
function ItemEditor(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  errorOf?: Access["errorOf"];
  onChange: (value: unknown) => void;
}) {
  const access: Access = {
    read: (key) => ({ value: at(props.value, key), original: at(props.value, key) }),
    write: (key, v) => props.onChange(withAt(props.value, key, v)),
    errorOf: (key) => props.errorOf?.(`${props.label}.${key}`),
    disabled: props.disabled,
  };
  return (
    <div className="item-editor">
      {props.field.fields.map((child) => (
        <FieldEditor key={child.key} field={child} access={access} />
      ))}
    </div>
  );
}

/** What no other input can say, as JSON. */
function AnyInput(props: { value: unknown; disabled: boolean; label: string; describedBy?: string; onChange: (value: unknown) => void }) {
  const shown = JSON.stringify(props.value ?? null, null, 2);
  const [text, setText] = useState(shown);
  const [bad, setBad] = useState(false);
  useEffect(() => {
    setText(shown);
    setBad(false);
  }, [shown]);
  return (
    <span className="any-input">
      <textarea
        aria-label={props.label}
        aria-describedby={props.describedBy}
        value={text}
        rows={Math.min(16, text.split("\n").length)}
        disabled={props.disabled}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => {
          try {
            props.onChange(JSON.parse(text));
            setBad(false);
          } catch {
            setBad(true);
          }
        }}
      />
      {bad && <span className="field-error">not JSON</span>}
    </span>
  );
}

/** A new id or key, added by Enter or its button; one empty or in `taken` is not. */
export function AddBox(props: {
  /** What it adds: the button reads "Add {what}". */
  what: string;
  label: string;
  placeholder: string;
  taken: string[];
  onAdd: (name: string) => void;
  className?: string;
  inputClass?: string;
  disabled?: boolean;
}) {
  const [text, setText] = useState("");
  const name = text.trim();
  const ok = !props.disabled && name !== "" && !props.taken.includes(name);
  const add = () => {
    if (!ok) return;
    props.onAdd(name);
    setText("");
  };
  return (
    <div className={props.className ?? "toolbar add-item"}>
      <input
        type="text"
        className={props.inputClass}
        aria-label={props.label}
        placeholder={props.placeholder}
        value={text}
        disabled={props.disabled}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          add();
        }}
      />
      <button type="button" disabled={!ok} onClick={add}>
        Add {props.what}
      </button>
    </div>
  );
}

function AddEntryButton(props: { label: string; disabled: boolean; onAdd: () => void }) {
  return (
    <button type="button" aria-label={`Add to ${props.label}`} disabled={props.disabled} onClick={props.onAdd}>
      Add
    </button>
  );
}

function RemoveButton(props: { label: string; disabled: boolean; onRemove: () => void }) {
  return (
    <button type="button" className="remove" title="Remove" aria-label={`Remove ${props.label}`} disabled={props.disabled} onClick={props.onRemove}>
      ×
    </button>
  );
}
