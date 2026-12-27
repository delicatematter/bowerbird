// Inputs drawn from a Field (settings_get, config_schema), so no page names a key. A page's
// edits wait in one Draft until its Save sends them all in one settings_save.
import { createContext, Fragment, useContext, useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { ButtonDanger, ButtonSecondary } from "./button";
import { BinButton } from "./bin";
import { ErrorBox, announceChange, readBack, toOperationError, useCopy, useLoad, withCode } from "./common";
import { ProfileSelect } from "./profile-select";
import { SecretBox } from "./secret-box";
import { secretNamed, secretTyped, type SecretTyping } from "./secret-typed";
import { refusedFields, saveSettings } from "./settings-save";
import { Checkbox } from "./checkbox";
import { restarted } from "./live";
import { addLeaveGuard } from "./router";
import { Help, HintScope, tipText } from "./help";
import { AskDelete } from "./delete";
import { Modal } from "./modal";
import { marks, mustGive, originMark, scalar } from "./field-marks";
import { FormHold, useFormHold, useHold, useRefusal } from "./form-hold";
import { afterPress } from "./press";
import { refusalsIn, type Refusal } from "./refusals";
import { SaveCancel, useSaving, type Before, type Saving, type Submit } from "./save-cancel";
import { NAME_RULES, nameChanges, type NameRule } from "./naming";
import { at, withAt } from "./tree";
import { refusalLine } from "./tuner";
import { defaultOf, fittingUnit, isLong, menuUnits, placeholderOf, shownNumber, storedOf, unitOf, wordAfter, unitWords, type Unit } from "./units";
import {
  chosen,
  defaults,
  draftItem,
  itemChanges,
  itemsLeft,
  draftRead, readLeft,
  draftSchedule,
  draftSetting,
  lastKey,
  rowAdded,
  rowRemoved,
  rowSet,
  same,
  saveInput,
  settingChanges,
  fromText,
  type ItemsDraft,
  type ScheduleEdit,
  type SchedulesDraft,
  type SettingsDraft,
} from "./draft";
import { ResetIconButton } from "./icons";
import { TableRow } from "./table-row";
import type { Field, SaveFieldError, SecretListOutput, SettingsSaveOutput, Written } from "./types";
import { capitalized, choiceWords, columnWords, groupWords, NOT_SET, REQUIRED, type FieldMark } from "./words";


// ---- The Draft: every unsaved edit on a page.

type Draft = {
  settings: SettingsDraft;
  items: ItemsDraft;
  schedules: SchedulesDraft;
  /** What schedule_set refused, by Schedule id. */
  scheduleErrors: Record<string, OperationError>;
  /** Secret values by name, sent once and never read back. */
  secrets: Record<string, string>;
  /** Edits a page saves by an operation of its own, such as its User's Username, by name. */
  own: Record<string, OwnEdit>;
  /** What an own edit's save refused, by name. */
  ownErrors: Record<string, string>;
  errors: SaveFieldError[];
  setSetting: (key: string, value: unknown, original: unknown) => void;
  setItem: (kind: string, id: string, item: unknown, original: unknown) => void;
  setSchedule: (id: string, edit: ScheduleEdit, original: ScheduleEdit) => void;
  /** `undefined` drops it. */
  setSecret: (name: string, value: string | undefined) => void;
  /** `undefined` drops it. */
  setOwn: (name: string, edit: OwnEdit | undefined) => void;
  changes: number;
  saving: boolean;
  /** A save that failed as a whole, not by field. */
  failed?: OperationError;
  /** True once nothing refused it. With `stay`, a form's `onSaved` is not called: it stays open. */
  save: (stay?: boolean) => Promise<boolean>;
  /** Asked before `save` where the page has a question. */
  before?: Before;
  /** True when a save would refuse nothing, before a Connect tests what is typed: saves nothing, and what it refuses stands at its field. */
  check: () => Promise<boolean>;
  /** Every field back to what is saved. */
  cancel: () => void;
  /** Its Save bar where a group's heading holds it, for the first group it saves to draw, with `failed` under it. */
  bar?: ReactNode;
  /** The Config items the last save wrote, with what it says of each (an Adapter's `hosts_added`). */
  written: Written[];
};

/** Edits a page keeps itself, counted and saved with the Draft's: its own `save` is false where any was refused. */
export type HeldEdits = { changes: number; save: () => Promise<boolean>; cancel: () => void; /** What the Save button reads. */ submit?: Submit; /** Asked first. */ before?: Before };

/** An edit outside settings: `save` sends `value`, and throws if refused. Saved before the settings, in name order. */
export type OwnEdit = { value: string; save: () => Promise<void> };

const DraftContext = createContext<Draft | null>(null);

export function useDraft(): Draft {
  const draft = useContext(DraftContext);
  if (!draft) throw new Error("useDraft outside DraftProvider");
  return draft;
}

const LEAVE = "Leave without saving?";

/**
 * Holds the page while `held`: a link, Back or reload asks "Leave without saving?" first. The question is the returned
 * element, drawn by the page.
 */
export function useLeaveGuard(held: boolean): ReactNode {
  // A link or Back held by the guard while the leave question is open.
  const [leave, setLeave] = useState<() => void>();
  useEffect(() => {
    if (!held) return;
    const unload = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", unload);
    const release = addLeaveGuard((go) => {
      setLeave(() => go);
      return false;
    });
    return () => {
      window.removeEventListener("beforeunload", unload);
      release();
    };
  }, [held]);
  if (!leave) return null;
  return (
    <Modal label={LEAVE} className="leave-dialog" onClose={() => setLeave(undefined)}>
      <div className="dialog-head">
        <h2>{LEAVE}</h2>
      </div>
      <div className="actions">
        <ButtonDanger
          onClick={() => {
            setLeave(undefined);
            leave();
          }}
        >
          Leave
        </ButtonDanger>
        <ButtonSecondary onClick={() => setLeave(undefined)}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}

/** Scrolls to the first refused field and focuses its input, else to the error: in the open dialog, as the page behind is inert. False when no field shows a refusal. */
export function stopAt(): boolean {
  const where = document.querySelector("[role=dialog]") ?? document;
  const field = where.querySelector(".field-error")?.closest(".field, .field-group, .map-row, .setting-line, td:has(input), td:has(select), tr, .list-row");
  if (!field) {
    where.querySelector(".error-box")?.scrollIntoView?.({ block: "center" });
    return false;
  }
  field.scrollIntoView?.({ block: "center" });
  field.querySelector<HTMLElement>("input, select, textarea")?.focus({ preventScroll: true });
  return true;
}

/**
 * Holds one page's edits, and its Save buttons at the top right and at the bottom. With `onSaved` it holds one form's
 * edits instead: the form draws its own Save (`DraftDialog`, `DraftPage`), and `onSaved` follows a save nothing refused.
 * With `inHead`, its one Save bar stands on the heading line of the first group it saves (`Draft.bar`).
 */
/**
 * `suggested`: settings filled in at the start for a person to save or change, lost without asking while untouched.
 * `only` answers which edits count and are saved; the others stay typed, out of sight.
 * `keep` takes the edited Config items in place of a save, for a page that saves them later, and answers what it refused.
 */
export function DraftProvider({ children, onSaved, inHead, edits, suggested, only, keep, ask }: { children: ReactNode; /** What a save changes elsewhere, asked before it: unset when there is nothing to ask. */ ask?: (planned: SettingsSaveOutput, settings: SettingsDraft) => Promise<boolean> | undefined; only?: (settings: SettingsDraft, secrets: Record<string, string>) => { settings: SettingsDraft; secrets: Record<string, string> }; keep?: (items: ItemsDraft) => Promise<SaveFieldError[]>; onSaved?: () => void; inHead?: boolean; edits?: HeldEdits; suggested?: Record<string, unknown> }) {
  const [typedSettings, setSettings] = useState<Record<string, unknown>>(suggested ?? {});
  const [read, setRead] = useState<SettingsDraft>({});
  const [items, setItems] = useState<ItemsDraft>({});
  const [schedules, setSchedules] = useState<SchedulesDraft>({});
  const [scheduleErrors, setScheduleErrors] = useState<Record<string, OperationError>>({});
  const [typedSecrets, setSecrets] = useState<Record<string, string>>({});
  const { settings, secrets } = only?.(typedSettings, typedSecrets) ?? { settings: typedSettings, secrets: typedSecrets };
  const [own, setOwnEdits] = useState<Record<string, OwnEdit>>({});
  const [ownErrors, setOwnErrors] = useState<Record<string, string>>({});
  const [errors, setErrors] = useState<SaveFieldError[]>([]);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  const unplaced = useRef<OperationError>(undefined);
  const [done, setDone] = useState(0);
  const [written, setWritten] = useState<Written[]>([]);
  const names = settings[NAME_RULES] as NameRule[] | undefined;
  const listed = names && { [NAME_RULES]: nameChanges(names, (read[NAME_RULES] ?? []) as NameRule[]).count };
  const settingsChanges = settingChanges(settings, secrets, listed) + Object.values(items).reduce((n, entry) => n + itemChanges(entry), 0);
  const changes = settingsChanges + Object.keys(schedules).length + Object.keys(own).length + (edits?.changes ?? 0);

  const untouched = suggested !== undefined && same(settings, suggested) && changes === settingChanges(suggested, {});
  const leaving = useLeaveGuard(changes > 0 && !untouched);
  // One read late, or that no longer stands, replaces the last while nothing was typed.
  const last = useRef(suggested);
  useEffect(() => {
    const before = last.current ?? {};
    last.current = suggested;
    if (!same(before, suggested) && same(settings, before) && changes === settingChanges(before, {})) setSettings(suggested ?? {});
  }, [suggested]);
  const hold = useFormHold();

  // After the guard above is gone, so leaving a saved form does not ask.
  useEffect(() => {
    if (done > 0) onSaved?.();
  }, [done]);

  // An error is about the value it was given: a new one, or a reset, drops it.
  const near = (a: string, b: string) => a === b || a.startsWith(`${b}.`) || b.startsWith(`${a}.`);
  const setSetting = (key: string, value: unknown, original: unknown) => {
    setErrors((old) => old.filter((error) => error.kind != null || !near(error.field, key)));
    setSettings((draft) => draftSetting(draft, key, value, original));
    setRead((draft) => draftRead(draft, key, value, original));
  };

  // A save judges an item whole. A refused value as saved was refused for how it relates to an edit, such as a Media
  // path another now lies inside: any edit of the item may answer it.
  const setItem = (kind: string, id: string, item: unknown, original: unknown) => {
    const before = items[`${kind}/${id}`]?.item ?? original;
    const kept = (field: string) =>
      field !== "" && same(at(before, field), at(item, field)) && (original === undefined || !same(at(original, field), at(item, field)));
    setErrors((old) => old.filter((error) => error.kind !== kind || error.id !== id || kept(error.field)));
    setItems((draft) => draftItem(draft, kind, id, item, original));
  };

  const setSecret = (name: string, value: string | undefined) => {
    // A refusal of the field that names it, or of its own field left unnamed, is about its value too.
    setErrors((old) =>
      old.filter((error) => {
        const held = error.kind == null ? settings[error.field] : at(items[`${error.kind}/${error.id}`]?.item, error.field);
        return held !== name && (error.kind == null ? error.field : `${error.kind}.${error.id}.${error.field}`) !== name;
      }),
    );
    setSecrets((draft) => {
      const next = { ...draft };
      if (value === undefined) delete next[name];
      else next[name] = value;
      return next;
    });
  };

  const setOwn = (name: string, edit: OwnEdit | undefined) => {
    setOwnErrors((old) => Object.fromEntries(Object.entries(old).filter(([key]) => key !== name)));
    setOwnEdits((draft) => {
      const next = { ...draft };
      if (edit === undefined) delete next[name];
      else next[name] = edit;
      return next;
    });
  };

  // One at a time: a new password ends the Session the next call would use, until the page signs in again.
  // Sorted, so Password goes before Username and the Username save rides the new Session.
  const saveOwn = async (): Promise<boolean> => {
    const sent = own;
    const refused: Record<string, string> = {};
    let unanswered: OperationError | undefined;
    for (const name of Object.keys(sent).sort()) {
      await sent[name].save().catch((thrown: unknown) => {
        const error = toOperationError(thrown);
        // One that did not reach the server says nothing of the value: the same one may be sent again.
        if (!judged(error)) unanswered = error;
        refused[name] = error.message;
      });
    }
    setOwnErrors(unanswered ? {} : refused);
    if (unanswered) setFailed(unanswered);
    // One edited again while its save was out keeps the newer edit.
    setOwnEdits((draft) => Object.fromEntries(Object.entries(draft).filter(([name, edit]) => name in refused || edit !== sent[name])));
    return Object.keys(refused).length === 0;
  };

  const setSchedule = (id: string, edit: ScheduleEdit, original: ScheduleEdit) => {
    setScheduleErrors((old) => Object.fromEntries(Object.entries(old).filter(([key]) => key !== id)));
    setSchedules((draft) => draftSchedule(draft, id, edit, original));
  };

  // One schedule_set per edited Schedule; a refused one stays drafted beside its error.
  const saveSchedules = async (): Promise<boolean> => {
    const sent = schedules;
    const answers = await Promise.all(
      Object.entries(sent).map(([id, edit]) =>
        call("schedule_set", { schedule_id: id, enabled: edit.enabled, when: edit.when.trim() }).then(
          () => [id, undefined] as const,
          (error: unknown) => [id, toOperationError(error)] as const,
        ),
      ),
    );
    const refused: Record<string, OperationError> = {};
    for (const [id, error] of answers) if (error) refused[id] = error;
    setScheduleErrors(refused);
    if (answers.some(([, error]) => !error)) await readBack();
    // A row edited again while its save was out keeps the newer edit.
    setSchedules((draft) => Object.fromEntries(Object.entries(draft).filter(([id, edit]) => id in refused || edit !== sent[id])));
    return Object.keys(refused).length === 0;
  };

  /** With `plan` it only asks whether the save would be refused. */
  const saveValues = async (plan = false): Promise<boolean> => {
    if (settingsChanges === 0) return true;
    const refuse = (refused: SaveFieldError[]) => {
      setErrors(refused);
      unplaced.current = { kind: "invalid_input", message: refused.map(refusalLine).join("; ") };
      setWritten([]);
      return false;
    };
    if (keep) {
      const refused = await keep(items);
      return refused.length === 0 || refuse(refused);
    }
    let saved: SettingsSaveOutput;
    try {
      saved = await saveSettings({ ...saveInput(settings, items, secrets, read), plan });
    } catch (thrown) {
      const refused = refusedFields(thrown);
      if (refused.length === 0) throw thrown;
      return refuse(refused);
    }
    setErrors([]);
    unplaced.current = undefined;
    if (plan) return true;
    setWritten(saved.config);
    // Until the page shows what was saved, letting go of an edit would show the old value again.
    if (!saved.restarting) await readBack();
    // One edited again while its save was out keeps the newer edit.
    const newer = <T,>(sent: Record<string, T>) => (now: Record<string, T>) => Object.fromEntries(Object.entries(now).filter(([key, edit]) => !(key in sent) || edit !== sent[key]));
    setSettings(newer(settings));
    setRead((now) => readLeft(now, settings));
    setItems((now) => itemsLeft(now, items));
    setSecrets(newer(secrets));
    if (saved.restarting) {
      void restarted(saved.restart_in ?? 0)
        .then(announceChange)
        .catch((error: unknown) => setFailed(toOperationError(error)));
    }
    return true;
  };

  const save = async (stay?: boolean): Promise<boolean> => {
    hold.attempt(true);
    if (hold.held) {
      setTimeout(stopAt); // Once React has drawn the refusals.
      return false;
    }
    setSaving(true);
    setFailed(undefined);
    try {
      // Several requests: the settings, which only the server can judge, are checked first, so a refused one stores
      // nothing. They are saved after the others, as that may restart Bowerbird.
      const mixed = settingsChanges > 0 && changes > settingsChanges;
      const worked = (!mixed || (await saveValues(true))) && (await saveOwn()) && (await saveSchedules()) && (await saveValues()) && (!edits?.changes || (await edits.save()));
      // The provider outlives a save: a field typed in next is judged once left again.
      if (worked) hold.attempt(false);
      // Once React has drawn the refusals. One that no field here shows is said in the form's error place.
      if (!worked) setTimeout(() => stopAt() || setFailed((now) => now ?? unplaced.current));
      else if (!stay) setDone((n) => n + 1);
      // The others read the page back themselves.
      if (Object.keys(own).length > 0) announceChange();
      return worked;
    } catch (error: unknown) {
      setFailed(toOperationError(error));
      return false;
    } finally {
      setSaving(false);
    }
  };
  const check = async (): Promise<boolean> => {
    setFailed(undefined);
    try {
      const passed = await saveValues(true);
      if (!passed) setTimeout(() => stopAt() || setFailed((now) => now ?? unplaced.current));
      return passed;
    } catch (error: unknown) {
      setFailed(toOperationError(error));
      return false;
    }
  };
  const pageSaving = useSaving();
  const before: Before | undefined = ask && (async (shown) => {
    if (settingsChanges === 0 || hold.held) return true;
    let planned: SettingsSaveOutput;
    try {
      planned = await saveSettings({ ...saveInput(settings, items, secrets, read), plan: true });
    } catch (thrown) {
      // One refused is left to the save, which says why at its field.
      if (refusedFields(thrown).length > 0) return true;
      setFailed(toOperationError(thrown));
      return "refused";
    }
    const asked = ask(planned, settings);
    if (asked) shown();
    return asked ?? true;
  });

  const cancel = () => {
    setSettings({});
    setRead({});
    setItems({});
    setSecrets({});
    setSchedules({});
    setScheduleErrors({});
    setOwnEdits({});
    setOwnErrors({});
    setErrors([]);
    setFailed(undefined);
    hold.attempt(false);
    edits?.cancel();
  };

  const bar = (where: "top" | "bottom" | "head") => <SaveBar where={where} changes={changes} saving={pageSaving} disabled={saving} submit={edits?.submit} before={edits?.before ?? before} onSave={() => save()} onCancel={cancel} />;

  return (
    <DraftContext.Provider
      value={{
        settings,
        items,
        schedules,
        scheduleErrors,
        secrets,
        own,
        ownErrors,
        errors,
        setSetting,
        setItem,
        setSchedule,
        setSecret,
        setOwn,
        changes,
        saving,
        failed,
        save,
        check,
        before,
        cancel,
        bar: inHead ? bar("head") : undefined,
        written,
      }}
    >
      {leaving}
      <FormHold hold={hold}>
        {onSaved ? (
          children
        ) : (
          <div className="draft">
            {!inHead && bar("top")}
            {children}
            {/* Under the rows: above them it moved the page and lay under the top bar. A refused save scrolls to it. */}
            {!inHead && failed && <ErrorBox error={failed} />}
            {!inHead && bar("bottom")}
          </div>
        )}
      </FormHold>
    </DraftContext.Provider>
  );
}

/** A page's count of changes, Save and Cancel: beside its head and again under its rows, or on a group's heading line. */
export function SaveBar(props: { where: "top" | "bottom" | "head"; changes: number; saving: Saving } & Pick<Parameters<typeof SaveCancel>[0], "submit" | "disabled" | "before" | "onSave" | "onCancel">) {
  const { where, changes, saving } = props;
  // Every bar stays, disabled or only its room with nothing changed, so an edit moves nothing (rule 34).
  // The check of a save that worked stands on a bar with nothing left to save.
  return (
    <div className={`save-bar ${where}${changes > 0 || saving.now ? "" : " idle"}`}>
      {changes > 0 && <span className="changed-count">{changes} changed</span>}
      <SaveCancel submit={props.submit} saving={saving} disabled={props.disabled} idle={changes === 0} before={props.before} onSave={props.onSave} onCancel={props.onCancel} />
    </div>
  );
}

// ---- One editor per Field.

/** How an editor reads and writes values by a Field's key, and what it shows beside one. */
export type Access = {
  /** What a page shows before each key: a Tracker's `api_key` as `tracker.api_key`. */
  base?: string;
  read: (key: string) => { value: unknown; original: unknown };
  /** `undefined` drops the key, so it follows its default. */
  write: (key: string, value: unknown) => void;
  /** Stored, even if equal to its default: a reset still has something to remove. */
  pinned?: (key: string) => boolean;
  errorOf: (key: string) => string | undefined;
  /** Every refusal strictly under `key`, for an input that cannot draw each beside its own place. */
  errorsUnder: (key: string) => Pick<SaveFieldError, "field" | "message">[];
  /** settings_get's Origin of a key, null for the default; a Config item has none. */
  origin?: (key: string) => string | null;
  /** Whether to draw a Field: a page draws only the keys it holds. */
  shows?: (field: Field) => boolean;
  /** A new item: a required key never filled in is refused too, where an edit is judged by what it changed. */
  fresh?: boolean;
  /** For a key this form asks for though its Field is optional: whether it is given, or that it can wait. */
  given?: (key: string) => boolean | "can wait" | undefined;
  /** A page's own input for a Field, such as a Profile's Levels as bars; undefined draws the shape's. */
  input?: (props: InputProps) => ReactNode;
  disabled?: boolean;
  /** What a value gives, under its field while nothing refuses it. */
  example?: (field: Field, value: unknown) => ReactNode;
  /** Rows drawn after a group's keys, such as a value the keys give rise to. */
  rows?: (field: Field) => ReactNode;
  /** The ids a `media_path` Field picks from: the Library item's Media paths, as edited. */
  media_paths?: string[];
};

export type ErrorLookup = Pick<Access, "errorOf" | "errorsUnder">;

/** What a page's own input for a Field is given. */
export type InputProps = {
  field: Field;
  value: unknown;
  disabled: boolean;
  /** The id of the field's hint, for a screen reader. */
  describedBy?: string;
  errors: ErrorLookup;
  onChange: (value: unknown) => void;
};

/** A save's errors, looked up by the key each names in an Access's keys. */
export function errorLookup(errors: Pick<SaveFieldError, "field" | "message">[]): ErrorLookup {
  return {
    errorOf: (key) => errors.find((error) => error.field === key)?.message,
    errorsUnder: (key) => errors.filter((error) => error.field.startsWith(`${key}.`)),
  };
}

const both = (first: ErrorLookup, then: ErrorLookup): ErrorLookup => ({
  errorOf: (key) => first.errorOf(key) ?? then.errorOf(key),
  errorsUnder: (key) => [...first.errorsUnder(key), ...then.errorsUnder(key)],
});

/** Whether the server refused what it was sent, rather than failing to answer. */
export const judged = (error: OperationError) => ["invalid_input", "conflict"].includes(error.kind);

/** A condition's Switch before its value; off, the value is hidden. */
type Check = { on: boolean; onChange: (on: boolean) => void; disabled?: boolean };

/**
 * A Field and everything under it, labeled with its whole key. `above`: the group it sits in. `reason`: words for
 * its `?` in place of its hints.ts id, as a lock's.
 */
export function FieldEditor(props: { field: Field; access: Access; label?: string; plain?: boolean; above?: Field; check?: Check; reason?: ReactNode }) {
  const { field, access, label, above, check } = props;
  const draft = useContext(DraftContext);
  const about = useId();
  const tip = useContext(HintScope) + field.key;
  const hidden = access.shows && !access.shows(field);
  const name = label ?? `${access.base ?? ""}${field.key}`;
  const described = (props.reason ?? tipText(tip)) ? about : undefined;
  const read = access.read(field.key);
  // A key left out, or a choice set to null, holds its default: the input shows that, not unset.
  const fallback = (v: unknown) => ((v === undefined || (v === null && field.shape === "choice")) && field.default != null ? field.default : v);
  const value = fallback(read.value);
  const original = fallback(read.original);
  // A Secret typed over a stored one keeps the name the field holds.
  const retyped = field.shape === "secret" && typeof value === "string" && value in (draft?.secrets ?? {});
  const changed = retyped || !same(value, original);
  const disabled = access.disabled || field.pinned != null;
  const off = check && !check.on;
  const known: Refusal[] =
    hidden || disabled || off
      ? []
      : access.given?.(field.key) === false || (check && (value == null || value === ""))
        ? [{ field: field.key, message: REQUIRED }]
        : changed || access.fresh
          ? refusalsIn(field, value, access.fresh)
          : [];
  const [refused, leave] = useRefusal(known[0]?.message, value);
  if (hidden) return null;
  const errors = refused === undefined ? access : both(errorLookup(known), access);
  const marked = marks(field, above);
  const restarts: StateWord[] = marked.restarts ? [{ word: "Restarts", why: marked.restarts }] : [];
  if (field.shape === "group") {
    const pin: StateWord[] = marked.pinned ? [{ word: "Pinned", why: marked.pinned }] : [];
    return <Group field={field} access={access} name={name} value={value} tip={tip} about={described} states={[...pin, ...restarts]} />;
  }
  const error = off ? undefined : errors.errorOf(field.key);
  const origin = simple(field) || field.pinned ? originMark(field, changed, access.origin?.(field.key), above) : undefined;
  const states: StateWord[] = [...(origin ? [{ word: origin.origin, why: origin.why }] : []), ...restarts];
  return (
    <div className={`field${changed ? " changed" : ""}${error ? " invalid" : ""}`} data-key={field.key} onBlur={leave}>
      <FieldKey name={name} plain={props.plain} origin={states.length > 0 && <StateMarks tip={tip} text={props.reason} name={name} id={described} states={states} />}>
        <RequiredMark when={mustGive(field) || access.given?.(field.key) !== undefined} held={access.given?.(field.key) === "can wait"} />
        {states.length === 0 && <Help tip={props.reason === undefined ? tip : undefined} text={props.reason} about={name} id={described} />}
        {changed && <span className="visually-hidden"> changed</span>}
      </FieldKey>
      <div className="field-value">
        {check && <Checkbox type="switch" on={check.on} label={`Use ${name}`} disabled={disabled || check.disabled} onChange={check.onChange} />}
        {/* A pinned value reads whole: an input would clip it. */}
        {off ? null : field.pinned && pinnedText(field, value) !== undefined ? (
          <PinnedText name={name} text={pinnedText(field, value) ?? ""} />
        ) : (
          (access.input?.({ field, value, disabled, describedBy: described, errors, onChange: (v) => access.write(field.key, v) }) ?? (
            <Input
              field={field}
              value={value}
              disabled={disabled}
              label={field.key}
              describedBy={described}
              errors={errors}
              fresh={access.fresh}
              media_paths={access.media_paths}
              onChange={(v) => access.write(field.key, v)}
            />
          ))
        )}
        {!check && simple(field) && !field.pinned && (!field.required || field.default != null) && (
          <ResetButton field={field} value={value} disabled={disabled} pinned={!!access.pinned?.(field.key)} onReset={() => access.write(field.key, undefined)} />
        )}
        {error ? <FieldError>{error}</FieldError> : access.example?.(field, value)}
      </div>
    </div>
  );
}

/** One state a row or group head has: its word, and the fact behind it. Every word but Restarts is an Origin. */
type StateWord = { word: FieldMark | "Restarts"; why: string };

/**
 * A row's or group head's one question mark: the key's help, then a line per state. Beside a key stands only
 * its `?` (design language rule 23), so a state is a line in it, never a word beside the key.
 */
export function StateMarks(props: { tip?: string; text?: ReactNode; name: string; id?: string; states: StateWord[] }) {
  const { tip, name, id, states } = props;
  const lines = [props.text ?? tipText(tip), ...states.map((state) => `${state.word}: ${state.why}`)].filter((line) => line);
  return (
    <Help
      text={lines.map((line, at) => (
        <span key={at} className="tip-line">
          {line}
        </span>
      ))}
      about={name}
      id={id}
    />
  );
}

/**
 * The one look of a refused value, under its input on every form. Drawn, it holds the form's Save (form-hold.tsx);
 * `aside` is said of something that is no value of the form, such as a check's finding, and holds nothing. `field`: the key it names, in code, where
 * no input of its own shows it.
 */
export function FieldError({ children, role, field, aside = false }: { children: ReactNode; role?: "alert"; field?: string; aside?: boolean }) {
  useHold(!aside);
  return (
    <span className="field-error" role={role}>
      {field && <code>{field}</code>}
      {field && " "}
      {typeof children === "string" ? withCode(field ? children : capitalized(children)) : children}
    </span>
  );
}

/** The one mark of a value that must be given, after its key, on every page. */
export function RequiredMark({ when, held }: { when: boolean; /** Only its room: a control beside it takes the need away. */ held?: boolean }) {
  if (!when) return null;
  return (
    <span className={`required-mark${held ? " held-room" : ""}`}>
      <span aria-hidden="true">*</span>
      <span className="visually-hidden"> required</span>
    </span>
  );
}

/** The key's hint behind a question mark after its name. `under`: the list whose item holds the key. */
export function HelpMark({ field, name, id, under = "" }: { field: Field; name: string; id?: string; under?: string }) {
  return <Help tip={`${useContext(HintScope)}${under}${field.key}`} about={name} id={id} />;
}

const simple = (field: Field) => ["text", "integer", "number", "span", "rate", "percent", "frequency", "choice", "switch", "profile", "media_path"].includes(field.shape);

/**
 * A whole key, breaking only after a `.`, never inside a name; `children`, its marks, stay on its last line.
 * `htmlFor`: the input it labels. `plain`: a name for something that is no setting, in label type, not code.
 */
export function FieldKey(props: { name: string; plain?: boolean; htmlFor?: string; children?: ReactNode; origin?: ReactNode }) {
  const pieces = props.name.split(/(?<=\.)/);
  const last = pieces.pop();
  const Box = props.htmlFor ? "label" : "span";
  if (props.plain) {
    return (
      <Box className="field-key" htmlFor={props.htmlFor}>
        <span className="key-end">
          {props.name}
          {props.children}
          {props.origin}
        </span>
      </Box>
    );
  }
  return (
    <Box className="field-key" htmlFor={props.htmlFor}>
      {pieces.length > 0 && (
        <code>
          {pieces.map((piece, i) => (
            <Fragment key={i}>
              {piece}
              <wbr />
            </Fragment>
          ))}
        </code>
      )}
      <span className="key-end">
        <code>{last}</code>
        {props.children}
        {props.origin}
      </span>
    </Box>
  );
}

/** A row for something that is no setting: its plain name, a hint by id if it has one, and its value, read-only (rule 5). `code`: named as a key. `changed`: marked as a setting's edit is. */
export function PlainRow({ name, tip, fill, code = false, changed = false, children, ...data }: { name: string; tip?: string; fill?: Record<string, string>; code?: boolean; changed?: boolean; children: ReactNode } & { [data: `data-${string}`]: string | undefined }) {
  return (
    <div className={`field${changed ? " changed" : ""}`} {...data}>
      <FieldKey plain={!code} name={name}>
        <Help tip={tip} fill={fill} about={name} />
        {changed && <span className="visually-hidden"> changed</span>}
      </FieldKey>
      <div className="field-value">{children}</div>
    </div>
  );
}

/** A value as read-only text: "15 min", "on", "Not set". */
function shownValue(field: Field, value: unknown): string {
  if (value === null || value === undefined) return NOT_SET;
  if (field.shape === "switch") return value === true ? "on" : "off";
  if (field.shape === "choice" && typeof value === "string") return choiceWords(value, field);
  const unit = unitOf(field);
  return unit ? unitWords(String(value), fittingUnit(String(value), unit)) : String(value);
}

/** A pinned value as text, where it has one: a plain value, or a list of them. A switch stays a switch, disabled. */
function pinnedText(field: Field, value: unknown): string | undefined {
  if (field.shape === "switch") return undefined;
  if (simple(field)) return shownValue(field, value);
  if (field.shape !== "list" || !field.item || !simple(field.item)) return undefined;
  const items = Array.isArray(value) ? value : [];
  const item = field.item;
  return items.length === 0 ? NOT_SET : items.map((entry) => shownValue(item, entry)).join(", ");
}

/** A pinned value on one line, cut with an ellipsis, whole in its title; `copy` adds Copy. */
export function PinnedText({ name, text, copy = false }: { name: string; text: string; copy?: boolean }) {
  const [copied, copyText] = useCopy();
  return (
    <>
      <span className="pinned-value" title={text}>
        {text}
      </span>
      {copy && (
        <button type="button" aria-label={`Copy ${name}`} onClick={() => copyText(() => text)}>
          {copied ?? "Copy"}
        </button>
      )}
    </>
  );
}

function ResetButton(props: { field: Field; value: unknown; disabled: boolean; pinned: boolean; onReset: () => void }) {
  const fallback = props.field.default ?? null;
  return (
    <ResetIconButton disabled={props.disabled || (same(props.value, fallback) && !props.pinned)} onClick={props.onReset} />
  );
}

function Group(props: { field: Field; access: Access; name: string; value: unknown; tip: string; about?: string; states: StateWord[] }) {
  const { field, access, name, value, tip, about, states } = props;
  const unset = value === null || value === undefined;
  const disabled = access.disabled || field.pinned != null;
  const error = access.errorOf(field.key);
  const refusal = error && <FieldError>{error}</FieldError>;
  // Edit opens the keys without drafting anything: the first value typed drafts the group whole.
  const [open, setOpen] = useState(false);
  // Removed, or put back by Cancel: closed again.
  useEffect(() => {
    if (unset) setOpen(false);
  }, [unset]);
  // Unset: one row like any key.
  if (unset && !open) {
    return (
      <div className="field" data-key={field.key}>
        <FieldKey name={name} origin={states.length > 0 && <StateMarks tip={tip} name={name} id={about} states={states} />}>
          {states.length === 0 && <Help tip={tip} about={name} id={about} />}
        </FieldKey>
        <div className="field-value">
          {field.pinned ? <span className="pinned-value">{NOT_SET}</span> : <span className="pill pill-off">{NOT_SET}</span>}
          {field.nullable && !field.pinned && (
            <button type="button" aria-label={`Edit ${name}`} disabled={disabled} onClick={() => setOpen(true)}>
              Edit
            </button>
          )}
          {refusal}
        </div>
      </div>
    );
  }
  const start = unset ? defaults(field) : undefined;
  const under = (key: string) => (key.startsWith(`${field.key}.`) ? key.slice(field.key.length + 1) : undefined);
  // Opened and not yet typed in: the keys read the start, unchanged.
  const inner: Access =
    start === undefined
      ? access
      : {
          ...access,
          read: (key) => {
            const rest = under(key);
            if (rest === undefined) return access.read(key);
            const shown = at(start, rest);
            return { value: shown, original: shown };
          },
          write: (key, next) => {
            const rest = under(key);
            access.write(rest === undefined ? key : field.key, rest === undefined ? next : withAt(start, rest, next));
          },
        };
  const remove = () => {
    setOpen(false);
    if (!unset) access.write(field.key, null);
  };
  return (
    <fieldset className="field-group" data-key={field.key}>
      <legend>
        <span>
          <span className="group-name">{groupWords(lastKey(name))}</span>
          {states.length === 0 && <Help tip={tip} about={name} id={about} />}
        </span>
        {states.length > 0 && <StateMarks tip={tip} name={name} id={about} states={states} />}
        {refusal}
      </legend>
      {field.fields.map((child) => (
        <FieldEditor key={child.key} field={child} access={inner} above={field} />
      ))}
      {access.rows?.(field)}
      {/* After the keys, never where Edit was: a second click there removes nothing. */}
      {field.nullable && !field.pinned && (
        <div className="group-end">
          <AskDelete
            what={name}
            word="Remove"
            onDelete={remove}
            button={(ask) => (
              <button type="button" aria-label={`Remove ${name}`} disabled={disabled} onClick={ask}>
                Remove
              </button>
            )}
          />
        </div>
      )}
    </fieldset>
  );
}

/** The input for one value; `label` names it for a screen reader and is its key, which `errors` takes for a map entry's fields. */
export function Input(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  /** The id of the field's hint, for a screen reader. */
  describedBy?: string;
  errors?: ErrorLookup;
  /** As `Access.fresh`. */
  fresh?: boolean;
  media_paths?: string[];
  /** In a table row, where on or off is a tick (rule 6). */
  inRow?: boolean;
  onChange: (value: unknown) => void;
}) {
  const { field, value, disabled, label, describedBy, errors, onChange } = props;
  switch (field.shape) {
    case "text":
      return <TextInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "integer":
    case "number":
      return <NumberInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "span":
    case "rate":
    case "percent":
    case "frequency": {
      // Every written shape has its unit.
      const unit = unitOf(field) as Unit;
      return (
        <UnitInput
          label={label}
          describedBy={describedBy}
          unit={unit}
          stored={typeof value === "string" ? value : null}
          byDefault={defaultOf(field)}
          placeholder={placeholderOf(field)}
          disabled={disabled}
          onChange={(stored) => onChange(drafted(field, stored ?? ""))}
        />
      );
    }
    case "switch":
      return <Checkbox type={props.inRow ? "inside-table-row" : "switch"} on={value === true} label={label} describedBy={describedBy} disabled={disabled} onChange={onChange} />;
    case "choice":
      return (
        <select aria-label={label} aria-describedby={describedBy} value={typeof value === "string" ? value : ""} disabled={disabled} onChange={(e) => onChange(chosen(e.target.value))}>
          {/* With a default, unset is that default: one choice, not two. */}
          {((field.nullable && field.default == null) || typeof value !== "string") && <option value="">{NOT_SET}</option>}
          {field.choices.map((choice) => (
            <option key={choice} value={choice}>
              {choiceWords(choice, field)}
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
          {!media_paths.includes(id) && <option value={id}>{id === "" ? NOT_SET : id}</option>}
          {media_paths.map((media_path) => (
            <option key={media_path} value={media_path}>
              {media_path}
            </option>
          ))}
        </select>
      );
    }
    case "secret":
      return <SecretInput field={field} value={value} fresh={props.fresh} disabled={disabled} label={label} describedBy={describedBy} onChange={onChange} />;
    case "list":
      return <ListInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} errors={errors} onChange={onChange} />;
    case "map":
      return <MapInput field={field} value={value} disabled={disabled} label={label} describedBy={describedBy} errors={errors} onChange={onChange} />;
    case "group":
      return <ItemEditor field={field} value={value} disabled={disabled} label={label} errors={errors} onChange={onChange} />;
    default:
      return <AnyInput value={value} disabled={disabled} label={label} describedBy={describedBy} errors={errors} onChange={onChange} />;
  }
}

/** What typed `text` drafts: an emptied input follows the default value, if there is one. */
const drafted = (field: Field, text: string) => (text.trim() === "" && defaultOf(field) !== undefined ? undefined : fromText(field, text));

type TypedProps = {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  onChange: (value: unknown) => void;
};

function TextInput({ field, value, disabled, label, describedBy, onChange }: TypedProps) {
  // Emptied by hand and not yet left: it stays empty for the next text.
  const [emptied, setEmptied] = useState(false);
  const text = emptied ? "" : typeof value === "string" ? value : (defaultOf(field) ?? "");
  const placeholder = placeholderOf(field);
  const set = (next: string) => {
    setEmptied(next === "" && defaultOf(field) !== undefined);
    onChange(drafted(field, next));
  };
  // A description is prose: a one-line input cut it.
  const prose = field.key.split(".").at(-1) === "description";
  return prose || text.includes("\n") ? (
    <textarea
      className={prose ? "prose" : undefined}
      aria-label={label}
      aria-describedby={describedBy}
      value={text}
      placeholder={placeholder}
      disabled={disabled}
      rows={Math.min(24, text.split("\n").length + 1)}
      onChange={(e) => set(e.target.value)}
      onBlur={() => setEmptied(false)}
    />
  ) : (
    <input
      type="text"
      className={isLong(field) ? "text-long" : undefined}
      aria-label={label}
      aria-describedby={describedBy}
      value={text}
      placeholder={placeholder}
      pattern={field.pattern ?? undefined}
      disabled={disabled}
      onChange={(e) => set(e.target.value)}
      onBlur={() => setEmptied(false)}
    />
  );
}

function NumberInput(props: TypedProps) {
  const { field, value, onChange } = props;
  const shown = value == null ? (defaultOf(field) ?? "") : String(value);
  const [text, setText] = useState(shown);
  // A value set from outside, by a reset or a reload, replaces what was typed.
  useEffect(() => {
    // Emptied by hand: the default value waits until the input is left.
    if (text.trim() === "" && shown === defaultOf(field)) return;
    if (!same(fromText(field, text), value)) setText(shown);
  }, [value]);
  return (
    <span className="unit-input">
      {/* Text, not number: a number input empties itself on "abc", and that would send null. */}
      <input
        type="text"
        inputMode={field.shape === "integer" ? "numeric" : "decimal"}
        aria-label={props.label}
        aria-describedby={props.describedBy}
        value={text}
        placeholder={placeholderOf(field)}
        disabled={props.disabled}
        onChange={(event) => {
          setText(event.target.value);
          onChange(drafted(field, event.target.value));
        }}
        onBlur={() => text.trim() === "" && setText(shown)}
      />
    </span>
  );
}

/**
 * A number typed bare, its unit after the box: `[ 1.5 ] hrs`, a menu where `unit` has one. It takes and gives the
 * stored form (`1h30m`); empty gives undefined. A value set from outside replaces what was typed.
 */
export function UnitInput(props: {
  label: string;
  stored: string | null | undefined;
  /** The unit of an empty field; a value opens in its own. */
  unit: Unit;
  /** The stored form of the value in force while none is stored: shown as any value is, and back once an emptied field is left. */
  byDefault?: string;
  /** What an empty field with no default value shows. */
  placeholder?: string | null;
  invalid?: boolean;
  disabled?: boolean;
  describedBy?: string;
  autoFocus?: boolean;
  required?: boolean;
  id?: string;
  onChange: (stored: string | undefined) => void;
}) {
  // A typed number keeps the unit picked.
  const held = props.stored || props.byDefault;
  const opening = () => fittingUnit(held || props.placeholder, props.unit);
  const [unit, setUnit] = useState(opening);
  const [text, setText] = useState(shownNumber(held, unit));
  const menu = menuUnits(unit);
  const shownPlaceholder = props.placeholder ? shownNumber(props.placeholder, unit) : "";
  const reopen = () => {
    const next = opening();
    setUnit(next);
    setText(shownNumber(held, next));
  };
  useEffect(() => {
    // An emptied field stands for the default value.
    if ((storedOf(text, unit) ?? props.byDefault) !== (held || undefined)) reopen();
  }, [held]);
  return (
    <span className="unit-input">
      <input
        type="text"
        id={props.id}
        inputMode="decimal"
        aria-label={props.label}
        aria-describedby={props.describedBy}
        aria-invalid={props.invalid || undefined}
        autoFocus={props.autoFocus}
        required={props.required}
        spellCheck={false}
        value={text}
        placeholder={shownPlaceholder || undefined}
        disabled={props.disabled}
        onChange={(event) => {
          setText(event.target.value);
          props.onChange(storedOf(event.target.value, unit));
        }}
        onBlur={() => text.trim() === "" && props.byDefault !== undefined && reopen()}
      />
      {menu.length > 0 ? (
        <select
          className="unit unit-menu"
          aria-label={`${props.label} unit`}
          value={unit.key}
          disabled={props.disabled}
          onChange={(event) => {
            const picked = menu.find((one) => one.key === event.target.value) ?? unit;
            setUnit(picked);
            props.onChange(storedOf(text, picked));
          }}
        >
          {menu.map((one) => (
            <option key={one.key} value={one.key}>
              {wordAfter(one, text || shownPlaceholder)}
            </option>
          ))}
        </select>
      ) : (
        <span className="unit">{wordAfter(unit, text || shownPlaceholder)}</span>
      )}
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

/** A Settings field's `SecretBox`. The setting holds the Secret's name; a typed value waits in the Draft. */
function SecretInput(props: {
  field: Field;
  value: unknown;
  fresh?: boolean;
  disabled: boolean;
  label: string;
  describedBy?: string;
  onChange: (value: unknown) => void;
}) {
  const draft = useDraft();
  const prefix = useContext(SecretPrefix);
  const list = useSecretList();
  const [before, setBefore] = useState<SecretTyping["before"]>();
  // The server's own name is `<prefix><dotted key>`; this matches it only while the label is the key.
  const own = secretName(prefix, props.label);
  // `named`: what the field holds, which emptying forgets. `shown`: the Secret read as set, which a
  // null on a nullable field never is. `name`: where a typed value goes, own when the field holds none.
  const named = typeof props.value === "string" && props.value !== "" ? props.value : null;
  const name = named ?? own;
  const pending = draft.secrets[name];
  const shown = secretNamed(props.value, props.field.nullable, own);
  const isSet = shown !== null && list.status === "ready" && list.value.secrets.some((entry) => entry.name === shown && entry.set);
  const missing = props.fresh && !props.disabled && mustGive(props.field) && list.status === "ready" && !isSet && !pending;
  const [refused, leave] = useRefusal(missing ? REQUIRED : undefined, pending);
  const type = (text: string) => {
    // Emptying a nullable field that names a Secret names none, and the save deletes it.
    if (text === "" && props.field.nullable && named !== null) return clear();
    // `before` counts only while this Draft holds the typed value: a save or Reset ends it.
    const typed = secretTyped({ value: props.value, before: pending === undefined ? undefined : before }, own, text);
    draft.setSecret(typed.name, typed.pending);
    setBefore(typed.field.before);
    // A name that stays is written too: a refusal of this field was about what it holds.
    if (named !== null || !same(typed.field.value, props.value)) props.onChange(typed.field.value);
  };
  function clear() {
    draft.setSecret(name, undefined);
    setBefore(undefined);
    props.onChange(null);
  }
  return (
    <>
      <span className="secret" onBlur={leave}>
        <SecretBox label={props.label} describedBy={props.describedBy} stored={isSet} typed={pending ?? ""} disabled={props.disabled} onType={type} />
      </span>
      {refused && <FieldError>{refused}</FieldError>}
    </>
  );
}

function ListInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  errors?: ErrorLookup;
  onChange: (value: unknown) => void;
}) {
  const saved = Array.isArray(props.value) ? props.value : [];
  const item = props.field.item;
  // The row Enter opened under the last; no part of the value until something is typed, so left empty it refuses nothing.
  const [opened, setOpened] = useState(false);
  const group = useRef<HTMLDivElement>(null);
  const focusLast = () => [...(group.current?.querySelectorAll<HTMLInputElement>(".list-row input") ?? [])].at(-1)?.focus();
  useEffect(() => {
    if (opened) focusLast();
  }, [opened]);
  const items = opened && item ? rowAdded(saved, item) : saved;
  const errorAt = (index: number, key?: string) => props.errors?.errorOf(key ? `${props.label}.${index}.${key}` : `${props.label}.${index}`);
  if (!item || !(scalar(item) || (item.shape === "group" && item.fields.every(scalar)))) {
    return <AnyInput value={props.value} disabled={props.disabled} label={props.label} describedBy={props.describedBy} errors={props.errors} onChange={props.onChange} />;
  }
  const set = (index: number, next: unknown) => {
    if (index === saved.length) setOpened(false);
    props.onChange(rowSet(index === saved.length ? items : saved, index, next));
  };
  const remove = (index: number) => (index === saved.length ? setOpened(false) : props.onChange(rowRemoved(saved, index)));
  const nextRow = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || !(event.target instanceof HTMLInputElement)) return;
    event.preventDefault();
    if (event.target.value.trim() === "") return;
    if (opened) focusLast();
    else setOpened(true);
  };
  // A choice's first option would be a guess (Afrikaans for a language): the person picks it.
  const picked = item.shape === "group" ? item.fields.find((column) => column.shape === "choice" && mustGive(column)) : item.shape === "choice" ? item : undefined;
  const add =
    picked ? (
      <AddBox
        label={`Add to ${props.label}`}
        placeholder="Choose"
        taken={items.flatMap((row) => {
          const entry = picked === item ? row : at(row, picked.key);
          return typeof entry === "string" ? [choiceWords(entry, picked)] : [];
        })}
        choices={picked.choices.map((choice) => choiceWords(choice, picked))}
        onAdd={(words) => {
          const choice = picked.choices.find((one) => choiceWords(one, picked) === words);
          props.onChange([...items, picked === item ? choice : withAt(defaults(item), picked.key, choice)]);
        }}
        className="list-row"
        disabled={props.disabled}
      />
    ) : (
      <ButtonSecondary label={`Add to ${props.label}`} disabled={props.disabled} onClick={() => props.onChange(rowAdded(saved, item))}>Add</ButtonSecondary>
    );
  if (item.shape === "group") {
    return (
      <div className="list-input" role="group" aria-label={props.label} aria-describedby={props.describedBy}>
        <div className="table-scroll">
          <table className="rows">
            {/* Column labels over no row read as a broken table. */}
            {items.length > 0 && (
              <thead>
                <TableRow rowStyle="head">
                  {item.fields.map((column) => (
                    <th key={column.key}>
                      {columnWords(column.key, props.label)}
                      <HelpMark field={column} name={columnWords(column.key, props.label)} under={`${props.label}.`} />
                    </th>
                  ))}
                  <th />
                </TableRow>
              </thead>
            )}
            <tbody>
              {items.map((row, index) => (
                <TableRow rowStyle="plain" key={index}>
                  {item.fields.map((column) => (
                    <td key={column.key}>
                      <Input
                        inRow
                        field={column}
                        value={at(row, column.key)}
                        disabled={props.disabled}
                        label={`${props.label} ${index + 1} ${column.key}`}
                        onChange={(v) => set(index, withAt(row, column.key, v))}
                      />
                      {errorAt(index, column.key) && <FieldError>{errorAt(index, column.key)}</FieldError>}
                    </td>
                  ))}
                  <td className="row-end">
                    <BinButton remove word="Remove" what={rowWords(row, item, props.label, index)} disabled={props.disabled} onDelete={() => remove(index)} />
                    {errorAt(index) && <FieldError>{errorAt(index)}</FieldError>}
                  </td>
                </TableRow>
              ))}
            </tbody>
          </table>
        </div>
        {add}
      </div>
    );
  }
  return (
    <div ref={group} className={`list-input${items.length > 0 ? " has-rows" : ""}`} role="group" aria-label={props.label} aria-describedby={props.describedBy}>
      {items.map((entry, index) => (
        <span key={index} className="list-row" onKeyDown={nextRow}>
          <Input field={item} value={entry} disabled={props.disabled} label={`${props.label} ${index + 1}`} onChange={(v) => set(index, v)} />
          <BinButton remove word="Remove" what={rowWords(entry, item, props.label, index)} disabled={props.disabled} onDelete={() => remove(index)} />
          {errorAt(index) && <FieldError>{errorAt(index)}</FieldError>}
        </span>
      ))}
      {add}
    </div>
  );
}

