// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { Confirm, useConfirm } from "../confirm";
import { Ago, Empty, ErrorBox, Loading, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { MediaPathForm, ruleWords, type NewMediaPath } from "../media-path-form";
import { RULE_KINDS, catchAlls, moved, ruleOf, tagSuggestions, type RuleKind } from "../placement-rules";
import { useLocation } from "../router";
import { AddBox, FieldEditor, HelpMark, SecretNamesUnder, defaults, useDraft, type Access } from "../fields";
import { at, withAt } from "../tree";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import { ScanState, useScanning } from "./OnDisk";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  Item,
  MediaPathStatus,
  PlacementRule,
  SaveFieldError,
  SettingsGetOutput,
} from "../types";
import { CONFIG_KIND_LABEL, PLACEMENT_METHOD_LABEL, PLACEMENT_METHOD_WORDS, configKindOne, countOf, groupWords, holdsLabel, kindWord } from "../words";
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
    shows: (field) => homedOn(field, page),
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

/** The Library item's `media_paths`, in order. */
const mediaPathList = (value: unknown) => (Array.isArray(value) ? value.filter((entry) => mapping(entry) !== undefined) : undefined);

const idOf = (mediaPath: unknown) => {
  const id = at(mediaPath, "id");
  return typeof id === "string" ? id : "";
};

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
      <AddBox what={one} label={`New ${one} name`} placeholder="Name" taken={ids} onAdd={(id) => draft.setItem(kind, id, blank(), undefined)} />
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
    media_paths: kind === LIBRARY ? (mediaPathList(at(item, "media_paths")) ?? []).map(idOf) : undefined,
  };
  const remove = () => {
    // A new item is only dropped: null against null leaves no draft.
    draft.setItem(kind, id, null, file ? original : null);
  };
  return (
    <Fold
      className={`panel config-item${drafted ? " changed" : ""}`}
      data={{ "data-item": `${kind}/${id}` }}
      open={props.open || (!file && !seed) || errors.length > 0 || (file?.errors.length ?? 0) > 0}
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

/** The one place each Media path is edited: its fields from the Library item, its probe and its scan. */
export function MediaPaths() {
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  const running = useScanning();
  const shown = useLocation().query.get("media_path");
  // The panel last moved, so its arrow keeps focus after React reorders the panels.
  const [moving, setMoving] = useState<Moving>();
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const file = list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY);
    const original = file?.item ?? undefined;
    const drafted = draft.items[`${LIBRARY}/${LIBRARY}`];
    const item = drafted ? drafted.item : original;
    const media_paths = mediaPathList(at(item, "media_paths"));
    const was = mediaPathList(at(original, "media_paths")) ?? [];
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const statuses = loaded.value.media_paths;
    // Config's order; one removed in the draft stays in view to undo.
    const ids = [
      ...new Set([...(media_paths ?? []).map(idOf), ...was.map(idOf), ...statuses.map((status) => status.media_path_id)]),
    ];
    const errors = draft.errors.filter((error) => error.kind === LIBRARY && error.id === LIBRARY);
    const setMediaPath = (id: string, media_path: unknown) => {
      const next = [...(media_paths ?? [])];
      const index = next.findIndex((entry) => idOf(entry) === id);
      if (media_path === undefined) {
        if (index >= 0) next.splice(index, 1);
      } else if (index >= 0) {
        next[index] = media_path;
      } else {
        // An undo puts it back where it was; a new one goes first.
        const old = was.findIndex((entry) => idOf(entry) === id);
        next.splice(Math.max(0, Math.min(old, next.length)), 0, media_path);
      }
      const library = { ...mapping(item), media_paths: next };
      draft.setItem(LIBRARY, LIBRARY, library, file ? original : undefined);
    };
    const order = (media_paths ?? []).map(idOf);
    const move = (id: string, by: -1 | 1) => {
      const library = { ...mapping(item), media_paths: moved(media_paths ?? [], order.indexOf(id), by) };
      draft.setItem(LIBRARY, LIBRARY, library, file ? original : undefined);
      setMoving((last) => ({ id, by, n: (last?.n ?? 0) + 1 }));
    };
    const rulesOf = (entry: unknown) => (Array.isArray(at(entry, "placement")) ? (at(entry, "placement") as PlacementRule[]) : []);
    const catchAll = catchAlls(
      media_paths
        ? media_paths.map((entry) => ({ id: idOf(entry), placement: rulesOf(entry) }))
        : statuses.map((status) => ({ id: status.media_path_id, placement: status.placement })),
    );
    const whole = errors.filter((error) => error.field === "media_paths");
    return (
      <>
        {whole.map((error, index) => (
          <p key={index} className="field-error">
            {error.message}
          </p>
        ))}
        {ids.length > 0 && (
          <p className="placement-catch-alls">
            {RULE_KINDS.map((kind) => (
              <span key={kind} data-kind={kind}>
                {holdsLabel(kind)} →{" "}
                {catchAll[kind] ? <code>{catchAll[kind]}</code> : <span className="pill pill-trouble">none</span>}
              </span>
            ))}
          </p>
        )}
        <div className="media-paths">
          {ids.map((id) => (
            <MediaPathPanel
              key={id}
              id={id}
              up={order.indexOf(id) > 0 ? () => move(id, -1) : undefined}
              down={order.includes(id) && order.indexOf(id) < order.length - 1 ? () => move(id, 1) : undefined}
              moved={moving?.id === id ? moving : undefined}
              onFocused={() => setMoving(undefined)}
              tags={loaded.value.tags}
              status={statuses.find((status) => status.media_path_id === id)}
              field={media_paths && mediaPathField}
              value={media_paths?.find((entry) => idOf(entry) === id)}
              was={was.find((entry) => idOf(entry) === id)}
              errors={errors.filter((error) => error.field === `media_paths.${id}` || error.field.startsWith(`media_paths.${id}.`))}
              onChange={(media_path) => setMediaPath(id, media_path)}
              scanning={!!running[id]}
              shown={shown === id}
            />
          ))}
        </div>
        {media_paths && mediaPathField && (
          <MediaPathForm
            key={ids.join(" ")}
            className="media-path-form"
            taken={ids}
            refused={[]}
            onAdd={(media_path: NewMediaPath) => setMediaPath(media_path.id, media_path)}
          />
        )}
      </>
    );
  };
  return (
    <>
      <h2 className="section-title">Media paths</h2>
      {body()}
    </>
  );
}

