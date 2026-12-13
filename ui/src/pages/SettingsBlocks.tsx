// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { Confirm, useConfirm } from "../confirm";
import { Ago, Empty, ErrorBox, Loading, useLoad, useMediaPaths } from "../common";
import { useLocation } from "../router";
import { AddBox, CLEAR, FieldEditor, SecretNamesUnder, defaults, useDraft, type Access } from "../fields";
import { at, followed, withAt } from "../tree";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import { ScanState, useScanning } from "./OnDisk";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Item,
  MediaPathStatus,
  SaveFieldError,
  SettingsGetOutput,
} from "../types";
import { CONFIG_KIND_LABEL, PLACEMENT_METHOD_WORDS, configKindOne, countOf } from "../words";
import { Tooltip } from "../tooltip";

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

/** An unknown key under no page's prefix is Advanced's. */
const unknownHome = (key: string): SettingsPage => homeOf(key) ?? "advanced";

function unknownOn(unknown: Record<string, string>, page: SettingsPage): string[] {
  return Object.keys(unknown).filter((key) => unknownHome(key) === page);
}

/** The page of each key this build does not know. */
export function useUnknownPages(): SettingsPage[] {
  const loaded = useSettings();
  return loaded.status === "ready" ? Object.keys(loaded.value.unknown).map(unknownHome) : [];
}

/** Every setting homed on `page`, by section, as fields. */
export function SettingValues({ page }: { page: SettingsPage }) {
  return HOMES[page].settings.length === 0 ? null : <Values page={page} />;
}

function Values({ page }: { page: SettingsPage }) {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields, values, origins, unknown } = loaded.value;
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
    pinned: (key) => !!origins[key]?.startsWith("saved ") && !(key in draft.settings),
    errorOf: (key) => draft.errors.find((error) => error.kind == null && error.field === key)?.message,
    shows: (field) => homedOn(field, page),
    note: (field) => <Origin origin={origins[field.key]} />,
  };
  const sections = fields.filter((section) => homedOn(section, page));
  return (
    <>
      <h2 className="section-title">Settings</h2>
      {sections.map((section) => (
        <Fold key={section.key} className="panel settings-form" data={{ "data-section": section.key }} open={sections.length <= 5} title={<code>{section.key}</code>}>
          {section.fields.map((field) => (
            <FieldEditor key={field.key} field={field} access={access} />
          ))}
        </Fold>
      ))}
      <Unknown keys={unknownOn(unknown, page)} unknown={unknown} />
    </>
  );
}

/** Keys the files set that this build does not know; one in the saved settings is removed by a reset. */
function Unknown({ keys, unknown }: { keys: string[]; unknown: Record<string, string> }) {
  const draft = useDraft();
  if (keys.length === 0) return null;
  return (
    <>
      <h2 className="section-title">Unknown</h2>
      <div className="panel">
        <UnknownTable>
          {keys.map((key) => (
            <UnknownRow
              key={key}
              name={key}
              removed={key in draft.settings}
              error={draft.errors.find((e) => e.kind == null && e.field === key)?.message}
              onRemove={unknown[key].startsWith("saved ") ? () => draft.setSetting(key, undefined, null) : undefined}
              onUndo={() => draft.setSetting(key, undefined, undefined)}
            >
              <td>
                <Origin origin={unknown[key]} />
              </td>
            </UnknownRow>
          ))}
        </UnknownTable>
      </div>
    </>
  );
}

function UnknownTable({ children }: { children: ReactNode }) {
  return (
    <div className="table-scroll">
      <table className="unknown-keys">
        <tbody>{children}</tbody>
      </table>
    </div>
  );
}

/** A key this build does not know; `children` are the cells between the key and its actions. */
function UnknownRow(props: { name: string; removed: boolean; error?: string; onRemove?: () => void; onUndo?: () => void; children?: ReactNode }) {
  const { name, removed, error, onRemove, onUndo } = props;
  return (
    <tr data-key={name}>
      <td>
        <code>{name}</code>
        {error && <span className="field-error">{error}</span>}
      </td>
      {props.children}
      <td>
        {removed && <span className="pill pill-trouble">removed</span>}{" "}
        {removed
          ? onUndo && (
              <button type="button" className="link" onClick={onUndo}>
                Undo
              </button>
            )
          : onRemove && (
              <button type="button" className="link" aria-label={`Remove ${name}`} onClick={onRemove}>
                Remove
              </button>
            )}
      </td>
    </tr>
  );
}

