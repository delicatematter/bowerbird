// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "../api";
import { Confirm, useConfirm } from "../confirm";
import { Empty, ErrorBox, ItemTrouble, Loading, NotFound, PathName, announceChange, toOperationError, useAction, useLibraryConfig, useLoad, useMediaPaths, refusalWords } from "../common";
import { PlacementRules, ruleWords } from "../placement-rule-list";
import { DEFAULT_TAKES, rulesOf } from "../media-path-takes";
import { RULE_KINDS, moved, put, ruleOf, tagSuggestions, type RuleKind } from "../placement-rules";
import { useLocation } from "../router";
import { DraftProvider, FieldEditor, FieldError, FieldKey, HelpMark, type InForce, RequiredMark, SecretNamesUnder, errorLookup, useDraft, useShown, type Access } from "../fields";
import { defaults, same } from "../draft";
import { AddButton, DraftDialog, DraftPage } from "../form";
import { ListHead } from "../page-head";
import { useFocusBack } from "../panel";
import { ReachedState, askRow, useReachTest } from "../reach";
import { TestButton } from "../test-button";
import { at, withAt } from "../tree";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Item,
  JellyfinTestOutput,
  ItemOrigin,
  MediaPathStatus,
  PlacementRule,
  SaveFieldError,
  SettingsGetOutput,
  SettingsSaveOutput,
} from "../types";
import {
  COVERED_LABEL,
  NOT_VALID_YAML,
  PLACEMENT_METHOD_LABEL,
  PLACEMENT_METHOD_WORDS,
  ordinal,
  configItemWords,
  configKindMany,
  configKindOne,
  countOf,
  coveredHelp,
  groupWords,
  kindWord,
  typedName,
} from "../words";
import { Help } from "../help";

export type SettingsPage = keyof typeof HOMES;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";
const saved = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "settings_saved"].includes(change.event.name);

/** The page whose prefix is the longest `key` falls under; the Rust test `settings_homes` holds every key to one. */
export function homeOf(key: string): SettingsPage | undefined {
  let best: { page: SettingsPage; length: number } | undefined;
  for (const [page, home] of Object.entries(HOMES) as [SettingsPage, { settings: string[] }][]) {
    for (const prefix of home.settings) {
      if ((key === prefix || key.startsWith(`${prefix}.`)) && prefix.length > (best?.length ?? -1)) {
        best = { page, length: prefix.length };
      }
    }
  }
  return best?.page;
}

/** The page a Config kind's items are edited on. */
export function kindHome(kind: string): SettingsPage | undefined {
  return (Object.entries(HOMES) as [SettingsPage, { config: string[] }][]).find(([, home]) => home.config.includes(kind))?.[0];
}

/** Whether `field`, or any key under it, is homed on `page`. */
function homedOn(field: Field, page: SettingsPage): boolean {
  if (field.shape === "group" && field.fields.length > 0) return field.fields.some((child) => homedOn(child, page));
  return homeOf(field.key) === page;
}

export const useSettings = () => useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), saved);

export function fieldAt(fields: Field[], key: string): Field | undefined {
  for (const field of fields) {
    if (field.key === key) return field;
    const below = fieldAt(field.fields, key);
    if (below) return below;
  }
  return undefined;
}

/** Every setting homed on `page`, by section, as fields; with `only`, just those keys in that order, in one panel. */
export function SettingValues({ page, only }: { page: SettingsPage; only?: string[] }) {
  return HOMES[page].settings.length === 0 ? null : <Values page={page} only={only} />;
}

function Values({ page, only }: { page: SettingsPage; only?: string[] }) {
  const loaded = useSettings();
  const draft = useDraft();
  // `?key=serve.mode` lands on that field, as Compare's Go Active does.
  const landing = useLocation().query.get("key");
  const ready = loaded.status === "ready";
  useEffect(() => {
    if (!ready || !landing) return;
    const field = document.querySelector(`[data-key="${CSS.escape(landing)}"]`);
    field?.scrollIntoView({ block: "center" });
    field?.querySelector<HTMLElement>("input, select, button")?.focus({ preventScroll: true });
  }, [ready, landing]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields, values, origins } = loaded.value;
  const read = (key: string) => {
    const original = at(values, key);
    const above = Object.keys(draft.settings).find((k) => key === k || key.startsWith(`${k}.`));
    if (above === undefined) return { value: original, original };
    return { value: at(draft.settings[above], key.slice(above.length + 1)), original };
  };
  const access: Access = {
    read,
    // A key with no origin holds its default, so a reset of it is no change.
    write: (key, value) => draft.setSetting(key, value, value === undefined && !origins[key] ? undefined : at(values, key)),
    pinned: (key) => !!origins[key]?.startsWith("file ") && !(key in draft.settings),
    ...errorLookup(draft.errors.filter((error) => error.kind == null)),
    shows: (field) => homedOn(field, page),
    origin: (key) => origins[key] ?? null,
  };
  if (only) {
    return (
      <div className="panel settings-form">
        {only.flatMap((key) => {
          const field = fieldAt(fields, key);
          return field ? [<FieldEditor key={key} field={field} access={access} />] : [];
        })}
      </div>
    );
  }
  const sections = fields.filter((section) => homedOn(section, page));
  return (
    <>
      {sections.map((section) => (
        <Fold
          key={section.key}
          className="panel settings-form"
          data={{ "data-section": section.key }}
          open={sections.length <= 5 || !!landing?.startsWith(`${section.key}.`)}
          refused={draft.errors.some((error) => error.kind == null && (error.field === section.key || error.field.startsWith(`${section.key}.`)))}
          title={<span className="group-name">{groupWords(section.key)}</span>}
        >
          {section.fields.map((field) => (
            <FieldEditor key={field.key} field={field} access={access} />
          ))}
        </Fold>
      ))}
    </>
  );
}