/** A Media path's move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = { id: string; by: -1 | 1; n: number };

function MediaPathPanel(props: {
  id: string;
  /** Moves it one place up or down the order; absent at that end. */
  up?: () => void;
  down?: () => void;
  /** Its last move, to keep focus on that arrow; `onFocused` once it has. */
  moved?: Moving;
  onFocused: () => void;
  /** What a rule's Tags may name. */
  tags: string[];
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
  const { id, status, field, value, was, errors, onChange, scanning, shown, up, down } = props;
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (shown) panel.current?.scrollIntoView({ block: "start" });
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
  }, [props.moved]);
  const removed = was !== undefined && value === undefined;
  const added = was === undefined && value !== undefined;
  const confirm = useConfirm();
  const held = status && status.held.files > 0 ? status.held : undefined;
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const readOnly = status !== undefined && first === undefined;
  const probe = status?.probe;
  const fromConfig = status?.storage.filesystem != null;
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  const known = status && first && (fromConfig || probe?.found != null);
  const errorOf = (key: string) => errors.find((error) => error.field === `media_paths.${id}.${key}`)?.message;
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(was, key) }),
    write: (key, next) => onChange(withAt(value, key, next)),
    pinned: (key) => at(value, key) !== undefined,
    errorOf,
  };
  const storage = field?.fields.find((child) => child.key === "storage");
  const placementField = field?.fields.find((child) => child.key === "placement");
  const rules = (Array.isArray(at(value ?? was, "placement")) ? at(value ?? was, "placement") : status?.placement ?? []) as PlacementRule[];
  const filesystem = storage?.fields.find((child) => child.key === "storage.filesystem");
  const [storageOpen, setStorageOpen] = useState(at(value, "storage.filesystem") != null);
  const showStorage = storageOpen || errors.some((error) => error.field.startsWith(`media_paths.${id}.storage`));
  const placement = readOnly ? (
    <span className="pill pill-trouble">Read-only</span>
  ) : known ? (
    PLACEMENT_METHOD_LABEL[first]
  ) : probe?.error ? (
    <span className="trouble">Check failed</span>
  ) : (
    "Not checked"
  );
  const detail = (probe || known) && (
    <>
      {probe?.found && (
        <>
          {probe.found.filesystem} · checked <Ago at={probe.probed_at} />
        </>
      )}
      {probe?.error && (
        <>
          Check failed <Ago at={probe.probed_at} />: {probe.error}
        </>
      )}
      {known && (
        <>
          {probe && <br />}
          {status.effective_methods.map((method) => PLACEMENT_METHOD_WORDS[method]).join("; then ")}
        </>
      )}
    </>
  );
  return (
    <div className={`panel config-item media-path-panel${removed || added ? " changed" : ""}`} ref={panel} data-media-path={id}>
      <div className="panel-head">
        {field && !removed && !(atTop && atBottom) && (
          <span className="move">
            <button ref={upButton} type="button" className="link" aria-label={`Move ${id} up`} disabled={atTop} onClick={up}>
              ↑
            </button>
            <button ref={downButton} type="button" className="link" aria-label={`Move ${id} down`} disabled={atBottom} onClick={down}>
              ↓
            </button>
          </span>
        )}
        <h2>{id}</h2>
        <span className="muted">
          {status && (
            <span role="status">
              <ScanState media_path={status} running={scanning} />
            </span>
          )}
          {status && (
            <>
              {filesystem && !removed ? (
                <button type="button" className="link placement" aria-expanded={showStorage} onClick={() => setStorageOpen(!showStorage)}>
                  {placement}
                  <span className="caret" aria-hidden="true" />
                </button>
              ) : (
                <span className="placement">{placement}</span>
              )}
              <Help text={detail || undefined} about={`${id} placement`} />
            </>
          )}
          {added && <span className="pill">new</span>}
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
        <>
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
              errors={errors.filter((error) => error.field.startsWith(`media_paths.${id}.placement`)).map((error) => error.message)}
              onChange={(next) => onChange(withAt(value, "placement", next))}
            />
          )}
          {showStorage && filesystem && <FieldEditor field={filesystem} access={access} />}
        </>
      ) : (
        status && (
          <>
            <dl className="fields">
              <dt>Path</dt>
              <dd>
                <code>{status.path}</code>
              </dd>
            </dl>
            {placementField && <Rules id={id} field={placementField} rules={rules} tags={props.tags} />}
          </>
        )
      )}
    </div>
  );
}

