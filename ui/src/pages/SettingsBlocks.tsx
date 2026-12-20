// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { Fragment, useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "../api";
import { BinButton } from "../bin";
import { Confirm, useConfirm } from "../confirm";
import { Empty, ErrorBox, ItemTrouble, Loading, NotFound, PathName, announceChange, toOperationError, useAction, useLibraryConfig, useLoad, useMediaPaths, refusalWords, When, withCode } from "../common";
import { ruleWords } from "../placement-rule-list";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { RULE_KINDS, defaultKey, kindsWord, movedPast, put, ruleOf, tagSuggestions, type RuleKind } from "../placement-rules";
import { useLocation } from "../router";
import { refusalWords as scanRefusalWords } from "../scan";
import { DraftProvider, FieldEditor, PinnedText, useSecretList, FieldError, FieldKey, HelpMark, type InForce, RequiredMark, SecretNamesUnder, errorLookup, useDraft, useShown, type Access } from "../fields";
import { defaults, same } from "../draft";
import { AddButton, DraftDialog, DraftPage } from "../form";
import { ListHead } from "../page-head";
import { ExplainPanel } from "../explain-placement";
import { useFocusBack } from "../panel";
import { Switch } from "../switch";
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
  MediaPathStatus,
  PlexTestOutput,
  Reached,
  PlacementRule,
  SaveFieldError,
  SessionState,
  SettingsGetOutput,
  SettingsSaveOutput,
  SystemInfoOutput,
  TitleListOutput,
} from "../types";
import {
  CERTIFICATE_WORDS,
  COVERED_LABEL,
  DONE_LABEL,
  EXPLAIN_LABEL,
  FOLDER_STATE_LABEL,
  MEDIA_PATH_PROMISE,
  NOTHING_NEW_LABEL,
  NOT_VALID_YAML,
  PASSWORD_OFF_NEEDS,
  PASSWORD_SIGN_IN,
  passwordOffHelp,
  PLACEMENT_METHOD_LABEL,
  PLACEMENT_METHOD_WORDS,
  PRIMARY_MATCHING,
  PRIMARY_MATCHING_WORDS,
  WARNING_KIND_LABEL,
  ordinal,
  configItemWords,
  configKindMany,
  configKindOne,
  capitalized,
  countOf,
  coveredHelp,
  everyOther,
  groupWords,
  kindWord,
  typedName,
} from "../words";
import { Help } from "../help";
import { session } from "../auth";
import { say } from "../notice";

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

/** Keys and sections a page draws with a block of its own, so the sections leave them out. */
const APART = ["auth.public_url", "auth.lets_encrypt", "matching"];

/** Every setting homed on `page`, by section, as fields; with `only`, just those keys in that order, in one panel. */
export function SettingValues({ page, only }: { page: SettingsPage; only?: string[] }) {
  if (HOMES[page].settings.length === 0) return null;
  return page === "account" ? <SignInValues /> : <Values page={page} only={only} />;
}

/** The Sign-in block reads how this Session was made: only one made through OIDC turns the password off. */
function SignInValues() {
  const signIn = useLoad("session:methods", session, false);
  return <Values page="account" signIn={signIn.status === "ready" ? signIn.value : undefined} />;
}

function Values({ page, only, signIn }: { page: SettingsPage; only?: string[]; signIn?: SessionState }) {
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
  const { fields } = loaded.value;
  const access = settingsAccess(loaded.value, draft, page, signIn);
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
  const sections = fields.filter(
    (section) => !APART.includes(section.key) && homedOn(section, page) && section.fields.some((field) => !APART.includes(field.key) && homedOn(field, page)),
  );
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
          {section.fields.map((field) => (APART.includes(field.key) ? null : <FieldEditor key={field.key} field={field} access={access} />))}
        </Fold>
      ))}
    </>
  );
}

/** How `page`'s fields read and write the draft of the settings. */
function settingsAccess({ values, origins }: SettingsGetOutput, draft: ReturnType<typeof useDraft>, page: SettingsPage, signIn?: SessionState): Access {
  const read = (key: string) => {
    const original = at(values, key);
    const above = Object.keys(draft.settings).find((k) => key === k || key.startsWith(`${k}.`));
    if (above === undefined) return { value: original, original };
    return { value: at(draft.settings[above], key.slice(above.length + 1)), original };
  };
  return {
    read,
    // A key with no origin holds its default, so a reset of it is no change.
    write: (key, value) => draft.setSetting(key, value, value === undefined && !origins[key] ? undefined : at(values, key)),
    pinned: (key) => !!origins[key]?.startsWith("file ") && !(key in draft.settings),
    ...errorLookup(draft.errors.filter((error) => error.kind == null)),
    shows: (field) => homedOn(field, page),
    origin: (key) => origins[key] ?? null,
    rows: (field) => (field.key === "auth.oidc" ? <RedirectUrl publicUrl={read("auth.public_url").value} /> : undefined),
    input: (props) => (props.field.key === PASSWORD_SIGN_IN && !props.disabled && signIn?.oidc && !signIn.by_oidc && props.value !== false ? <PasswordKept provider={signIn.oidc} /> : undefined),
  };
}

