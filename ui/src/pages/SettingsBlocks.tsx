// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "../api";
import { Confirm, useConfirm } from "../confirm";
import { Empty, ErrorBox, Loading, announceChange, toOperationError, useAction, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { ruleWords } from "../media-path-form";
import { DEFAULT_TAKES, rulesOf } from "../media-path-takes";
import { RULE_KINDS, catchAlls, moved, put, ruleOf, tagSuggestions, type RuleKind } from "../placement-rules";
import { Link, navigate, useLocation } from "../router";
import { AddBox, DraftProvider, FieldEditor, HelpMark, SecretNamesUnder, defaults, same, useDraft, type Access } from "../fields";
import { AddButton, DraftDialog, DraftPage } from "../form";
import { at, withAt } from "../tree";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import { shownNow } from "../shown-when";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Item,
  MediaPathStatus,
  PlacementRule,
  SettingsGetOutput,
  SettingsSaveOutput,
} from "../types";
import {
  PLACEMENT_METHOD_LABEL,
  PLACEMENT_METHOD_WORDS,
  configItemWords,
  configKindMany,
  configKindOne,
  countOf,
  groupWords,
  kindWord,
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

const useSettings = () => useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), saved);

/** Every setting homed on `page`, by section, as fields. */
export function SettingValues({ page }: { page: SettingsPage }) {
  return HOMES[page].settings.length === 0 ? null : <Values page={page} />;
}