/** A Media path's placement rules, one chip each, in order; with `onChange`, each removable and one more addable. */
function Rules(props: {
  id: string;
  field: Field;
  rules: PlacementRule[];
  tags: string[];
  errors?: string[];
  onChange?: (rules: PlacementRule[]) => void;
}) {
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
                {onChange && (
                  <button
                    type="button"
                    className="link"
                    aria-label={`Remove the rule ${ruleWords(rule)}`}
                    onClick={() => onChange(rules.filter((_, other) => other !== index))}
                  >
                    ×
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
        {onChange &&
          (adding ? (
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
          ))}
        {props.errors?.map((error) => (
          <span key={error} className="field-error">
            {error}
          </span>
        ))}
      </div>
    </div>
  );
}

/** A new rule: a Kind, then Tags suggested from those Titles have. Its own form, so Enter adds the rule, not saves the page. */
function RuleForm(props: { id: string; tags: string[]; onAdd: (rule: PlacementRule) => void; onCancel: () => void }) {
  const [kind, setKind] = useState<RuleKind>("film");
  const [typed, setTyped] = useState("");
  const list = `rule-tags-${props.id}`;
  return (
    <form
      className="rule-form"
      onSubmit={(event) => {
        event.preventDefault();
        props.onAdd(ruleOf(kind, typed));
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") props.onCancel();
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
      <button type="submit">Add</button>
      <button type="button" className="link" onClick={props.onCancel}>
        Cancel
      </button>
    </form>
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