/** On, and this Session was made with a password: it cannot turn the password off. */
function PasswordKept({ provider }: { provider: string }) {
  return (
    <>
      <Switch on label={PASSWORD_SIGN_IN} disabled onChange={() => {}} />
      <span className="field-mark">
        <span className="origin-word">{PASSWORD_OFF_NEEDS}</span>
        <Help text={passwordOffHelp(provider)} about={`${PASSWORD_SIGN_IN} ${PASSWORD_OFF_NEEDS}`} />
      </span>
    </>
  );
}

/** The address a person allows at the OIDC provider: the DNS name and `/sign-in`. */
function RedirectUrl({ publicUrl }: { publicUrl: unknown }) {
  const address = typeof publicUrl === "string" && publicUrl !== "" ? `${publicUrl.replace(/\/+$/, "")}/sign-in` : undefined;
  return (
    <div className="field">
      <span className="field-key">Redirect URL</span>
      <div className="field-value">{address ? <PinnedText name="Redirect URL" text={address} copy /> : <span className="muted">Unset</span>}</div>
    </div>
  );
}

/** `auth.public_url` behind a switch, off while unset; OIDC needs it, so it stays on while OIDC is. */
export function DnsName() {
  const loaded = useSettings();
  const draft = useDraft();
  const [asked, setAsked] = useState(false);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const field = fieldAt(loaded.value.fields, "auth.public_url");
  if (!field) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  const value = access.read(field.key).value;
  const on = asked || (typeof value === "string" && value !== "");
  const needed = access.read("auth.oidc").value != null;
  return (
    <div className="panel settings-form">
      <FieldEditor
        field={field}
        access={access}
        check={{
          on,
          disabled: needed && on,
          onChange: (next) => {
            setAsked(next);
            if (!next) access.write(field.key, undefined);
          },
        }}
      />
    </div>
  );
}