/** The Config items of `page`'s kinds, each a set of fields. */
export function ConfigItems({ page }: { page: SettingsPage }) {
  return (
    <>
      {HOMES[page].config.map((kind) => (
        <ConfigKind key={kind} kind={kind} />
      ))}
    </>
  );
}

/** The one Library's kind and id (invariant 1), as Rust `Library::ID` and `refuse_id` hold it. */
const LIBRARY = "library";

const mapping = (value: unknown) =>
  value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : undefined;

/** A built-in item a Config item of the same id would replace, such as a built-in Profile. */
export type Seed = { id: string; item: unknown; label: string };

/**
 * Every item of `kind`, editable, with a way to add one; `summary` goes beside each saved item's name, `extra` under
 * it, `state` beside each one on disk, and then no `ignored` pill. `inForce` is what an unset field holds.
 * `page`: the kind is its page, so its label is the page heading, with `count` and Add beside it, not a second heading.
 */
export function ConfigKind(props: {
  kind: string;
  page?: boolean;
  count?: ReactNode;
  seeds?: Seed[];
  summary?: (id: string) => ReactNode;
  extra?: (id: string) => ReactNode;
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
          <h1>{CONFIG_KIND_LABEL[kind]}</h1>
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
  const seeds = new Map((props.seeds ?? []).map((seed) => [seed.id, seed]));
  const added = Object.values(draft.items)
    .filter((d) => d.kind === kind && !onDisk.has(d.id) && !seeds.has(d.id))
    .map((d) => d.id);
  const ids = [...new Set([...onDisk.keys(), ...seeds.keys(), ...added])];
  const blank = () => {
    const out: Record<string, unknown> = {};
    for (const field of fields) {
      const value = defaults(field);
      if (value !== null || field.required) out[field.key] = value;
    }
    return out;
  };
  const add =
    kind !== LIBRARY ? (
      <AddBox what={one} label={`New ${one} id`} placeholder="id" taken={ids} onAdd={(id) => draft.setItem(kind, id, blank(), undefined)} />
    ) : (
      ids.length === 0 && (
        <div className="toolbar add-item">
          <button type="button" onClick={() => draft.setItem(kind, LIBRARY, blank(), undefined)}>
            Add {one}
          </button>
        </div>
      )
    );
  return (
    <>
      {props.page ? (
        <div className="page-head">
          <h1>{CONFIG_KIND_LABEL[kind]}</h1>
          {props.count}
          {add}
        </div>
      ) : (
        <h2 className="section-title">
          {CONFIG_KIND_LABEL[kind]} <span className="muted">· config/{folder}/</span>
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
          seed={seeds.get(id)}
          open={ids.length === 1}
          summary={onDisk.has(id) || seeds.has(id) ? props.summary?.(id) : undefined}
          extra={onDisk.has(id) || seeds.has(id) ? props.extra?.(id) : undefined}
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
  seed?: Seed;
  summary?: ReactNode;
  extra?: ReactNode;
  state?: ReactNode;
  inForce?: (id: string, item: unknown, field: Field) => ReactNode;
}) {
  const { kind, id, fields, file, seed, inForce } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  // Not on disk: a built-in it would replace, or a new one with nothing to go back to.
  const original = file ? (file.item ?? null) : seed ? seed.item : undefined;
  const item = drafted ? drafted.item : original;
  const removed = drafted !== undefined && drafted.item === null;
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  const access: Access = {
    read: (key) => ({ value: at(item, key), original: at(original, key) }),
    write: (key, value) => draft.setItem(kind, id, withAt(item, key, value), file || seed ? original : undefined),
    pinned: (key) => at(item, key) !== undefined,
    errorOf: (key) => errors.find((error) => error.field === key)?.message,
    // Each Media path is edited in its own panel (`MediaPaths`).
    shows: (field) => !(kind === LIBRARY && field.key === "media_paths"),
    inForce: inForce && ((field) => inForce(id, item, field)),
    media_paths: kind === LIBRARY ? Object.keys(mapping(at(item, "media_paths")) ?? {}) : undefined,
  };
  const remove = () => {
    // A new item is only dropped: null against null leaves no draft.
    draft.setItem(kind, id, null, file ? original : null);
  };
  return (
    <Fold
      className={`panel config-item${drafted ? " changed" : ""}`}
      data={{ "data-item": `${kind}/${id}` }}
      open={props.open || (!file && !seed) || errors.length > 0 || (file?.errors.length ?? 0) > 0 || (file?.unknown.length ?? 0) > 0}
      title={
        <>
          {id}
          {props.summary && <span className="fold-summary">{props.summary}</span>}
        </>
      }
      side={
        <span className="muted">
          {file ? (
            <code>
              {props.folder}/{id}.yaml
            </code>
          ) : seed ? (
            seed.label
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
            (file || !seed) && (
              <button type="button" className="link" aria-label={`Remove ${kind} ${id}`} onClick={remove}>
                Remove
              </button>
            )
          )}
        </span>
      }
    >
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
      {!removed && file && file.unknown.length > 0 && (
        <UnknownFields keys={file.unknown} item={item} original={drafted ? drafted.original : original} change={(next) => draft.setItem(kind, id, next, original)} />
      )}
      {!removed && (file?.item !== null || drafted) && (
        <SecretNamesUnder value={`${kind}.${id}.`}>
          {fields.map((field) => (
            <FieldEditor key={field.key} field={field} access={access} />
          ))}
        </SecretNamesUnder>
      )}
      {!removed && file && file.item === null && !drafted && <p className="trouble">not valid YAML</p>}
      {props.extra}
    </Fold>
  );
}

/** Keys an item's file has that its kind does not. */
function UnknownFields(props: { keys: string[]; item: unknown; original: unknown; change: (item: unknown) => void }) {
  const { keys, item, original, change } = props;
  return (
    <>
      <h3>Unknown</h3>
      <UnknownTable>
        {keys.map((key) => {
          const now = followed(original, item, key);
          if (now === undefined) return <UnknownRow key={key} name={key} removed />;
          // No Undo once the key's parent is gone: it would rebuild half a list item.
          const parent = at(item, now.slice(0, Math.max(now.lastIndexOf("."), 0)));
          return (
            <UnknownRow
              key={key}
              name={key}
              removed={at(item, now) === undefined}
              onRemove={() => change(withAt(item, now, undefined))}
              onUndo={parent !== null && typeof parent === "object" ? () => change(withAt(item, now, at(original, key))) : undefined}
            />
          );
        })}
      </UnknownTable>
    </>
  );
}

/** The one place each Media path is edited: its fields from the Library item, its probe and its scan. */
export function MediaPaths() {
  const loaded = useMediaPaths();
  const list = useLoad("config_list:library", () => call<ConfigListOutput>("config_list", { kind: "library" }), configApplied);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  const running = useScanning();
  const shown = useLocation().query.get("media_path");
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const file = list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY);
    const original = file?.item ?? undefined;
    const drafted = draft.items[`${LIBRARY}/${LIBRARY}`];
    const item = drafted ? drafted.item : original;
    const media_paths = mapping(at(item, "media_paths"));
    const was = mapping(at(original, "media_paths")) ?? {};
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const statuses = loaded.value.media_paths;
    const ids = [...new Set([...Object.keys(statuses), ...Object.keys(was), ...Object.keys(media_paths ?? {})])];
    const errors = draft.errors.filter((error) => error.kind === LIBRARY && error.id === LIBRARY);
    const setMediaPath = (id: string, media_path: unknown) => {
      const next = { ...media_paths };
      if (media_path === undefined) delete next[id];
      else next[id] = media_path;
      draft.setItem(LIBRARY, LIBRARY, { ...mapping(item), media_paths: next }, file ? original : undefined);
    };
    const whole = errors.filter((error) => error.field === "media_paths");
    return (
      <>
        {whole.map((error, index) => (
          <p key={index} className="field-error">
            {error.message}
          </p>
        ))}
        <div className="media-paths">
          {ids.map((id) => (
            <MediaPathPanel
              key={id}
              id={id}
              status={statuses[id]}
              field={media_paths && mediaPathField}
              value={media_paths?.[id]}
              was={was[id]}
              errors={errors.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`))}
              onChange={(media_path) => setMediaPath(id, media_path)}
              scanning={!!running[id]}
              shown={shown === id}
            />
          ))}
        </div>
        {media_paths && mediaPathField && (
          <AddBox what="Media path" label="New Media path id" placeholder="id" taken={ids} onAdd={(id) => setMediaPath(id, defaults(mediaPathField))} />
        )}
      </>
    );
  };
  return (
    <>
      <h2 className="section-title">Places on disk</h2>
      {body()}
    </>
  );
}

function MediaPathPanel(props: {
  id: string;
  /** Absent for a Media path not saved yet. */
  status?: MediaPathStatus;
  /** A Media path's Field; absent while the Library item cannot be edited here. */
  field?: Field;
  value: unknown;
  was: unknown;
  errors: SaveFieldError[];
  onChange: (media_path: unknown) => void;
  scanning: boolean;
  shown: boolean;
}) {
  const { id, status, field, value, was, errors, onChange, scanning, shown } = props;
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (shown) panel.current?.scrollIntoView({ block: "start" });
  }, [shown]);
  const removed = was !== undefined && value === undefined;
  const added = was === undefined && value !== undefined;
  const confirm = useConfirm();
  const held = status && status.held.files > 0 ? status.held : undefined;
  // The server gives no effective methods only to a Media path its probe found read-only.
  const readOnly = status ? status.effective_methods.length === 0 : false;
  const probe = status?.probe;
  const fromConfig = status?.storage.filesystem != null;
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  const known = status && !readOnly && (fromConfig || probe?.found != null);
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(was, key) }),
    write: (key, next) => onChange(withAt(value, key, next)),
    pinned: (key) => at(value, key) !== undefined,
    errorOf: (key) => errors.find((error) => error.field === `media_paths.${id}.${key}`)?.message,
    note: (shown) => {
      if (shown.key !== "storage.filesystem") return null;
      const checked = probe?.found ? (
        <span className="muted">
          {probe.found.filesystem} · checked <Ago at={probe.probed_at} />
        </span>
      ) : probe?.error ? (
        <span className="trouble">
          Check failed <Ago at={probe.probed_at} />: {probe.error}
        </span>
      ) : null;
      const methods = known ? (
        <span className="muted">{status.effective_methods.map((method) => PLACEMENT_METHOD_WORDS[method]).join("; then ")}</span>
      ) : null;
      if (!checked || !methods) return checked ?? methods;
      return (
        <>
          {checked} · {methods}
        </>
      );
    },
  };
  return (
    <div className={`panel config-item media-path-panel${removed || added ? " changed" : ""}`} ref={panel} data-media-path={id}>
      <div className="panel-head">
        <h2>{id}</h2>
        <span className="muted">
          {status && (
            <span role="status">
              <ScanState media_path={status} running={scanning} />
            </span>
          )}
          {readOnly && <span className="pill pill-trouble">Read-only</span>}
          {added && <span className="pill pill-wait">new</span>}
          {removed && <span className="pill pill-trouble">removed</span>}
          {field &&
            (removed ? (
              <button type="button" className="link" onClick={() => onChange(was)}>
                Undo
              </button>
            ) : confirm.asking ? (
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
                    onChange(undefined);
                  }}
                >
                  Remove
                </button>
              </Confirm>
            ) : (
              <button
                ref={confirm.opener}
                type="button"
                className="link"
                aria-label={`Remove Media path ${id}`}
                onClick={() => (status ? confirm.ask(true) : onChange(undefined))}
              >
                Remove
              </button>
            ))}
        </span>
      </div>
      {errors
        .filter((error) => error.field === `media_paths.${id}`)
        .map((error, index) => (
          <p key={index} className="field-error">
            {error.message}
          </p>
        ))}
      {field && !removed ? (
        field.fields.map((child) => <FieldEditor key={child.key} field={child} access={access} />)
      ) : (
        status && (
          <dl className="fields">
            <dt>Path</dt>
            <dd>
              <code>{status.path}</code>
            </dd>
          </dl>
        )
      )}
    </div>
  );
}

/** Where a setting's value comes from, its file by name; the full path in a tooltip. */
function Origin({ origin }: { origin: string | undefined }) {
  if (!origin) return null;
  const short = origin.replace(/\S*\/(?=[^/\s]+$)/, "");
  const shown = <span className="muted setting-origin">{short}</span>;
  if (short === origin) return shown;
  return (
    <Tooltip text={origin} clear={CLEAR} focusable>
      {shown}
    </Tooltip>
  );
}