/** The Config items of `page`'s kinds: the one Library item as its fields, every other kind as rows. */
export function ConfigItems({ page }: { page: SettingsPage }) {
  return (
    <>
      {HOMES[page].config.map((kind) => (kind === LIBRARY ? <LibraryItem key={kind} /> : <ConfigList key={kind} kind={kind} />))}
    </>
  );
}

/** The one Library's kind and id (invariant 1), as Rust `Library::ID` and `refuse_id` hold it. */
const LIBRARY = "library";

/** The Library's default Media path for each Kind (#2127). */
const DEFAULT_KEYS = ["default_for_films", "default_for_shows"];

const mapping = (value: unknown) =>
  value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : undefined;

/** The Library item's `media_paths`, in order. */
const mediaPathList = (value: unknown) =>
  Array.isArray(value) ? (value.filter((entry) => mapping(entry) !== undefined) as Record<string, unknown>[]) : undefined;

const idOf = (mediaPath: unknown) => {
  const id = at(mediaPath, "id");
  return typeof id === "string" ? id : "";
};

/**
 * A built-in item a Config item of the same id would replace, such as a built-in Profile. `defaults`: what it holds
 * that a save over it leaves out, each read as its Field's default until then. Not `Access.inForce`: that draws
 * only for groups, and `description` is a scalar.
 */
export type Seed = { id: string; item: unknown; defaults?: Record<string, unknown> };

const seededFields = (fields: Field[], seed?: Seed) =>
  fields.map((field) => (seed?.defaults?.[field.key] != null ? { ...field, default: seed.defaults[field.key] } : field));

/** A new item of `fields`: only the keys it needs. The rest follow their defaults, and read so (#2008). */
function blank(fields: Field[]): Record<string, unknown> {
  return Object.fromEntries(fields.filter((field) => field.required).map((field) => [field.key, defaults(field)]));
}

/** Config items saved at once, without the page's Draft; a refusal throws its words. */
export async function saveItems(config: { kind: string; id: string; item: unknown }[]): Promise<void> {
  const saved = await call<SettingsSaveOutput>("settings_save", { values: {}, reset: [], config, secrets: {} });
  if (saved.errors.length > 0) {
    throw new ApiError({ kind: "invalid_input", message: saved.errors.map((error) => error.message).join("; ") });
  }
}

/** The one Library item's fields; never removed whole (#1854). */
function LibraryItem() {
  const kind = LIBRARY;
  const list = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  if (list.status === "failed") return <ErrorBox error={list.error} />;
  if (schema.status === "failed") return <ErrorBox error={schema.error} />;
  if (list.status !== "ready" || schema.status !== "ready") return <Loading />;
  const file = list.value.kinds[0]?.items.find((item) => item.id === LIBRARY);
  if (!file && !draft.items[`${kind}/${LIBRARY}`]) return null;
  const changed = draft.items[`${kind}/${LIBRARY}`] !== undefined;
  return (
    <div className={`panel config-item${changed ? " changed" : ""}`} data-item={`${kind}/${LIBRARY}`}>
      <ItemFields kind={kind} id={LIBRARY} fields={schema.value.fields[kind] ?? []} file={file} />
    </div>
  );
}