/** Advanced's Matching: primary matching, always on, then each `matching` safety net with its switch and explainer (#2917). */
export function Matching() {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const section = fieldAt(loaded.value.fields, "matching");
  if (!section) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  return (
    <>
      <h2 className="section-title">Matching</h2>
      <div className="panel">
        <table className="matching" data-section="matching">
          <tbody>
            <tr>
              <td>
                <Switch on disabled label={PRIMARY_MATCHING} onChange={() => {}} />
              </td>
              <td>{PRIMARY_MATCHING}</td>
              <td>{PRIMARY_MATCHING_WORDS}</td>
            </tr>
            {section.fields.map((field) => {
              const { value, original } = access.read(field.key);
              const on = (value ?? field.default) !== false;
              const changed = on !== ((original ?? field.default) !== false);
              return (
                <tr key={field.key} data-key={field.key} className={changed ? "changed" : undefined}>
                  <td>
                    <Switch on={on} label={field.key} disabled={field.pinned != null} onChange={(next) => access.write(field.key, next)} />
                  </td>
                  <td>
                    <code>{field.key}</code>
                  </td>
                  <td>
                    {field.description?.split("\n\n").map((paragraph, index) => (
                      <p key={index} className={index > 0 ? "muted" : undefined}>
                        {withCode(paragraph)}
                      </p>
                    ))}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}

/** What refreshes Let's Encrypt's state: a save, or a `certificate` run ending. */
const certificateChanged = (change: LiveMessage) =>
  change.kind === "event" && (change.event.name === "settings_saved" || change.event.name === "schedule_ran");

/** `auth.lets_encrypt`, the account email, behind a switch that needs the DNS name; then its state, expiry and failure. */
export function LetsEncrypt() {
  const loaded = useSettings();
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), certificateChanged);
  const draft = useDraft();
  const [asked, setAsked] = useState(false);
  if (loaded.status === "loading" || info.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  const field = fieldAt(loaded.value.fields, "auth.lets_encrypt");
  if (!field) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  const value = access.read(field.key).value;
  const named = access.read("auth.public_url").value;
  const on = asked || (typeof value === "string" && value !== "");
  const { state, expires_at, reason } = info.value.certificate;
  return (
    <div className="panel settings-form">
      <FieldEditor
        field={field}
        access={access}
        check={{
          on,
          disabled: !on && (typeof named !== "string" || named === ""),
          onChange: (next) => {
            setAsked(next);
            if (!next) access.write(field.key, undefined);
          },
        }}
      />
      <dl className="fields" data-key="certificate">
        <dt>Certificate</dt>
        <dd>
          <span className={state === "failed" ? "pill pill-trouble" : state === "off" ? "pill pill-off" : "pill"}>{CERTIFICATE_WORDS[state]}</span>
          {expires_at && <> <When at={expires_at} /></>}
        </dd>
        {reason && (
          <>
            <dt>Reason</dt>
            <dd>{reason}</dd>
          </>
        )}
      </dl>
    </div>
  );
}

/**
 * Where films and shows come from, as one switch over `metadata.films` and `metadata.shows`: on, both through the
 * relay, with its address; off, TMDB for films and TheTVDB, through Skyhook, for shows, with their keys.
 */
export function MetadataSources() {
  const loaded = useSettings();
  const secrets = useSecretList();
  const draft = useDraft();
  if (loaded.status === "loading" || secrets.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (secrets.status === "failed") return <ErrorBox error={secrets.error} />;
  const access = settingsAccess(loaded.value, draft, "metadata");
  const { fields } = loaded.value;
  const named = access.read("tmdb.api_key").value;
  const own = typeof named === "string" && named !== "" ? named : "tmdb.api_key";
  const tmdbMissing = draft.secrets[own] === undefined && !secrets.value.secrets.some((secret) => secret.name === own && secret.set);
  const relayed = (read: "value" | "original") => access.read("metadata.films")[read] === "relay" || access.read("metadata.shows")[read] === "relay";
  const on = relayed("value");
  const changed = on !== relayed("original");
  const show = (key: string, more?: Partial<Field>) => {
    const field = fieldAt(fields, key);
    return field ? <FieldEditor key={key} field={{ ...field, ...more }} access={access} /> : null;
  };
  return (
    <>
      <div className="panel settings-form">
        <div className={`field${changed ? " changed" : ""}`} data-key="relay">
          <FieldKey name="Relay">{changed && <span className="visually-hidden"> changed</span>}</FieldKey>
          <div className="field-value">
            <Switch
              on={on}
              label="Relay"
              onChange={(next) => {
                access.write("metadata.films", next ? "relay" : "tmdb");
                access.write("metadata.shows", next ? "relay" : "skyhook");
              }}
            />
          </div>
        </div>
      </div>
      <div className="panel settings-form">
        {on ? (
          show("relay.address")
        ) : (
          <>
            {/* Films from TMDB read nothing without its key; shows fall back to Skyhook without TheTVDB's. */}
            {show("tmdb.api_key", tmdbMissing ? { required: true, nullable: false } : undefined)}
            {show("tvdb.api_key")}
          </>
        )}
      </div>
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
const DEFAULT_KEYS = RULE_KINDS.map(defaultKey);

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
    // Each Media path is edited in its own dialog, and the Defaults on their cards (`MediaPaths`).
    shows: (field) => !(kind === LIBRARY && (field.key === "media_paths" || DEFAULT_KEYS.includes(field.key))),
    inForce: inForce && ((field) => inForce(item, field)),
    input,
    media_paths: kind === LIBRARY ? (mediaPathList(at(item, "media_paths")) ?? []).map(idOf) : undefined,
  };
  return { access, item, original, drafted, errors, replace };
}

export function MediaPathPromise() {
  return (
    <div className="media-path-promise">
      <strong>{MEDIA_PATH_PROMISE.lead}</strong>
      <p>{MEDIA_PATH_PROMISE.rest}</p>
    </div>
  );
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
/** Why Bowerbird connects to a Jellyfin or Plex server, and what it fetches and keeps: behind the heading's mark. */
const CONNECTION_HELP: Record<string, string> = {
  jellyfin_sink:
    "Bowerbird tells Jellyfin which folders changed after it places, replaces or deletes files, so Jellyfin rescans only those. With Sync watch data on, it also reads what each Jellyfin account played and stores when each film and show was last played, for the Watched column.",
  plex_server:
    "With Sync watch data on, Bowerbird reads what the Plex account behind its X-Plex-Token played and stores when each film and show was last played, for the Watched column.",
};

/** Kinds whose hint sits on their Settings heading (`ConnectionHelp`), so their dialogs draw none. */
const HINT_ON_HEADING = new Set(["jellyfin_sink", "plex_server"]);

const withoutHints = (field: Field): Field => ({ ...field, description: null, fields: field.fields.map(withoutHints) });

function ItemFields(props: { kind: string; id: string; fields: Field[]; file?: Item }) {
  const { kind, id, file } = props;
  const fields = HINT_ON_HEADING.has(kind) ? props.fields.map(withoutHints) : props.fields;
  const { access, drafted, errors } = useItemAccess(props);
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
  // Each save draws the tested rows anew, so they test once more.
  const [saves, setSaves] = useState(0);
  const one = configKindOne(kind) ?? kind;
  const many = configKindMany(kind) ?? kind;
  const empty = list.status === "ready" && (list.value.kinds[0]?.items ?? []).length === 0;
  const help = CONNECTION_HELP[kind];
  const head = <ListHead title={help ? <>{many} <Help text={help} about={many} /></> : many} add={<AddButton thing={one} quiet={empty} onClick={() => setOpen({})} />} />;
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
      ) : kind in TESTS ? (
        <TestedRows key={saves} kind={kind} items={items} onEdit={(id) => setOpen({ id })} />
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

/** The kinds whose rows show whether each server answers, and the test that reads them. */
const TESTS: Record<string, string> = { jellyfin_sink: "jellyfin_test", plex_server: "plex_test" };

type Tested = JellyfinTestOutput | PlexTestOutput;
const answersOf = (tested: Tested): Record<string, Reached | null> => ("sinks" in tested ? tested.sinks : tested.servers);

/** Servers of `kind`, each with whether it answers: tested when drawn, and by its Test. */
function TestedRows(props: { kind: string; items: Item[]; onEdit: (id: string) => void }) {
  const { kind } = props;
  const { answer, testing, failed, test } = useReachTest<Tested>(TESTS[kind]);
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
              kind={kind}
              file={file}
              onEdit={() => props.onEdit(file.id)}
              state={<ReachedState reached={answer && answersOf(answer)[file.id]} testing={testing} />}
              test={<TestButton name={file.id} label={`Test ${file.id}`} ask={askRow(test, (tested) => answersOf(tested)[file.id])} />}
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

/**
 * Remove, confirmed, for a Config item on disk. `reset`: it replaces a built-in item, which a delete brings back.
 * `onDone` follows a removal, as leaving the removed item's own page.
 */
export function RemoveItem(props: { kind: string; id: string; name?: string; reset?: boolean; onDone?: () => void }) {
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
          onConfirm={() =>
            action.run(
              () => saveItems([{ kind, id, item: null }]),
              () => {
                confirm.done();
                props.onDone?.();
              },
            )
          }
          onBack={confirm.back}
        >
          {verb} {name}
          {reset && " to built-in"}?
        </Confirm>
      ) : reset ? (
        <button ref={confirm.opener} type="button" aria-label={`${verb} ${name}`} onClick={() => confirm.ask(true)}>
          {verb}
        </button>
      ) : (
        <BinButton opener={confirm.opener} label={`${verb} ${name}`} onClick={() => confirm.ask(true)} />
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
  back?: { to: string; label: string };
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
  const taken = adding && (found?.items ?? []).some((item) => item.id === id);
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
  if (back && !adding && list.status === "ready" && !file) return <NotFound back={back} />;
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
      <ItemFields kind={kind} id={id} fields={fields} file={file} />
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

const MediaPathOrderHelp = () => <Help text="The first Media path to take a new Title gets it" about="Media path order" />;

/** A Media path as the board draws it. */
type Placed = {
  id: string;
  path?: string;
  rules: PlacementRule[];
  /** Absent for one not saved yet. */
  status?: MediaPathStatus;
  /** In the Library item, so Edit and Remove change it. */
  editable: boolean;
};

/** One Kind's column: the Media paths with a rule for it, in Config's order, then its Default. */
type Column = { kind: string; cards: Placed[]; defaultId?: string; fallback?: Placed };

function columnsOf(kinds: readonly string[], placed: Placed[], item: unknown): Column[] {
  return kinds.map((kind) => {
    const set = at(item, defaultKey(kind));
    const defaultId = typeof set === "string" ? set : undefined;
    const taking = placed.filter((entry) => entry.rules.some((rule) => rule.kind === kind));
    const last = taking.at(-1);
    // The Default's untagged rule, last in its column, says only what the Default card says.
    const folded = last?.id === defaultId && last !== undefined && last.rules.every((rule) => rule.kind !== kind || !rule.tags?.length);
    return { kind, cards: folded ? taking.slice(0, -1) : taking, defaultId, fallback: placed.find((entry) => entry.id === defaultId) };
  });
}

/** A card's or Default card's move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = { id: string; kind: string; by: -1 | 1; n: number };

/**
 * The Media paths as a board: a column per Kind, each its cards in Config's order and its Default last (#2518), then
 * those that take nothing new. The one form adds and edits one.
 */
export function MediaPaths(props: { kinds?: readonly string[] }) {
  const kinds = props.kinds ?? RULE_KINDS;
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  // Explain…'s examples: the Titles last added to the Library.
  const recent = useLoad("title_list/added/3", () => call<TitleListOutput>("title_list", { sort: "added", limit: 3 }));
  const examples = recent.status === "ready" ? recent.value.items : [];
  const [explaining, setExplaining] = useState(false);
  const explained = explaining && examples.length > 0;
  // The page's Draft: unsaved edits of the Library item's own fields.
  const page = useDraft();
  const shown = useLocation().query.get("media_path");
  const [open, setOpen] = useState<{ id?: string }>();
  const [refused, setRefused] = useState<OperationError>();
  // A move, removal or new Default shows at once, and the next one builds on it before the save's reload.
  const [sent, setSent] = useState<Record<string, unknown>>();
  // Saves go one after another, so a quick second move is not lost to the first.
  const queue = useRef<{ last: Promise<void>; waiting: number }>({ last: Promise.resolve(), waiting: 0 });
  // The card last moved, so its arrow keeps focus after React reorders the cards.
  const [moving, setMoving] = useState<Moving>();
  const savedItem = list.status === "ready" ? list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY) : undefined;
  useEffect(() => {
    if (queue.current.waiting === 0) setSent(undefined);
  }, [list.status === "ready" ? list.value : undefined]);
  const ready = loaded.status === "ready" && list.status === "ready";
  useEffect(() => {
    if (shown) document.querySelector(`[data-media-path="${CSS.escape(shown)}"]`)?.scrollIntoView({ block: "start" });
  }, [shown, ready]);
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  // A page edit of the Library item holds the Media paths and Defaults of when it began: a save here puts the new
  // ones in it. A save returns after later renders: read the Draft as it is then, and compare against what was saved.
  const latest = useRef(page);
  latest.current = page;
  const rebase = (next: Record<string, unknown>) => {
    const drafted = latest.current.items[`${LIBRARY}/${LIBRARY}`];
    const own = Object.fromEntries(["media_paths", ...kinds.map(defaultKey)].filter((key) => key in next).map((key) => [key, next[key]]));
    if (drafted?.item) latest.current.setItem(LIBRARY, LIBRARY, { ...mapping(drafted.item), ...own }, { ...mapping(savedItem?.item), ...own });
  };
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const item = sent ?? mapping(savedItem?.item) ?? {};
    const media_paths = mediaPathList(at(item, "media_paths"));
    const statuses = loaded.value.media_paths;
    const ids = [...new Set([...(media_paths ?? []).map(idOf), ...statuses.map((status) => status.media_path_id)])];
    const rulesIn = (entry: unknown) => (Array.isArray(at(entry, "placement")) ? (at(entry, "placement") as PlacementRule[]) : []);
    const placed: Placed[] = ids.map((id) => {
      const status = statuses.find((s) => s.media_path_id === id);
      const entry = media_paths?.find((e) => idOf(e) === id);
      const path = at(entry, "path");
      return {
        id,
        path: typeof path === "string" ? path : status?.path,
        rules: entry ? rulesIn(entry) : (status?.placement ?? []),
        status,
        editable: entry !== undefined && mediaPathField !== undefined,
      };
    });
    const save = (next: Record<string, unknown>, onSaved?: () => void) => {
      setSent(next);
      setRefused(undefined);
      queue.current.waiting++;
      queue.current.last = queue.current.last
        .then(() => saveItems([{ kind: LIBRARY, id: LIBRARY, item: next }]))
        .then(
          () => {
            rebase(next);
            announceChange();
            onSaved?.();
          },
          (error: unknown) => {
            setRefused(toOperationError(error));
            setSent(undefined);
          },
        )
        .finally(() => queue.current.waiting--);
    };
    const columns = columnsOf(kinds, placed, item);
    const move = (kind: string, cards: Placed[], index: number, by: -1 | 1) => {
      const entries = media_paths ?? [];
      const find = (id: string) => entries.find((entry) => idOf(entry) === id);
      const [entry, past] = [find(cards[index].id), find(cards[index + by].id)];
      if (!entry || !past) return;
      save({ ...item, media_paths: movedPast(entries, entry, past, by) });
      setMoving((last) => ({ id: entry.id as string, kind, by, n: (last?.n ?? 0) + 1 }));
    };
    const remove = (id: string, defaults: Record<string, string>) =>
      save({ ...item, ...defaults, media_paths: (media_paths ?? []).filter((other) => idOf(other) !== id) });
    const change = (kind: string, id: string) =>
      save({ ...item, [defaultKey(kind)]: id }, () => say({ word: DONE_LABEL.Save, name: `${everyOther(kind)} → ${id}` }));
    // A move or rule edit shows before `media_path_list` re-reads, and its verdict was for the list before.
    const shape = (id: string, rules: PlacementRule[]) => [id, rules.map((rule) => [rule.kind, rule.tags ?? []])];
    const servedAsShown =
      media_paths === undefined ||
      same(
        media_paths.map((entry) => shape(idOf(entry), rulesIn(entry))),
        statuses.map((status) => shape(status.media_path_id, status.placement)),
      );
    // The first place a Media path shows keeps its controls' plain names; a later one names its column (#1890).
    const first = new Map<string, string>();
    for (const column of columns) {
      for (const card of column.cards) if (!first.has(card.id)) first.set(card.id, column.kind);
      if (column.fallback && !first.has(column.fallback.id)) first.set(column.fallback.id, `${column.kind} default`);
    }
    const suffix = (id: string, place: string, words: string) => (first.get(id) === place ? "" : ` in ${words}`);
    const sits = (id: string) =>
      columns.filter((column) => column.cards.some((card) => card.id === id) || column.defaultId === id).map((column) => column.kind);
    const tray = placed.filter((entry) => entry.rules.length === 0 && !columns.some((column) => column.defaultId === entry.id));
    const removal = (entry: Placed, named: string) => ({
      id: entry.id,
      named,
      others: placed.filter((other) => other.id !== entry.id && other.editable),
      defaultOf: columns.filter((column) => column.defaultId === entry.id).map((column) => column.kind),
      status: entry.status,
      onRemove: (defaults: Record<string, string>) => remove(entry.id, defaults),
    });
    return (
      <>
        {refused && <ErrorBox error={refused} />}
        {explained && (
          <ExplainPanel
            lanes={columns.map(({ kind, cards, defaultId }) => ({ kind, cards, defaultId }))}
            examples={examples}
            method={(id) => methodOf(placed.find((entry) => entry.id === id)?.status)?.word}
          />
        )}
        {ids.length === 0 ? (
          <Empty title="No Media paths" />
        ) : (
          <div className="media-board" style={{ "--kinds": kinds.length } as CSSProperties}>
            {columns.map((column) => {
              const { kind, cards, fallback } = column;
              // As placed: the untagged go to the Catch-all above it, once saved and read again (#2205).
              const takenBy = statuses.find((status) => status.takes_untagged.includes(kind as RuleKind))?.media_path_id;
              const covered = servedAsShown && fallback?.status && takenBy !== undefined && takenBy !== fallback.id ? [takenBy] : undefined;
              return (
                <section key={kind} className="media-column" data-kind={kind}>
                  <h3 className="media-column-head">
                    {capitalized(kindsWord(kind))}{" "}
                    <span className="muted">
                      {cards.length} by rule{fallback && " · 1 default"}
                    </span>
                  </h3>
                  {cards.length > 0 && (
                    <ol className="media-cards">
                      {cards.map((entry, index) => {
                        const own = suffix(entry.id, kind, capitalized(kindsWord(kind)));
                        return (
                          <MediaPathCard
                            key={entry.id}
                            entry={entry}
                            kind={kind}
                            position={index + 1}
                            up={entry.editable && index > 0 ? () => move(kind, cards, index, -1) : undefined}
                            down={entry.editable && index < cards.length - 1 ? () => move(kind, cards, index, 1) : undefined}
                            moved={moving?.id === entry.id && moving.kind === kind ? moving : undefined}
                            onFocused={() => setMoving(undefined)}
                            coveredBy={servedAsShown ? entry.status?.covered_by : undefined}
                            also={sits(entry.id).filter((other) => other !== kind)}
                            suffix={own}
                            onEdit={() => setOpen({ id: entry.id })}
                            removal={removal(entry, own)}
                          />
                        );
                      })}
                    </ol>
                  )}
                  <DefaultCard
                    kind={kind}
                    entry={fallback}
                    placed={placed}
                    coveredBy={covered}
                    suffix={fallback ? suffix(fallback.id, `${kind} default`, everyOther(kind)) : ""}
                    onChange={(id) => change(kind, id)}
                    onEdit={() => fallback && setOpen({ id: fallback.id })}
                    removal={fallback && removal(fallback, suffix(fallback.id, `${kind} default`, everyOther(kind)))}
                  />
                </section>
              );
            })}
          </div>
        )}
        {tray.length > 0 && (
          <section className="media-tray">
            <h3 className="media-column-head">
              <span>
                {NOTHING_NEW_LABEL}
                <Help text="It keeps its files and takes only a pick or a move" about={NOTHING_NEW_LABEL} />
              </span>
            </h3>
            <ul className="media-cards">
              {tray.map((entry) => (
                <TrayCard key={entry.id} entry={entry} onEdit={() => setOpen({ id: entry.id })} removal={removal(entry, "")} />
              ))}
            </ul>
          </section>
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
              rebase({ media_paths: next });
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
        title={
          <>
            Media paths <MediaPathOrderHelp />
          </>
        }
        add={
          <>
            <button type="button" aria-expanded={explained} disabled={examples.length === 0} onClick={() => setExplaining(!explained)}>
              {explained ? EXPLAIN_LABEL.shut : EXPLAIN_LABEL.open}
            </button>
            {addable && <AddButton thing="Media path" onClick={() => setOpen({})} />}
          </>
        }
      />
      {body()}
    </>
  );
}

/** How files are put in a Media path, as its probe and Config say; nothing while unknown. */
function methodOf(status?: MediaPathStatus): { word: string; detail?: string; trouble?: string } | undefined {
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const probe = status?.probe;
  if (status !== undefined && first === undefined) return { word: FOLDER_STATE_LABEL.read_only, detail: probe?.error ?? undefined, trouble: "pill pill-trouble" };
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  if (first && (status?.storage.filesystem != null || probe?.found != null)) return { word: PLACEMENT_METHOD_LABEL[first], detail: PLACEMENT_METHOD_WORDS[first] };
  // Unprobed (always so in Shadow, which writes nothing there) shows nothing: no one can act on it.
  if (probe?.error) return { word: FOLDER_STATE_LABEL.failed, detail: probe.error, trouble: "trouble" };
  return undefined;
}

/** Its scan's refusal, as the Library head reads it, then how files are put there. */
function PathState({ id, status, suffix }: { id: string; status?: MediaPathStatus; suffix: string }) {
  const method = methodOf(status);
  const refused = status?.refused && !status.scanning ? status.refused : undefined;
  return (
    <>
      {refused && (
        <span className="nowrap media-method">
          <span className="pill pill-trouble">{WARNING_KIND_LABEL.scan_refused}</span>
          <Help text={scanRefusalWords(refused)} about={`${WARNING_KIND_LABEL.scan_refused} on ${id}${suffix}`} />
        </span>
      )}
      {method && (
        <span className="nowrap media-method">
          <span className={method.trouble}>{method.word}</span>
          <Help text={method.detail} about={`${method.word} on ${id}${suffix}`} />
        </span>
      )}
    </>
  );
}

/** What a Media path takes, by rule or as a default, when that is only Kinds other than `kind`. */
function OtherKinds({ kind, entry }: { kind: string; entry: Placed }) {
  const takes = [...new Set([...entry.rules.map((rule) => rule.kind), ...(entry.status?.default_for ?? [])])];
  if (takes.length === 0 || takes.includes(kind as RuleKind)) return null;
  return <> · {takes.map(kindsWord).join(", ")}</>;
}

/** A Media path's Tags for one Kind, each rule's joined by `+`; none when a rule takes the whole Kind. */
function RuleTags({ rules, kind }: { rules: PlacementRule[]; kind: string }) {
  const own = rules.filter((rule) => rule.kind === kind);
  if (own.some((rule) => !rule.tags?.length)) return null;
  return (
    <span className="media-tags">
      {own.map((rule, index) => (
        <Fragment key={index}>
          {index > 0 && <span className="muted">or</span>}
          {(rule.tags ?? []).map((tag, at) => (
            <Fragment key={tag}>
              {at > 0 && <span className="muted">+</span>}
              <span className="tag rule">{tag}</span>
            </Fragment>
          ))}
        </Fragment>
      ))}
    </span>
  );
}

function Covered({ id, by, suffix }: { id: string; by?: string[]; suffix: string }) {
  if (!by || by.length === 0) return null;
  return (
    <span className="nowrap">
      <span className="pill pill-trouble">{COVERED_LABEL}</span>
      <Help text={coveredHelp(by)} about={`${id} covered${suffix}`} />
    </span>
  );
}

type Removal = {
  id: string;
  /** Where this Remove is, beside its Media path's name: empty where the Media path first shows. */
  named: string;
  others: Placed[];
  /** The Kinds whose Default it is: the confirm picks the next one of each. */
  defaultOf: string[];
  status?: MediaPathStatus;
  onRemove: (defaults: Record<string, string>) => void;
};

/**
 * Remove and its confirm. The last Media path cannot go; a Default goes in one save with the Default picked in its
 * place (BEHAVIORS 8.32).
 */
function useRemove(props: Removal) {
  const { id, named, others, defaultOf, status } = props;
  const confirm = useConfirm();
  const [picked, setPicked] = useState<Record<string, string>>({});
  const label = `Remove Media path ${id}${named}`;
  if (others.length === 0) {
    return {
      asking: false,
      button: (
        <span className="nowrap">
          <BinButton label={label} disabled />
          <Help text="The last Media path cannot be removed" about={label} />
        </span>
      ),
      confirm: null,
    };
  }
  const refused = status?.remove_refused ?? [];
  const held = status && status.held.files > 0 ? status.held : undefined;
  const chosen = Object.fromEntries(defaultOf.map((kind) => [defaultKey(kind), picked[kind] ?? others[0].id]));
  return {
    asking: confirm.asking !== undefined,
    button: (
      <BinButton opener={confirm.opener} label={label} onClick={() => confirm.ask(true)} />
    ),
    confirm: confirm.asking && (
      <Confirm
        as="div"
        action={refused.length > 0 ? undefined : "Remove"}
        onConfirm={() => {
          confirm.done();
          props.onRemove(chosen);
        }}
        onBack={confirm.back}
      >
        {refused.length > 0 ? (
          refusalWords(refused)
        ) : (
          <>
            Remove {id}?
            {held && (
              <>
                {" "}
                {countOf(held.titles, "Title")} · {countOf(held.files, "file")} · on disk · in Library · not scanned
              </>
            )}
            {defaultOf.map((kind) => (
              <span key={kind} className="nowrap">
                {" · "}
                {everyOther(kind)} →{" "}
                <select aria-label={`${everyOther(kind)} then`} value={chosen[defaultKey(kind)]} onChange={(event) => setPicked({ ...picked, [kind]: event.target.value })}>
                  {others.map((other) => (
                    <option key={other.id} value={other.id}>
                      {other.id}
                    </option>
                  ))}
                </select>
              </span>
            ))}
          </>
        )}
      </Confirm>
    ),
  };
}

function MediaPathCard(props: {
  entry: Placed;
  kind: string;
  /** Its place in its column, from 1. */
  position: number;
  /** Moves it past the card above or below it in its column; absent at that end. */
  up?: () => void;
  down?: () => void;
  /** Its last move, to keep focus on that arrow; `onFocused` once it has. */
  moved?: Moving;
  onFocused: () => void;
  /** The earlier Media paths taking every Title its rules match; absent while the served order is not the one shown. */
  coveredBy?: string[];
  /** The other Kinds' columns it shows in. */
  also: string[];
  suffix: string;
  onEdit: () => void;
  removal: Removal;
}) {
  const { entry, kind, up, down, suffix } = props;
  const { id } = entry;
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
  const remove = useRemove(props.removal);
  const column = capitalized(kindsWord(kind));
  return (
    <li className="media-card" data-media-path={id}>
      <span className="move">
        <span className="position figure">{ordinal(props.position)}</span>
        {entry.editable && (
          <span className="arrows">
            <button ref={upButton} type="button" className="link" aria-label={`Move ${id} up in ${column}`} title="Move up" disabled={atTop} onClick={up}>
              ↑
            </button>
            <button ref={downButton} type="button" className="link" aria-label={`Move ${id} down in ${column}`} title="Move down" disabled={atBottom} onClick={down}>
              ↓
            </button>
          </span>
        )}
      </span>
      <span className="media-card-line">
        <span className="row-name">{id}</span>
        <RuleTags rules={entry.rules} kind={kind} />
        <Covered id={id} by={props.coveredBy} suffix={suffix} />
      </span>
      <span className={remove.asking ? "row-actions asking" : "row-actions"}>
        {entry.editable && (
          <>
            <button type="button" aria-label={`Edit Media path ${id}${suffix}`} onClick={props.onEdit}>
              Edit
            </button>
            {remove.button}
          </>
        )}
      </span>
      <span className="media-card-line media-card-sub">
        {entry.path && <PathName path={entry.path} />}
        <PathState id={id} status={entry.status} suffix={suffix} />
        {props.also.length > 0 && <span className="muted">· also {props.also.map(kindsWord).join(", ")}</span>}
      </span>
      {remove.confirm}
    </li>
  );
}

/** A Kind's Default: where what no card above takes goes. Change picks another in place, saved at once. */
function DefaultCard(props: {
  kind: string;
  /** Absent while the Library names no listed Media path as this Kind's Default. */
  entry?: Placed;
  placed: Placed[];
  /** The Catch-all above it, as placed: its untagged go there instead. */
  coveredBy?: string[];
  suffix: string;
  onChange: (id: string) => void;
  onEdit: () => void;
  removal?: Removal;
}) {
  const { kind, entry, suffix } = props;
  const [changing, setChanging] = useState(false);
  const remove = useRemove(props.removal ?? { id: "", named: "", others: [], defaultOf: [], onRemove: () => {} });
  const words = everyOther(kind);
  return (
    <div className="media-default" data-media-path={entry?.id} data-kind={kind}>
      <span className="media-default-head">
        <span>
          {words}
          <Help text={`Where a ${kind} goes when no card above takes it`} about={words} />
        </span>
        {entry && <PathState id={entry.id} status={entry.status} suffix={suffix} />}
      </span>
      {changing ? (
        <DefaultPicks
          kind={kind}
          words={words}
          entry={entry}
          placed={props.placed}
          onClose={() => setChanging(false)}
          onPick={(id) => {
            setChanging(false);
            if (id !== entry?.id) props.onChange(id);
          }}
        />
      ) : (
        <span className="media-card-line">
          <span className="muted" aria-hidden="true">
            →
          </span>
          {entry ? <span className="row-name">{entry.id}</span> : <span className="pill pill-trouble">none</span>}
          {entry && <Covered id={entry.id} by={props.coveredBy} suffix={suffix} />}
          <span className={remove.asking ? "row-actions asking" : "row-actions"}>
            <button type="button" aria-label={`Change ${words}`} onClick={() => setChanging(true)}>
              Change
            </button>
            {entry?.editable && (
              <>
                <button type="button" aria-label={`Edit Media path ${entry.id}${suffix}`} onClick={props.onEdit}>
                  Edit
                </button>
                {remove.button}
              </>
            )}
          </span>
        </span>
      )}
      {!changing && entry?.path && (
        <span className="media-card-line">
          <PathName path={entry.path} />
        </span>
      )}
      {remove.confirm}
    </div>
  );
}

/** Change's picks. It takes focus, so Escape closes it as it closes a dialog, and gives focus back to Change. */
function DefaultPicks(props: { kind: string; words: string; entry?: Placed; placed: Placed[]; onPick: (id: string) => void; onClose: () => void }) {
  const { kind, entry } = props;
  const panel = useFocusBack<HTMLDivElement>();
  useEffect(() => {
    const picks = panel.current?.querySelectorAll<HTMLButtonElement>(".media-default-pick");
    ([...(picks ?? [])].find((pick) => pick.getAttribute("aria-pressed") === "true") ?? picks?.[0])?.focus();
  }, []);
  return (
    <div
      ref={panel}
      className="media-default-picks"
      role="group"
      aria-label={`Change ${props.words}`}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        props.onClose();
      }}
    >
      {props.placed.filter((other) => other.editable).map((other) => (
        <button key={other.id} type="button" className="media-default-pick" aria-pressed={other.id === entry?.id} onClick={() => props.onPick(other.id)}>
          <span className="radio" aria-hidden="true" />
          <span className="row-name">{other.id}</span>
          {other.path && <PathName path={other.path} />}
          <span className="muted">
            {methodOf(other.status)?.word}
            <OtherKinds kind={kind} entry={other} />
          </span>
        </button>
      ))}
      <button type="button" className="link" onClick={props.onClose}>
        Cancel
      </button>
    </div>
  );
}

function TrayCard(props: { entry: Placed; onEdit: () => void; removal: Removal }) {
  const { entry } = props;
  const remove = useRemove(props.removal);
  return (
    <li className="media-card" data-media-path={entry.id}>
      <span className="media-card-line">
        <span className="row-name">{entry.id}</span>
        {entry.path && <PathName path={entry.path} />}
        <PathState id={entry.id} status={entry.status} suffix="" />
      </span>
      <span className={remove.asking ? "row-actions asking" : "row-actions"}>
        {entry.editable && (
          <>
            <button type="button" aria-label={`Edit Media path ${entry.id}`} onClick={props.onEdit}>
              Edit
            </button>
            {remove.button}
          </>
        )}
      </span>
      {remove.confirm}
    </li>
  );
}

const BLANK_MEDIA_PATH = { id: "", path: "" };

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
  // No placement: what a save with only an id and a folder makes, a Media path that takes nothing new (#2604).
  const [added, setAdded] = useState<Record<string, unknown>>(BLANK_MEDIA_PATH);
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
  const typedFolder = at(value, "path");
  const folder = folderOf(typeof typedFolder === "string" ? typedFolder : "");
  const savedFolder = at(before, "path");
  const { checks, check } = useFolderCheck([folder], adding ? undefined : id);
  const savedHere = folder !== "" && folder === savedFolder;
  const overlaps = overlapOf(checks[folder], savedHere);
  // As onboarding's step: a folder is added or moved only once it is found and overlaps nothing (BEHAVIORS 8.10).
  const folderReady = folder !== "" && (savedHere || (checks[folder]?.folder === true && !overlaps));
  return (
    <DraftDialog
      label={adding ? "Add Media path" : `Media path ${id}`}
      name={id}
      dirty={adding ? !same(added, BLANK_MEDIA_PATH) : draft.changes > 0}
      submit={adding ? "Add" : "Save"}
      ready={id !== "" && !taken && folderReady}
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
        .map((child) =>
          child.key === "path" ? (
            <div key={child.key} onBlur={() => check(folder)}>
              <FieldEditor field={child} access={access} />
              <p className="folder-state">
                <FolderState folder={folder} check={checks[folder]} saved={savedHere} />
                {overlaps && <FieldError>{overlaps}</FieldError>}
              </p>
            </div>
          ) : (
            <FieldEditor key={child.key} field={child} access={access} />
          ),
        )}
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
      {adding && <MediaPathPromise />}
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