/** A list's row by what it holds, else by its place: `original from engine.languages`. */
function rowWords(row: unknown, item: Field, list: string, index: number): string {
  const cells = item.shape === "group" ? item.fields.map((field) => [at(row, field.key), field] as const) : [[row, item] as const];
  const named = cells.find(([value]) => typeof value === "string" && value !== "");
  return named ? `${choiceWords(named[0] as string, named[1])} from ${list}` : `row ${index + 1} of ${list}`;
}

function MapInput(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  describedBy?: string;
  errors?: ErrorLookup;
  onChange: (value: unknown) => void;
}) {
  const map = props.value !== null && typeof props.value === "object" && !Array.isArray(props.value) ? (props.value as Record<string, unknown>) : {};
  // As first drawn, so an edit never resizes the others: a longer key scrolls in its box, as in any field.
  const [longest] = useState(() => Math.max(5, ...Object.keys(map).map((key) => key.length)));
  const item = props.field.item;
  if (!item) return <AnyInput value={props.value} disabled={props.disabled} label={props.label} errors={props.errors} onChange={props.onChange} />;
  const entries = Object.entries(map);
  const rename = (from: string, to: string) =>
    props.onChange(Object.fromEntries(entries.map(([key, value]) => [key === from ? to : key, value])));
  return (
    <div
      className={`map-input${item.shape === "choice" ? " of-choices" : ""}`}
      style={{ "--longest-key": longest } as CSSProperties}
      role="group"
      aria-label={props.label}
      aria-describedby={props.describedBy}
    >
      {entries.map(([key, value], index) => {
        // A group entry draws its own fields' refusals.
        const error = item.shape === "group" ? undefined : props.errors?.errorOf(`${props.label}.${key}`);
        return (
          <div key={index} className="map-row">
            <input type="text" className="map-key" aria-label={`${props.label} key ${index + 1}`} value={key} disabled={props.disabled} onChange={(e) => rename(key, e.target.value)} />
            <Input field={item} value={value} disabled={props.disabled} label={`${props.label}.${key}`} errors={props.errors} onChange={(v) => props.onChange({ ...map, [key]: v })} />
            <BinButton
              remove
              word="Remove"
              what={`${props.label}.${key}`}
              disabled={props.disabled}
              onDelete={() => props.onChange(Object.fromEntries(entries.filter(([k]) => k !== key)))}
            />
            {error && <FieldError>{error}</FieldError>}
          </div>
        );
      })}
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
      {/* A refused key with no entry, as a Secret the item needs and has not got, shows under the Add box. */}
      {props.errors
        ?.errorsUnder(props.label)
        .map((error) => ({ ...error, key: error.field.slice(props.label.length + 1) }))
        .filter(({ key }) => !(key.split(".")[0] in map))
        .map(({ key, message }) => (
          <FieldError key={key} field={key}>
            {message}
          </FieldError>
        ))}
    </div>
  );
}