/** A panel whose body its heading shows and hides; edits stay in the Draft while hidden. */
function Fold(props: {
  className: string;
  data: Record<string, string>;
  open: boolean;
  /** A save refused a key inside: it opens, so the refusal shows and Save stops at it. */
  refused?: boolean;
  title: ReactNode;
  side?: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(props.open);
  const [refused, setRefused] = useState(false);
  // Set while drawing, so the refusal is on the page when the save looks for it.
  if (!!props.refused !== refused) {
    setRefused(!!props.refused);
    if (props.refused) setOpen(true);
  }
  return (
    <div className={props.className} {...props.data}>
      <div className="panel-head">
        <h2>
          <button type="button" className="link fold" aria-expanded={open} onClick={() => setOpen(!open)}>
            <span className="caret" aria-hidden="true" />
            {props.title}
          </button>
        </h2>
        {props.side}
      </div>
      {open && props.children}
    </div>
  );
}

/**
 * How a Config item's fields read and write it in the nearest Draft. `item` is as edited; `errors` what the last save
 * refused of it. `seed`: a built-in it would replace.
 */
export function useItemAccess(props: { kind: string; id: string; file?: Item; seed?: Seed; inForce?: (item: unknown, field: Field) => InForce | undefined; input?: Access["input"] }) {
  const { kind, id, file, seed, inForce, input } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  // Not on disk: a built-in it would replace, or a new one with nothing to go back to.
  const original = file ? (file.item ?? null) : seed ? seed.item : undefined;
  const item = drafted ? drafted.item : original;
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  const replace = (next: unknown) => draft.setItem(kind, id, next, file || seed ? original : undefined);
  const access: Access = {
    // A new item has nothing to differ from: none of its fields reads as changed.
    read: (key) => ({ value: at(item, key), original: at(original === undefined ? item : original, key) }),
    write: (key, value) => replace(withAt(item, key, value)),
    pinned: (key) => at(item, key) !== undefined,
    ...errorLookup(errors),
    // Each Media path is edited in its own dialog (`MediaPaths`).
    shows: (field) => !(kind === LIBRARY && field.key === "media_paths"),
    inForce: inForce && ((field) => inForce(item, field)),
    input,
    media_paths: kind === LIBRARY ? (mediaPathList(at(item, "media_paths")) ?? []).map(idOf) : undefined,
  };
  return { access, item, original, drafted, errors, replace };
}

/** What refused a Config item, on disk or in the last save, that no field of `fields` shows beside it. */
export function ItemErrors({ file, errors, fields }: { file?: Item; errors: SaveFieldError[]; fields: Field[] }) {
  const unplaced = errors.filter((error) => !fields.some((field) => error.field === field.key || error.field.startsWith(`${field.key}.`)));
  return (
    <>
      {[...(file?.errors ?? []), ...unplaced].map((error, index) => (
        <FieldError key={index} field={error.field}>
          {error.message}
        </FieldError>
      ))}
    </>
  );
}

/** One Config item's fields in the nearest Draft, with what refused it, on disk or in the last save. */
function ItemFields(props: { kind: string; id: string; fields: Field[]; file?: Item; seed?: Seed; input?: Access["input"] }) {
  const { kind, id, file } = props;
  const { access, drafted, errors } = useItemAccess(props);
  // Once on disk the file is in force, not the built-in.
  const fields = file ? props.fields : seededFields(props.fields, props.seed);
  return (
    <>
      <ItemErrors file={file} errors={errors} fields={fields.filter((field) => access.shows?.(field) ?? true)} />
      {(file?.item !== null || drafted) && (
        <SecretNamesUnder value={`${kind}.${id}.`}>
          {fields.map((field) => (
            <FieldEditor key={field.key} field={field} access={access} />
          ))}
        </SecretNamesUnder>
      )}
      {file && file.item === null && !drafted && <p className="trouble">{NOT_VALID_YAML}</p>}
    </>
  );
}

/** Every item of `kind` as a row, Add at the head; the form opens in a dialog. */
export function ConfigList({ kind }: { kind: string }) {
  const list = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  const [open, setOpen] = useState<{ id?: string }>();
  // Each save draws the Jellyfin rows anew, so they test once more.
  const [saves, setSaves] = useState(0);
  const one = configKindOne(kind) ?? kind;
  const many = configKindMany(kind) ?? kind;
  const head = <ListHead title={many} add={<AddButton thing={one} onClick={() => setOpen({})} />} />;
  if (list.status !== "ready") {
    return (
      <>
        {head}
        {list.status === "failed" ? <ErrorBox error={list.error} /> : <Loading />}
      </>
    );
  }
  const items = list.value.kinds[0]?.items ?? [];
  return (
    <>
      {head}
      {items.length === 0 ? (
        <Empty title={`No ${many}`} />
      ) : kind === JELLYFIN ? (
        <JellyfinRows key={saves} items={items} onEdit={(id) => setOpen({ id })} />
      ) : (
        <table className="list stack config-rows">
          <tbody>
            {items.map((file) => (
              <ConfigRow key={file.id} kind={kind} file={file} onEdit={() => setOpen({ id: file.id })} />
            ))}
          </tbody>
        </table>
      )}
      {open && (
        <ConfigItemForm
          kind={kind}
          id={open.id}
          onSaved={() => setSaves((count) => count + 1)}
          onDone={() => setOpen(undefined)}
        />
      )}
    </>
  );
}

const JELLYFIN = "jellyfin_sink";

/** Jellyfin servers, each with whether it answers: tested when drawn, and by its Test. */
function JellyfinRows(props: { items: Item[]; onEdit: (id: string) => void }) {
  const { answer, testing, failed, test } = useReachTest<JellyfinTestOutput>("jellyfin_test");
  return (
    <>
      <table className="list stack config-rows">
        <thead>
          <tr>
            <th>Name</th>
            <th>State</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {props.items.map((file) => (
            <ConfigRow
              key={file.id}
              kind={JELLYFIN}
              file={file}
              onEdit={() => props.onEdit(file.id)}
              state={<ReachedState reached={answer?.sinks[file.id]} testing={testing} />}
              test={<TestButton name={file.id} label={`Test ${file.id}`} ask={askRow(test, (tested) => tested.sinks[file.id])} />}
            />
          ))}
        </tbody>
      </table>
      {failed && <ErrorBox error={failed} />}
    </>
  );
}

function ConfigRow(props: { kind: string; file: Item; onEdit: () => void; state?: ReactNode; test?: ReactNode }) {
  const { kind, file } = props;
  const id = file.id;
  return (
    <tr data-item={`${kind}/${id}`}>
      <td className="row-name">
        {id}
        <ItemTrouble file={file} />
      </td>
      {props.state !== undefined && (
        <td className="nowrap" data-label="State">
          {props.state}
        </td>
      )}
      <td className="row-actions">
        {props.test}
        <button type="button" aria-label={`Edit ${id}`} onClick={props.onEdit}>
          Edit
        </button>
        <RemoveItem kind={kind} id={id} />
      </td>
    </tr>
  );
}

/** A built-in has `id`, so its file shows Reset, not Remove, whether Config took the file or refused it. */
export const hasBuiltin = (listed: { id: string; origin: ItemOrigin }[], id: string) =>
  listed.some((item) => item.id === id && item.origin !== "added");

/**
 * Remove, confirmed, for a Config item on disk. `reset`: it replaces a built-in item, which a delete brings back.
 */
export function RemoveItem(props: { kind: string; id: string; name?: string; reset?: boolean }) {
  const { kind, id, reset } = props;
  const name = props.name ?? id;
  const verb = reset ? "Reset" : "Remove";
  const confirm = useConfirm();
  const action = useAction();
  return (
    <>
      {confirm.asking ? (
        <Confirm
          as="span"
          action={verb}
          busy={action.pending}
          onConfirm={() => action.run(() => saveItems([{ kind, id, item: null }]), confirm.done)}
          onBack={confirm.back}
        >
          {verb} {name}
          {reset && " to built-in"}?
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" aria-label={`${verb} ${name}`} onClick={() => confirm.ask(true)}>
          {verb}
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/**
 * Add (no `id`) or edit one item of `kind`, in a dialog, or with `back` on its own page, `after` under its Save.
 * `onDone` follows a save nothing refused, and Cancel.
 */
export function ConfigItemForm(props: {
  kind: string;
  id?: string;
  seeds?: Seed[];
  back?: { to: string; label: string };
  /** Words the add form refuses as a name, beside those taken: an address of the kind's pages. */
  reserved?: string[];
  input?: Access["input"];
  onDone: () => void;
  /** Follows a save nothing refused, before `onDone`. */
  onSaved?: () => void;
  /** Drawn on the page only (`back`); a dialog has none. */
  after?: ReactNode;
}) {
  const { onSaved, onDone } = props;
  return (
    <DraftProvider
      onSaved={() => {
        onSaved?.();
        onDone();
      }}
    >
      <ItemForm {...props} />
    </DraftProvider>
  );
}

function ItemForm(props: Parameters<typeof ConfigItemForm>[0]) {
  const { kind, back, onDone } = props;
  const list = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  const [name, setName] = useState("");
  const one = configKindOne(kind) ?? kind;
  const adding = props.id === undefined;
  const id = props.id ?? name;
  const fields = schema.status === "ready" ? (schema.value.fields[kind] ?? []) : undefined;
  const found = list.status === "ready" ? list.value.kinds[0] : undefined;
  const file = adding ? undefined : found?.items.find((item) => item.id === id);
  const seed = adding ? undefined : props.seeds?.find((s) => s.id === id);
  const taken = adding && ((found?.items ?? []).some((item) => item.id === id) || (props.seeds ?? []).some((s) => s.id === id) || !!props.reserved?.includes(id));
  const [shown, leave] = useShown(draft.tried);
  const problem = taken && shown ? "taken" : undefined;
  // Typing its name drafts a new item, each field at its default, so Save can send it with nothing else changed.
  const rename = (typed: string) => {
    const to = typedName(typed);
    setName(to);
    if (to === id || !fields) return;
    const item = draft.items[`${kind}/${id}`]?.item ?? blank(fields);
    draft.setItem(kind, id, null, null);
    draft.setItem(kind, to, item, undefined);
  };
  const failed = list.status === "failed" ? list.error : schema.status === "failed" ? schema.error : undefined;
  // An early return: every hook must stay above it.
  if (back && !adding && list.status === "ready" && !file && !seed) return <NotFound back={back} />;
  const body = failed ? (
    <ErrorBox error={failed} />
  ) : !fields || list.status !== "ready" ? (
    <Loading />
  ) : (
    <>
      {adding && (
        <div className={`field${problem ? " invalid" : ""}`} data-key="id" onBlur={leave}>
          <label className="field-key" htmlFor={`${kind}-new-name`}>
            Name
            <RequiredMark when />
          </label>
          <div className="field-value">
            <input id={`${kind}-new-name`} type="text" autoFocus required value={name} onChange={(event) => rename(event.target.value)} />
            {problem && <FieldError>{problem}</FieldError>}
          </div>
        </div>
      )}
      <ItemFields kind={kind} id={id} fields={fields} file={file} seed={seed} input={props.input} />
    </>
  );
  const drafted = draft.items[`${kind}/${id}`];
  const dirty = adding ? name !== "" || (fields !== undefined && !same(drafted?.item, blank(fields))) : draft.changes > 0;
  const ready = !!fields && id !== "" && !taken;
  const named = configItemWords(kind, id) ?? id;
  const label = adding ? `Add ${one}` : named;
  return back ? (
    <DraftPage title={adding ? label : id} back={back} name={named} submit={adding ? "Add" : "Save"} ready={ready} after={props.after}>
      {body}
    </DraftPage>
  ) : (
    <DraftDialog
      label={label}
      name={named}
      dirty={dirty}
      submit={adding ? "Add" : "Save"}
      ready={ready}
      loading={!failed && (!fields || list.status !== "ready")}
      onClose={onDone}
    >
      {body}
    </DraftDialog>
  );
}

export const MediaPathOrderHelp = () => <Help text="The first with a matching rule takes a new Title" about="Media path order" />;

/** Each Media path as a row, in Config's order, and the one form that adds and edits one. */
export function MediaPaths(props: { titled?: boolean }) {
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  // The page's Draft: unsaved edits of the Library item's own fields.
  const page = useDraft();
  const shown = useLocation().query.get("media_path");
  const [open, setOpen] = useState<{ id?: string }>();
  const [refused, setRefused] = useState<OperationError>();
  // A move or removal shows at once, and the next one builds on it before the save's reload.
  const [sent, setSent] = useState<Record<string, unknown>[]>();
  // Saves go one after another, so a quick second move is not lost to the first.
  const queue = useRef<{ last: Promise<void>; waiting: number }>({ last: Promise.resolve(), waiting: 0 });
  // The row last moved, so its arrow keeps focus after React reorders the rows.
  const [moving, setMoving] = useState<Moving>();
  const savedItem = list.status === "ready" ? list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY) : undefined;
  useEffect(() => {
    if (queue.current.waiting === 0) setSent(undefined);
  }, [list.status === "ready" ? list.value : undefined]);
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  // A page edit of the Library item holds the Media paths of when it began: a save here puts the new ones in it.
  // A save returns after later renders: read the Draft as it is then, and compare against what was saved.
  const latest = useRef(page);
  latest.current = page;
  const rebase = (media_paths: Record<string, unknown>[]) => {
    const drafted = latest.current.items[`${LIBRARY}/${LIBRARY}`];
    const saved = { ...mapping(savedItem?.item), media_paths };
    if (drafted?.item) latest.current.setItem(LIBRARY, LIBRARY, { ...mapping(drafted.item), media_paths }, saved);
  };
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const saved = mediaPathList(at(savedItem?.item, "media_paths"));
    const media_paths = sent ?? saved;
    const statuses = loaded.value.media_paths;
    const ids = [...new Set([...(media_paths ?? []).map(idOf), ...statuses.map((status) => status.media_path_id)])];
    const order = (media_paths ?? []).map(idOf);
    const save = (next: Record<string, unknown>[]) => {
      setSent(next);
      setRefused(undefined);
      const item = { ...mapping(savedItem?.item), media_paths: next };
      queue.current.waiting++;
      queue.current.last = queue.current.last
        .then(() => saveItems([{ kind: LIBRARY, id: LIBRARY, item }]))
        .then(
          () => {
            rebase(next);
            announceChange();
          },
          (error: unknown) => {
            setRefused(toOperationError(error));
            setSent(undefined);
          },
        )
        .finally(() => queue.current.waiting--);
    };
    const move = (id: string, by: -1 | 1) => {
      save(moved(media_paths ?? [], order.indexOf(id), by));
      setMoving((last) => ({ id, by, n: (last?.n ?? 0) + 1 }));
    };
    const rulesIn = (entry: unknown) => (Array.isArray(at(entry, "placement")) ? (at(entry, "placement") as PlacementRule[]) : []);
    // A move or rule edit shows before `media_path_list` re-reads, and its verdict was for the list before.
    const shape = (id: string, rules: PlacementRule[]) => [id, rules.map((rule) => [rule.kind, rule.tags ?? []])];
    const servedAsShown =
      media_paths === undefined ||
      same(
        media_paths.map((entry) => shape(idOf(entry), rulesIn(entry))),
        statuses.map((status) => shape(status.media_path_id, status.placement)),
      );
    // As placed: a move shows here once it is saved and read again (#2205).
    const goesTo = (kind: RuleKind) => statuses.find((status) => status.takes_untagged.includes(kind))?.media_path_id;
    return (
      <>
        {refused && <ErrorBox error={refused} />}
        {ids.length > 0 && (
          <p className="placement-catch-alls">
            {RULE_KINDS.map((kind) => (
              <span key={kind} data-kind={kind}>
                {kindWord(kind)}s →{" "}
                {goesTo(kind) ? <code>{goesTo(kind)}</code> : <span className="pill pill-trouble">none</span>}
              </span>
            ))}
          </p>
        )}
        {ids.length === 0 ? (
          <Empty title="No Media paths" />
        ) : (
          <div className="media-paths-fit">
            <table className="list stack media-paths">
              <thead>
                <tr>
                  <th>Order</th>
                  <th>Name</th>
                  <th>Placement</th>
                  <th>Method</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {ids.map((id) => {
                  const status = statuses.find((s) => s.media_path_id === id);
                  const entry = media_paths?.find((e) => idOf(e) === id);
                  return (
                    <MediaPathRow
                      key={id}
                      id={id}
                      position={order.includes(id) ? order.indexOf(id) + 1 : undefined}
                      path={typeof at(entry, "path") === "string" ? (at(entry, "path") as string) : status?.path}
                      rules={entry ? rulesIn(entry) : (status?.placement ?? [])}
                      up={order.indexOf(id) > 0 ? () => move(id, -1) : undefined}
                      down={order.includes(id) && order.indexOf(id) < order.length - 1 ? () => move(id, 1) : undefined}
                      moved={moving?.id === id ? moving : undefined}
                      onFocused={() => setMoving(undefined)}
                      status={status}
                      coveredBy={servedAsShown ? status?.covered_by : undefined}
                      editable={entry !== undefined && mediaPathField !== undefined}
                      onEdit={() => setOpen({ id })}
                      onRemove={() => save((media_paths ?? []).filter((other) => idOf(other) !== id))}
                      shown={shown === id}
                    />
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        {open && mediaPathField && (
          <MediaPathDialog
            id={open.id}
            field={mediaPathField}
            defaults={(schema.value.fields.library ?? []).filter((child) => DEFAULT_KEYS.includes(child.key))}
            file={savedItem}
            tags={loaded.value.tags}
            onDone={(next) => {
              setOpen(undefined);
              if (!next) return;
              rebase(next);
              // A saved list answers what a refused Remove or move said of the one before.
              setRefused(undefined);
            }}
          />
        )}
      </>
    );
  };
  // An unreadable Library file is fixed on disk, not here.
  const addable = list.status === "ready" && schema.status === "ready" && savedItem?.item !== null;
  return (
    <>
      <ListHead
        // Untitled, the page's own heading names them and carries the mark.
        title={
          props.titled !== false && (
            <>
              Media paths <MediaPathOrderHelp />
            </>
          )
        }
        add={addable && <AddButton thing="Media path" onClick={() => setOpen({})} />}
      />
      {props.titled === false && savedItem?.item === null && <ItemErrors file={savedItem} errors={[]} fields={[]} />}
      {body()}
    </>
  );
}

/** A Media path's move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = { id: string; by: -1 | 1; n: number };

function MediaPathRow(props: {
  id: string;
  /** Its place in the order placing tries, from 1; absent for one not in Config. */
  position?: number;
  path?: string;
  rules: PlacementRule[];
  /** Moves it one place up or down the order; absent at that end. */
  up?: () => void;
  down?: () => void;
  /** Its last move, to keep focus on that arrow; `onFocused` once it has. */
  moved?: Moving;
  onFocused: () => void;
  /** Absent for a Media path not saved yet. */
  status?: MediaPathStatus;
  /** The earlier Media paths taking every Title its rules match; absent while the served order is not the one shown. */
  coveredBy?: string[];
  /** In the Library item, so Edit and Remove change it. */
  editable: boolean;
  onEdit: () => void;
  onRemove: () => void;
  shown: boolean;
}) {
  const { id, status, shown, up, down } = props;
  const row = useRef<HTMLTableRowElement>(null);
  useEffect(() => {
    if (shown) row.current?.scrollIntoView({ block: "start" });
  }, [shown]);
  const upButton = useRef<HTMLButtonElement>(null);
  const downButton = useRef<HTMLButtonElement>(null);
  const atTop = up === undefined;
  const atBottom = down === undefined;
  useEffect(() => {
    if (props.moved === undefined) return;
    // At the end it reached, that arrow is disabled: the other one takes focus.
    const toward = props.moved.by < 0 ? upButton.current : downButton.current;
    const other = props.moved.by < 0 ? downButton.current : upButton.current;
    (toward && !toward.disabled ? toward : other)?.focus();
    props.onFocused();
  }, [props.moved, atTop, atBottom]);
  const confirm = useConfirm();
  const held = status && status.held.files > 0 ? status.held : undefined;
  const removeRefused = status?.remove_refused ?? [];
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const readOnly = status !== undefined && first === undefined;
  const probe = status?.probe;
  const fromConfig = status?.storage.filesystem != null;
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  const known = status && first && (fromConfig || probe?.found != null);
  // Unprobed (always so in Shadow, which writes nothing there) shows nothing: no one can act on it.
  const placement = readOnly ? (
    <span className="pill pill-trouble">Read-only</span>
  ) : known ? (
    PLACEMENT_METHOD_LABEL[first]
  ) : probe?.error ? (
    <span className="trouble">Check failed</span>
  ) : undefined;
  const detail = probe?.error || (known && first ? PLACEMENT_METHOD_WORDS[first] : undefined);
  const placementWord = readOnly ? "Read-only" : known ? PLACEMENT_METHOD_LABEL[first] : "Check failed";
  return (
    <>
      <tr ref={row} data-media-path={id}>
        <td className="move" data-label="Order">
          <span className="position figure">{props.position !== undefined && ordinal(props.position)}</span>
          {props.editable && !(atTop && atBottom) && (
            <span className="arrows">
              <button ref={upButton} type="button" className="link" aria-label={`Move ${id} up`} title="Move up" disabled={atTop} onClick={up}>
                ↑
              </button>
              <button ref={downButton} type="button" className="link" aria-label={`Move ${id} down`} title="Move down" disabled={atBottom} onClick={down}>
                ↓
              </button>
            </span>
          )}
        </td>
        <td className="row-name">
          {id}
          {props.path && <PathName path={props.path} />}
        </td>
        <td data-label="Placement">
          <PlacementRules rules={props.rules} />
          {props.coveredBy && props.coveredBy.length > 0 && (
            <span className="nowrap">
              <span className="pill pill-trouble">{COVERED_LABEL}</span>
              <Help text={coveredHelp(props.coveredBy)} about={`${id} covered`} />
            </span>
          )}
        </td>
        {/* It wraps between words when tight, the mark held to the last one. */}
        <td data-label="Method">
          {/* One span: in a stacked cell each child is a flex item, and the gap doubled the space between words. */}
          {status && placement && (
            <span>
              {typeof placement === "string" && placement.slice(0, placement.lastIndexOf(" ") + 1)}
              <span className="nowrap">
                {typeof placement === "string" ? placement.slice(placement.lastIndexOf(" ") + 1) : placement}
                <Help text={detail || undefined} about={`${placementWord} on ${id}`} />
              </span>
            </span>
          )}
        </td>
        {/* The confirm opens in a row of its own: in this cell it took the path column's width (#2190). */}
        <td className={confirm.asking ? "row-actions asking" : "row-actions"}>
          {props.editable && (
            <>
              <button type="button" aria-label={`Edit Media path ${id}`} onClick={props.onEdit}>
                Edit
              </button>
              <button ref={confirm.opener} type="button" aria-label={`Remove Media path ${id}`} onClick={() => confirm.ask(true)}>
                Remove
              </button>
            </>
          )}
        </td>
      </tr>
      {props.editable && confirm.asking && (
        <tr className="confirm-row">
          <td colSpan={5}>
            <Confirm
              as="span"
              action="Remove"
              refused={removeRefused.length > 0}
              onConfirm={() => {
                confirm.done();
                props.onRemove();
              }}
              onBack={confirm.back}
            >
              {removeRefused.length > 0 ? (
                refusalWords(removeRefused)
              ) : (
                <>
                  Remove {id}?
                  {held && (
                    <>
                      {" "}
                      {countOf(held.titles, "Title")} · {countOf(held.files, "file")} · stays on disk
                    </>
                  )}
                </>
              )}
            </Confirm>
          </td>
        </tr>
      )}
    </>
  );
}

/**
 * Add (no `id`) or edit one Media path: it saves the Library item with it in place, or last when new. `onDone` has
 * the Media paths saved, or nothing on Cancel.
 */
function MediaPathDialog(props: {
  id?: string;
  field: Field;
  /** The Library's `default_for_films` and `default_for_shows`. */
  defaults: Field[];
  file?: Item;
  tags: string[];
  onDone: (saved?: Record<string, unknown>[]) => void;
}) {
  const latest = useRef<Record<string, unknown>[] | undefined>(undefined);
  return (
    <DraftProvider onSaved={() => props.onDone(latest.current)}>
      <MediaPathFields {...props} latest={latest} />
    </DraftProvider>
  );
}

function MediaPathFields(props: Parameters<typeof MediaPathDialog>[0] & { latest: { current?: Record<string, unknown>[] } }) {
  const { field, file } = props;
  const draft = useDraft();
  const adding = props.id === undefined;
  // None saved yet: the first Media path makes the Library item.
  const base = mapping(file?.item) ?? { media_paths: [] };
  const was = mediaPathList(at(base, "media_paths")) ?? [];
  const current = mapping(draft.items[`${LIBRARY}/${LIBRARY}`]?.item) ?? base;
  const drafted = mediaPathList(at(draft.items[`${LIBRARY}/${LIBRARY}`]?.item, "media_paths"));
  const [added, setAdded] = useState<Record<string, unknown>>({ id: "", path: "", placement: rulesOf(DEFAULT_TAKES) });
  const id = adding ? idOf(added) : (props.id ?? "");
  const before = was.find((entry) => idOf(entry) === id);
  const value = adding ? added : (drafted?.find((entry) => idOf(entry) === id) ?? before);
  const listed = (name: unknown) => was.some((entry) => idOf(entry) === name);
  const taken = adding && listed(id);
  const [shown, leave] = useShown(draft.tried);
  const write = (next: Record<string, unknown>) => {
    if (adding) setAdded(next);
    const media_paths = put(was, next);
    props.latest.current = media_paths;
    draft.setItem(LIBRARY, LIBRARY, { ...current, media_paths }, file ? base : undefined);
  };
  const errors = draft.errors.filter((error) => error.kind === LIBRARY && error.id === LIBRARY);
  const own = `media_paths.${id}`;
  const lookup = errorLookup(
    errors.filter((error) => error.field.startsWith(`${own}.`)).map((error) => ({ ...error, field: error.field.slice(own.length + 1) })),
  );
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(adding ? value : before, key) }),
    write: (key, next) => write(withAt(value, key, next) as Record<string, unknown>),
    pinned: (key) => at(value, key) !== undefined,
    ...lookup,
  };
  // A save without both defaults is refused (#2127), so one the Library lacks is picked here, adding or editing (#2144).
  const unset = props.defaults.filter((child) => !listed(at(base, child.key)));
  const library: Access = {
    read: (key) => ({ value: at(current, key), original: at(base, key) }),
    write: (key, next) => draft.setItem(LIBRARY, LIBRARY, withAt(current, key, next) as Record<string, unknown>, file ? base : undefined),
    ...errorLookup(errors),
    media_paths: [...was.map(idOf), ...(id === "" || listed(id) ? [] : [id])],
  };
  const storage = field.fields.find((child) => child.key === "storage");
  const placementField = field.fields.find((child) => child.key === "placement");
  const filesystem = storage?.fields.find((child) => child.key === "storage.filesystem");
  const rules = (Array.isArray(at(value, "placement")) ? at(value, "placement") : []) as PlacementRule[];
  // Every refusal no field here draws, named by its key. Another Media path's path naming this one is the other half
  // of an overlap already under its path, so it is not read twice (#2222, #2485).
  const naming = new RegExp(`Media path ${id.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&")}(?![a-z0-9-])`);
  const half = (error: SaveFieldError) => id !== "" && /^media_paths\.[^.]+\.path$/.test(error.field) && naming.test(error.message);
  const elsewhere = errors.filter(
    (error) => !error.field.startsWith(`${own}.`) && !unset.some((child) => child.key === error.field) && !half(error),
  );
  const nameError = (taken && shown ? "taken" : undefined) ?? lookup.errorOf("id");
  return (
    <DraftDialog
      label={adding ? "Add Media path" : `Media path ${id}`}
      name={id}
      dirty={adding ? !same(added, { id: "", path: "", placement: rulesOf(DEFAULT_TAKES) }) : draft.changes > 0}
      submit={adding ? "Add" : "Save"}
      ready={id !== "" && !taken}
      onClose={() => props.onDone()}
    >
      <ItemErrors errors={elsewhere} fields={[]} />
      {adding && (
        <div className={`field${nameError ? " invalid" : ""}`} data-key="id" onBlur={leave}>
          <FieldKey name="id">
            <RequiredMark when />
            <HelpMark field={field.fields.find((child) => child.key === "id") ?? field} name="id" />
          </FieldKey>
          <div className="field-value">
            <input type="text" aria-label="id" autoFocus required value={id} onChange={(event) => write({ ...added, id: typedName(event.target.value) })} />
            {nameError && <FieldError>{nameError}</FieldError>}
          </div>
        </div>
      )}
      {field.fields
        .filter((child) => child !== storage && child !== placementField && child.key !== "id")
        .map((child) => (
          <FieldEditor key={child.key} field={child} access={access} />
        ))}
      {placementField && (
        <Rules
          id={id}
          field={placementField}
          rules={rules}
          tags={props.tags}
          errors={errors.filter((error) => error.field.startsWith(`${own}.placement`)).map((error) => error.message)}
          onChange={(next) => write(withAt(value, "placement", next) as Record<string, unknown>)}
        />
      )}
      {filesystem && <FieldEditor field={filesystem} access={access} />}
      {unset.map((child) => (
        <FieldEditor key={child.key} field={child} access={library} />
      ))}
    </DraftDialog>
  );
}

/** Placement rules as chips, each removable, and one more addable. */
export function Rules(props: {
  id: string;
  field: Field;
  rules: PlacementRule[];
  tags: string[];
  errors: string[];
  changed?: boolean;
  /** What no rule means, where it is not None. */
  empty?: string;
  onChange: (rules: PlacementRule[]) => void;
}) {
  const { id, field, rules, onChange } = props;
  const [adding, setAdding] = useState(false);
  return (
    <div className={`field${props.changed ? " changed" : ""}${props.errors.length > 0 ? " invalid" : ""}`} data-key={field.key}>
      <FieldKey name={field.key}>
        <HelpMark field={field} name={field.key} />
      </FieldKey>
      <div className="field-value rules">
        {rules.length === 0 && !adding && <span className="muted">{props.empty ?? "None"}</span>}
        {rules.length > 0 && (
          <ul className="rule-list rule-chips">
            {rules.map((rule, index) => (
              <li key={`${index} ${ruleWords(rule)}`} className="tag rule">
                {ruleWords(rule)}
                <button
                  type="button"
                  className="link"
                  aria-label={`Remove the rule ${ruleWords(rule)}`}
                  onClick={() => onChange(rules.filter((_, other) => other !== index))}
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}
        {adding ? (
          <RuleForm
            id={id}
            tags={props.tags}
            onAdd={(rule) => {
              onChange([...rules, rule]);
              setAdding(false);
            }}
            onCancel={() => setAdding(false)}
          />
        ) : (
          <button type="button" className="link" onClick={() => setAdding(true)}>
            + Rule
          </button>
        )}
        {props.errors.map((error) => (
          <FieldError key={error}>
            {error}
          </FieldError>
        ))}
      </div>
    </div>
  );
}

/** A new rule: a Kind, then Tags suggested from those Titles have. Enter adds the rule, not saves the form; Escape drops it alone. */
function RuleForm(props: { id: string; tags: string[]; onAdd: (rule: PlacementRule) => void; onCancel: () => void }) {
  const [kind, setKind] = useState<RuleKind>("film");
  const [typed, setTyped] = useState("");
  const panel = useFocusBack<HTMLDivElement>();
  const list = `rule-tags-${props.id}`;
  return (
    <div
      ref={panel}
      className="rule-form"
      onKeyDown={(event) => {
        if (event.key === "Enter" && !(event.target instanceof HTMLButtonElement)) {
          event.preventDefault();
          props.onAdd(ruleOf(kind, typed));
        } else if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          props.onCancel();
        }
      }}
    >
      <select aria-label="Kind" value={kind} autoFocus onChange={(event) => setKind(event.target.value as RuleKind)}>
        {RULE_KINDS.map((option) => (
          <option key={option} value={option}>
            {kindWord(option)}
          </option>
        ))}
      </select>
      <input aria-label="Tags" placeholder="Tags" list={list} value={typed} onChange={(event) => setTyped(event.target.value)} />
      <datalist id={list}>
        {tagSuggestions(typed, props.tags).map((suggestion) => (
          <option key={suggestion} value={suggestion} />
        ))}
      </datalist>
      {/* Not Add and Cancel: in a dialog those are its own, one row below (#2007). */}
      <button type="button" onClick={() => props.onAdd(ruleOf(kind, typed))}>
        Add rule
      </button>
      <button type="button" className="remove" title="Cancel" aria-label="Cancel rule" onClick={props.onCancel}>
        ×
      </button>
    </div>
  );
}