function Values({ page }: { page: SettingsPage }) {
  const loaded = useSettings();
  const draft = useDraft();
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
    errorOf: (key) => draft.errors.find((error) => error.kind == null && error.field === key)?.message,
    shows: (field) => homedOn(field, page) && shownNow(field.key, (key) => read(key).value, fields),
    note: (field) => <Origin origin={origins[field.key]} />,
  };
  const sections = fields.filter((section) => homedOn(section, page));
  return (
    <>
      <h2 className="section-title">Settings</h2>
      {sections.map((section) => (
        <Fold key={section.key} className="panel settings-form" data={{ "data-section": section.key }} open={sections.length <= 5} title={<span className="group-name">{groupWords(section.key)}</span>}>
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
      {HOMES[page].config.map((kind) => (kind === LIBRARY ? <ConfigKind key={kind} kind={kind} /> : <ConfigList key={kind} kind={kind} />))}
    </>
  );
}

/** The one Library's kind and id (invariant 1), as Rust `Library::ID` and `refuse_id` hold it. */
const LIBRARY = "library";

const mapping = (value: unknown) =>
  value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : undefined;

/** The Library item's `media_paths`, in order. */
const mediaPathList = (value: unknown) =>
  Array.isArray(value) ? (value.filter((entry) => mapping(entry) !== undefined) as Record<string, unknown>[]) : undefined;

const idOf = (mediaPath: unknown) => {
  const id = at(mediaPath, "id");
  return typeof id === "string" ? id : "";
};

/** A built-in item a Config item of the same id would replace, such as a built-in Profile. */
export type Seed = { id: string; item: unknown; label: string };

/** A new item of `fields`: each key with a default, or one it needs. */
function blank(fields: Field[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const field of fields) {
    const value = defaults(field);
    if (value !== null || field.required) out[field.key] = value;
  }
  return out;
}

/** Config items saved at once, without the page's Draft; a refusal throws its words. */
async function saveItems(config: { kind: string; id: string; item: unknown }[]): Promise<void> {
  const saved = await call<SettingsSaveOutput>("settings_save", { values: {}, reset: [], config, secrets: {} });
  if (saved.errors.length > 0) {
    throw new ApiError({ kind: "invalid_input", message: saved.errors.map((error) => error.message).join("; ") });
  }
}

/**
 * Every item of `kind` as open fields, with a way to add one, for the one Library item and the Trackers tab
 * (#1229: the Tracker list and page replace it there). `state` goes beside each item on disk, and then no `ignored`
 * pill; `inForce` is what an unset field holds. `page`: the kind is its page, so its label is the page heading, with
 * `count` and Add beside it.
 */
export function ConfigKind(props: {
  kind: string;
  page?: boolean;
  count?: ReactNode;
  state?: (id: string) => ReactNode;
  inForce?: (id: string, item: unknown, field: Field) => ReactNode;
}) {
  const { kind } = props;
  const list = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  if (list.status !== "ready" || schema.status !== "ready") {
    const body =
      list.status === "failed" ? <ErrorBox error={list.error} /> : schema.status === "failed" ? <ErrorBox error={schema.error} /> : <Loading />;
    return props.page ? (
      <>
        <div className="page-head">
          <h1>{configKindMany(kind)}</h1>
        </div>
        {body}
      </>
    ) : (
      body
    );
  }
  const fields = schema.value.fields[kind] ?? [];
  const one = configKindOne(kind);
  const found = list.value.kinds[0];
  const folder = found?.folder ?? kind;
  const onDisk = new Map((found?.items ?? []).map((item) => [item.id, item]));
  const added = Object.values(draft.items)
    .filter((d) => d.kind === kind && !onDisk.has(d.id))
    .map((d) => d.id);
  const ids = [...new Set([...onDisk.keys(), ...added])];
  const add =
    kind !== LIBRARY ? (
      <AddBox what={one} label={`New ${one} name`} placeholder="Name" taken={ids} onAdd={(id) => draft.setItem(kind, id, blank(fields), undefined)} />
    ) : (
      ids.length === 0 && (
        <div className="toolbar add-item">
          <button type="button" onClick={() => draft.setItem(kind, LIBRARY, blank(fields), undefined)}>
            Add {one}
          </button>
        </div>
      )
    );
  return (
    <>
      {props.page ? (
        <div className="page-head">
          <h1>{configKindMany(kind)}</h1>
          {props.count}
          {add}
        </div>
      ) : (
        <h2 className="section-title">
          {configKindMany(kind)} <span className="muted">· config/{folder}/</span>
        </h2>
      )}
      {ids.length === 0 && <Empty title="None set up" />}
      {ids.map((id) => (
        <ItemPanel
          key={id}
          kind={kind}
          id={id}
          folder={folder}
          fields={fields}
          file={onDisk.get(id)}
          open={ids.length === 1}
          state={onDisk.has(id) ? props.state?.(id) : undefined}
          inForce={props.inForce}
        />
      ))}
      {!props.page && add}
    </>
  );
}

/** A panel whose body its heading shows and hides; edits stay in the Draft while hidden. */
function Fold(props: {
  className: string;
  data: Record<string, string>;
  open: boolean;
  title: ReactNode;
  side?: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(props.open);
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

function ItemPanel(props: {
  open: boolean;
  kind: string;
  id: string;
  folder: string;
  fields: Field[];
  file?: Item;
  state?: ReactNode;
  inForce?: (id: string, item: unknown, field: Field) => ReactNode;
}) {
  const { kind, id, file } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  const original = file ? (file.item ?? null) : undefined;
  const removed = drafted !== undefined && drafted.item === null;
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  return (
    <Fold
      className={`panel config-item${drafted ? " changed" : ""}`}
      data={{ "data-item": `${kind}/${id}` }}
      open={props.open || !file || errors.length > 0 || (file?.errors.length ?? 0) > 0}
      title={id}
      side={
        <span className="muted">
          {file ? (
            <code>
              {props.folder}/{id}.yaml
            </code>
          ) : (
            "new"
          )}
          {props.state}
          {file && file.errors.length > 0 && !props.state && <span className="pill pill-trouble">ignored</span>}
          {removed && <span className="pill pill-trouble">removed</span>}{" "}
          {removed ? (
            <button type="button" className="link" onClick={() => draft.setItem(kind, id, original, original)}>
              Undo
            </button>
          ) : (
            <button
              type="button"
              className="link"
              aria-label={`Remove ${kind} ${id}`}
              // A new item is only dropped: null against null leaves no draft.
              onClick={() => draft.setItem(kind, id, null, file ? original : null)}
            >
              Remove
            </button>
          )}
        </span>
      }
    >
      {!removed && <ItemFields kind={kind} id={id} fields={props.fields} file={file} inForce={props.inForce} />}
    </Fold>
  );
}

/** One Config item's fields in the nearest Draft, with what refused it, on disk or in the last save. */
function ItemFields(props: {
  kind: string;
  id: string;
  fields: Field[];
  file?: Item;
  seed?: Seed;
  inForce?: (id: string, item: unknown, field: Field) => ReactNode;
}) {
  const { kind, id, fields, file, seed, inForce } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  // Not on disk: a built-in it would replace, or a new one with nothing to go back to.
  const original = file ? (file.item ?? null) : seed ? seed.item : undefined;
  const item = drafted ? drafted.item : original;
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  const access: Access = {
    // A new item has nothing to differ from: none of its fields reads as changed.
    read: (key) => ({ value: at(item, key), original: at(original === undefined ? item : original, key) }),
    write: (key, value) => draft.setItem(kind, id, withAt(item, key, value), file || seed ? original : undefined),
    pinned: (key) => at(item, key) !== undefined,
    errorOf: (key) => errors.find((error) => error.field === key)?.message,
    // Each Media path is edited in its own dialog (`MediaPaths`).
    shows: (field) => !(kind === LIBRARY && field.key === "media_paths"),
    inForce: inForce && ((field) => inForce(id, item, field)),
    media_paths: kind === LIBRARY ? (mediaPathList(at(item, "media_paths")) ?? []).map(idOf) : undefined,
  };
  return (
    <>
      {file && file.errors.length > 0 && (
        <ul className="config-errors">
          {file.errors.map((error, index) => (
            <li key={index}>
              {error.field && <code>{error.field}</code>} {error.message}
            </li>
          ))}
        </ul>
      )}
      {errors
        .filter((error) => !fields.some((field) => error.field === field.key || error.field.startsWith(`${field.key}.`)))
        .map((error, index) => (
          <p key={index} className="field-error">
            {error.field && <code>{error.field}</code>} {error.message}
          </p>
        ))}
      {(file?.item !== null || drafted) && (
        <SecretNamesUnder value={`${kind}.${id}.`}>
          {fields.map((field) => (
            <FieldEditor key={field.key} field={field} access={access} />
          ))}
        </SecretNamesUnder>
      )}
      {file && file.item === null && !drafted && <p className="trouble">not valid YAML</p>}
    </>
  );
}

/**
 * Every item of `kind` as a row, Add at the head. `summary` goes beside each item's name. `page`: the kind is its
 * page, so its label is the page heading. `pageOf`: the form opens on its own page at `pageOf(id)`, `pageOf()` to add,
 * not in a dialog.
 */
export function ConfigList(props: { kind: string; page?: boolean; seeds?: Seed[]; summary?: (id: string) => ReactNode; pageOf?: (id?: string) => string }) {
  const { kind, pageOf } = props;
  const list = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  const [open, setOpen] = useState<{ id?: string }>();
  const one = configKindOne(kind) ?? kind;
  const many = configKindMany(kind) ?? kind;
  const add = <AddButton thing={one} onClick={() => (pageOf ? navigate(pageOf()) : setOpen({}))} />;
  const head = props.page ? (
    <div className="page-head">
      <h1>{many}</h1>
      {add}
    </div>
  ) : (
    <div className="list-head">
      <h2 className="section-title">{many}</h2>
      {add}
    </div>
  );
  if (list.status !== "ready") {
    return (
      <>
        {head}
        {list.status === "failed" ? <ErrorBox error={list.error} /> : <Loading />}
      </>
    );
  }
  const found = list.value.kinds[0];
  const folder = found?.folder ?? kind;
  const onDisk = new Map((found?.items ?? []).map((item) => [item.id, item]));
  const seeds = new Map((props.seeds ?? []).map((seed) => [seed.id, seed]));
  const ids = [...new Set([...onDisk.keys(), ...seeds.keys()])];
  return (
    <>
      {head}
      {ids.length === 0 ? (
        <Empty title={`No ${many}`} />
      ) : (
        <table className="list stack config-rows">
          <tbody>
            {ids.map((id) => (
              <ConfigRow
                key={id}
                kind={kind}
                id={id}
                folder={folder}
                file={onDisk.get(id)}
                seed={seeds.get(id)}
                summary={props.summary && (props.summary(id) ?? null)}
                editTo={pageOf?.(id)}
                onEdit={() => setOpen({ id })}
              />
            ))}
          </tbody>
        </table>
      )}
      {open && <ConfigItemForm kind={kind} id={open.id} seeds={props.seeds} onDone={() => setOpen(undefined)} />}
    </>
  );
}

function ConfigRow(props: {
  kind: string;
  id: string;
  folder: string;
  file?: Item;
  seed?: Seed;
  /** Undefined when the list has no summaries, so no row draws the cell. */
  summary?: ReactNode;
  /** Its page's address; without one, Edit opens a dialog through `onEdit`. */
  editTo?: string;
  onEdit: () => void;
}) {
  const { kind, id, file, seed } = props;
  const confirm = useConfirm();
  const action = useAction();
  const where = file ? (
    <code>
      {props.folder}/{id}.yaml
    </code>
  ) : (
    seed?.label
  );
  return (
    <tr data-item={`${kind}/${id}`}>
      <td className="row-name">{id}</td>
      {props.summary !== undefined && <td>{props.summary}</td>}
      <td className="muted" data-label="File">
        {where}
        {file && file.errors.length > 0 && <span className="pill pill-trouble">{file.item === null ? "not valid YAML" : "ignored"}</span>}
      </td>
      <td className="row-actions">
        {props.editTo ? (
          <Link to={props.editTo} className="button">
            Edit
          </Link>
        ) : (
          <button type="button" aria-label={`Edit ${id}`} onClick={props.onEdit}>
            Edit
          </button>
        )}
        {/* A built-in has no file to remove. */}
        {file &&
          (confirm.asking ? (
            <Confirm as="span" back="Keep" busy={action.pending} onBack={confirm.back}>
              Remove {id}?{" "}
              <button
                type="button"
                className="danger"
                disabled={action.pending}
                onClick={() => action.run(() => saveItems([{ kind, id, item: null }]), confirm.done)}
              >
                Remove
              </button>
            </Confirm>
          ) : (
            <button ref={confirm.opener} type="button" aria-label={`Remove ${id}`} onClick={() => confirm.ask(true)}>
              Remove
            </button>
          ))}
        {action.error && <ErrorBox error={action.error} />}
      </td>
    </tr>
  );
}

/**
 * Add (no `id`) or edit one item of `kind`, in a dialog, or with `back` on its own page; `children` go under its
 * fields. `onDone` follows a save nothing refused, and Cancel.
 */
export function ConfigItemForm(props: {
  kind: string;
  id?: string;
  seeds?: Seed[];
  back?: { to: string; label: string };
  /** Words the add form refuses as a name, beside those taken: an address of the kind's pages. */
  reserved?: string[];
  onDone: () => void;
  children?: ReactNode;
}) {
  return (
    <DraftProvider onSaved={props.onDone}>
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
  const id = props.id ?? name.trim();
  const fields = schema.status === "ready" ? (schema.value.fields[kind] ?? []) : undefined;
  const found = list.status === "ready" ? list.value.kinds[0] : undefined;
  const file = adding ? undefined : found?.items.find((item) => item.id === id);
  const seed = adding ? undefined : props.seeds?.find((s) => s.id === id);
  const taken = adding && ((found?.items ?? []).some((item) => item.id === id) || (props.seeds ?? []).some((s) => s.id === id) || !!props.reserved?.includes(id));
  // Typing its name drafts a new item, each field at its default, so Save can send it with nothing else changed.
  const rename = (typed: string) => {
    const to = typed.trim();
    setName(typed);
    if (to === id || !fields) return;
    const item = draft.items[`${kind}/${id}`]?.item ?? blank(fields);
    draft.setItem(kind, id, null, null);
    draft.setItem(kind, to, item, undefined);
  };
  const failed = list.status === "failed" ? list.error : schema.status === "failed" ? schema.error : undefined;
  const body = failed ? (
    <ErrorBox error={failed} />
  ) : !fields || list.status !== "ready" ? (
    <Loading />
  ) : (
    <>
      {adding && (
        <div className={`field${taken ? " invalid" : ""}`} data-key="id">
          <label className="field-key" htmlFor={`${kind}-new-name`}>
            Name
          </label>
          <div className="field-value">
            <input id={`${kind}-new-name`} type="text" autoFocus required value={name} onChange={(event) => rename(event.target.value)} />
            {taken && <span className="field-error">taken</span>}
          </div>
        </div>
      )}
      <ItemFields kind={kind} id={id} fields={fields} file={file} seed={seed} />
      {props.children}
    </>
  );
  const drafted = draft.items[`${kind}/${id}`];
  const dirty = adding ? name !== "" || (fields !== undefined && !same(drafted?.item, blank(fields))) : draft.changes > 0;
  const ready = !!fields && id !== "" && !taken;
  const label = adding ? `Add ${one}` : configItemWords(kind, id) ?? id;
  return back ? (
    <DraftPage title={adding ? label : id} side={seed && !file && <span className="muted">{seed.label}</span>} back={back} submit={adding ? "Add" : "Save"} ready={ready}>
      {body}
    </DraftPage>
  ) : (
    <DraftDialog label={label} dirty={dirty} submit={adding ? "Add" : "Save"} ready={ready} onClose={onDone}>
      {body}
    </DraftDialog>
  );
}

/** Each Media path as a row, in Config's order, and the one form that adds and edits one. */
export function MediaPaths() {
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
    const catchAll = catchAlls(
      media_paths
        ? media_paths.map((entry) => ({ id: idOf(entry), placement: rulesIn(entry) }))
        : statuses.map((status) => ({ id: status.media_path_id, placement: status.placement })),
    );
    return (
      <>
        {refused && <ErrorBox error={refused} />}
        {ids.length > 0 && (
          <p className="placement-catch-alls">
            {RULE_KINDS.map((kind) => (
              <span key={kind} data-kind={kind}>
                {kindWord(kind)}s →{" "}
                {catchAll[kind] ? <code>{catchAll[kind]}</code> : <span className="pill pill-trouble">none</span>}
              </span>
            ))}
          </p>
        )}
        {ids.length === 0 ? (
          <Empty title="No Media paths" />
        ) : (
          <table className="list stack media-paths">
            <tbody>
              {ids.map((id) => {
                const status = statuses.find((s) => s.media_path_id === id);
                const entry = media_paths?.find((e) => idOf(e) === id);
                return (
                  <MediaPathRow
                    key={id}
                    id={id}
                    path={typeof at(entry, "path") === "string" ? (at(entry, "path") as string) : status?.path}
                    rules={entry ? rulesIn(entry) : (status?.placement ?? [])}
                    up={order.indexOf(id) > 0 ? () => move(id, -1) : undefined}
                    down={order.includes(id) && order.indexOf(id) < order.length - 1 ? () => move(id, 1) : undefined}
                    moved={moving?.id === id ? moving : undefined}
                    onFocused={() => setMoving(undefined)}
                    status={status}
                    editable={entry !== undefined && mediaPathField !== undefined}
                    onEdit={() => setOpen({ id })}
                    onRemove={() => save((media_paths ?? []).filter((other) => idOf(other) !== id))}
                    shown={shown === id}
                  />
                );
              })}
            </tbody>
          </table>
        )}
        {open && mediaPathField && (
          <MediaPathDialog
            id={open.id}
            field={mediaPathField}
            file={savedItem}
            tags={loaded.value.tags}
            onDone={(next) => {
              setOpen(undefined);
              if (next) rebase(next);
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
      <div className="list-head">
        <h2 className="section-title">Media paths</h2>
        {addable && <AddButton thing="Media path" onClick={() => setOpen({})} />}
      </div>
      {body()}
    </>
  );
}

/** A Media path's move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = { id: string; by: -1 | 1; n: number };

function MediaPathRow(props: {
  id: string;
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
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const readOnly = status !== undefined && first === undefined;
  const probe = status?.probe;
  const fromConfig = status?.storage.filesystem != null;
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  const known = status && first && (fromConfig || probe?.found != null);
  const placement = readOnly ? (
    <span className="pill pill-trouble">Read-only</span>
  ) : known ? (
    PLACEMENT_METHOD_LABEL[first]
  ) : probe?.error ? (
    <span className="trouble">Check failed</span>
  ) : (
    "Not checked"
  );
  const detail = probe?.error || (known && first ? PLACEMENT_METHOD_WORDS[first] : undefined);
  return (
    <tr ref={row} data-media-path={id}>
      <td className="move">
        {props.editable && !(atTop && atBottom) && (
          <>
            <button ref={upButton} type="button" className="link" aria-label={`Move ${id} up`} disabled={atTop} onClick={up}>
              ↑
            </button>
            <button ref={downButton} type="button" className="link" aria-label={`Move ${id} down`} disabled={atBottom} onClick={down}>
              ↓
            </button>
          </>
        )}
      </td>
      <td className="row-name">{id}</td>
      <td data-label="path">{props.path && <code className="media-path-path">{props.path}</code>}</td>
      <td data-label="placement">
        <RuleChips rules={props.rules} />
      </td>
      <td className="nowrap" data-label="Method">
        {status && (
          <>
            <span className="placement">{placement}</span>
            <Help text={detail || undefined} about={`${id} placement`} />
          </>
        )}
      </td>
      <td className="row-actions">
        {props.editable &&
          (confirm.asking ? (
            <Confirm as="span" back="Keep" onBack={confirm.back}>
              Remove {id}?
              {held && (
                <>
                  {" "}
                  {countOf(held.titles, "Title")} · {countOf(held.files, "file")} · stays on disk
                </>
              )}{" "}
              <button
                type="button"
                className="danger"
                onClick={() => {
                  confirm.done();
                  props.onRemove();
                }}
              >
                Remove
              </button>
            </Confirm>
          ) : (
            <>
              <button type="button" aria-label={`Edit Media path ${id}`} onClick={props.onEdit}>
                Edit
              </button>
              <button ref={confirm.opener} type="button" aria-label={`Remove Media path ${id}`} onClick={() => confirm.ask(true)}>
                Remove
              </button>
            </>
          ))}
      </td>
    </tr>
  );
}

/**
 * Add (no `id`) or edit one Media path: it saves the Library item with it in place, or first when new. `onDone` has
 * the Media paths saved, or nothing on Cancel.
 */
function MediaPathDialog(props: { id?: string; field: Field; file?: Item; tags: string[]; onDone: (saved?: Record<string, unknown>[]) => void }) {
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
  const drafted = mediaPathList(at(draft.items[`${LIBRARY}/${LIBRARY}`]?.item, "media_paths"));
  const [added, setAdded] = useState<Record<string, unknown>>({ id: "", path: "", placement: rulesOf(DEFAULT_TAKES) });
  const id = adding ? idOf(added) : (props.id ?? "");
  const before = was.find((entry) => idOf(entry) === id);
  const value = adding ? added : (drafted?.find((entry) => idOf(entry) === id) ?? before);
  const taken = adding && was.some((entry) => idOf(entry) === id);
  const write = (next: Record<string, unknown>) => {
    if (adding) setAdded(next);
    const media_paths = put(was, next);
    props.latest.current = media_paths;
    draft.setItem(LIBRARY, LIBRARY, { ...base, media_paths }, file ? base : undefined);
  };
  const errors = draft.errors.filter((error) => error.kind === LIBRARY && error.id === LIBRARY);
  const own = `media_paths.${id}`;
  const errorOf = (key: string) => errors.find((error) => error.field === `${own}.${key}`)?.message;
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(adding ? value : before, key) }),
    write: (key, next) => write(withAt(value, key, next) as Record<string, unknown>),
    pinned: (key) => at(value, key) !== undefined,
    errorOf,
  };
  const storage = field.fields.find((child) => child.key === "storage");
  const placementField = field.fields.find((child) => child.key === "placement");
  const filesystem = storage?.fields.find((child) => child.key === "storage.filesystem");
  const rules = (Array.isArray(at(value, "placement")) ? at(value, "placement") : []) as PlacementRule[];
  const elsewhere = errors.filter((error) => error.field === "" || error.field === "media_paths" || error.field === own);
  const nameError = taken ? "taken" : errorOf("id");
  return (
    <DraftDialog
      label={adding ? "Add Media path" : `Media path ${id}`}
      dirty={adding ? !same(added, { id: "", path: "", placement: rulesOf(DEFAULT_TAKES) }) : draft.changes > 0}
      submit={adding ? "Add" : "Save"}
      ready={id !== "" && !taken}
      onClose={() => props.onDone()}
    >
      {elsewhere.map((error, index) => (
        <p key={index} className="field-error">
          {error.message}
        </p>
      ))}
      {adding && (
        <div className={`field${nameError ? " invalid" : ""}`} data-key="id">
          <span className="field-key">
            <code>id</code>
            <HelpMark field={field.fields.find((child) => child.key === "id") ?? field} name="id" />
          </span>
          <div className="field-value">
            <input type="text" aria-label="id" autoFocus required value={id} onChange={(event) => write({ ...added, id: event.target.value.trim() })} />
            {nameError && <span className="field-error">{nameError}</span>}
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
    </DraftDialog>
  );
}

/** Placement rules as chips, in order. */
function RuleChips({ rules }: { rules: PlacementRule[] }) {
  if (rules.length === 0) return <span className="muted">—</span>;
  return (
    <ul className="tags">
      {rules.map((rule, index) => (
        <li key={`${index} ${ruleWords(rule)}`} className="tag">
          {ruleWords(rule)}
        </li>
      ))}
    </ul>
  );
}

/** A Media path's placement rules as chips, each removable, and one more addable. */
function Rules(props: { id: string; field: Field; rules: PlacementRule[]; tags: string[]; errors: string[]; onChange: (rules: PlacementRule[]) => void }) {
  const { id, field, rules, onChange } = props;
  const [adding, setAdding] = useState(false);
  return (
    <div className="field" data-key="placement">
      <span className="field-key">
        <code>placement</code>
        <HelpMark field={field} name="placement" />
      </span>
      <div className="field-value rules">
        {rules.length === 0 && !adding && <span className="muted">—</span>}
        {rules.length > 0 && (
          <ul className="tags">
            {rules.map((rule, index) => (
              <li key={`${index} ${ruleWords(rule)}`} className="tag">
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
          <span key={error} className="field-error">
            {error}
          </span>
        ))}
      </div>
    </div>
  );
}

/** A new rule: a Kind, then Tags suggested from those Titles have. Enter adds the rule, not saves the form; Escape drops it alone. */
function RuleForm(props: { id: string; tags: string[]; onAdd: (rule: PlacementRule) => void; onCancel: () => void }) {
  const [kind, setKind] = useState<RuleKind>("film");
  const [typed, setTyped] = useState("");
  const list = `rule-tags-${props.id}`;
  return (
    <div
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
      <button type="button" onClick={() => props.onAdd(ruleOf(kind, typed))}>
        Add
      </button>
      <button type="button" className="link" onClick={props.onCancel}>
        Cancel
      </button>
    </div>
  );
}
/** Where a setting's value comes from, its file by name; the full path on hover. */
function Origin({ origin }: { origin: string | undefined }) {
  if (!origin) return null;
  const short = origin.replace(/\S*\/(?=[^/\s]+$)/, "");
  return (
    <span className="muted setting-origin" title={short === origin ? undefined : origin}>
      {short}
    </span>
  );
}