/** A group inside a list row or a map entry: its keys under it, saved with the whole. */
function ItemEditor(props: {
  field: Field;
  value: unknown;
  disabled: boolean;
  label: string;
  errors?: ErrorLookup;
  onChange: (value: unknown) => void;
}) {
  const scope = useContext(HintScope);
  const access: Access = {
    read: (key) => ({ value: at(props.value, key), original: at(props.value, key) }),
    write: (key, v) => props.onChange(withAt(props.value, key, v)),
    errorOf: (key) => props.errors?.errorOf(`${props.label}.${key}`),
    errorsUnder: (key) => props.errors?.errorsUnder(`${props.label}.${key}`) ?? [],
    disabled: props.disabled,
  };
  return (
    <div className="item-editor">
      <HintScope value={`${scope}${props.label}.`}>
        {props.field.fields.map((child) => (
          <FieldEditor key={child.key} field={child} access={access} />
        ))}
      </HintScope>
    </div>
  );
}

/** What no other input can say, as JSON. */
function AnyInput(props: { value: unknown; disabled: boolean; label: string; describedBy?: string; errors?: ErrorLookup; onChange: (value: unknown) => void }) {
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
            afterPress(() => setBad(false));
          } catch {
            afterPress(() => setBad(true));
          }
        }}
      />
      {bad && <FieldError>Not JSON</FieldError>}
      {props.errors?.errorsUnder(props.label).map((error, index) => (
        <FieldError key={index} field={error.field}>
          {error.message}
        </FieldError>
      ))}
    </span>
  );
}

/**
 * The `choices` a typed text offers: those holding it anywhere, any case, in their order.
 */
const choicesMatching = (typed: string, choices: string[]) => {
  const said = typed.trim().toLowerCase();
  return choices.filter((choice) => choice.toLowerCase().includes(said));
};

/** The one of `offered` that `typed` names: an exact label, any case, else the only one offered. */
export function namedChoice<T>(typed: string, offered: T[], labels: (choice: T) => string[]): T | undefined {
  const said = typed.trim().toLowerCase();
  if (!said) return undefined;
  const exact = offered.find((choice) => labels(choice).some((label) => label.toLowerCase() === said));
  return exact ?? (offered.length === 1 ? offered[0] : undefined);
}

/**
 * A new id or key, added by Enter or its button; one empty or in `taken` is not. With `choices`,
 * only one of them, offered as the text narrows them; Enter takes the one left.
 */
function AddBox(props: {
  /** What it adds: the button reads "Add {what}". */
  what?: string;
  label: string;
  placeholder: string;
  taken: string[];
  choices?: string[];
  onAdd: (name: string) => void;
  className?: string;
  inputClass?: string;
  disabled?: boolean;
}) {
  const [text, setText] = useState("");
  const list = useId();
  const untaken = props.choices?.filter((choice) => !props.taken.includes(choice));
  const offered = untaken && choicesMatching(text, untaken);
  const name = offered ? (namedChoice(text, offered, (choice) => [choice]) ?? "") : text.trim();
  const taken = name !== "" && props.taken.includes(name);
  const ok = !props.disabled && name !== "" && !taken;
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
        list={offered ? list : undefined}
        value={text}
        disabled={props.disabled}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          add();
        }}
      />
      {offered && (
        <datalist id={list}>
          {offered.map((choice) => (
            <option key={choice} value={choice} />
          ))}
        </datalist>
      )}
      <ButtonSecondary disabled={!ok} onClick={add}>{props.what ? `Add ${props.what}` : "Add"}</ButtonSecondary>
      {taken && <FieldError aside>Taken</FieldError>}
    </div>
  );
}
