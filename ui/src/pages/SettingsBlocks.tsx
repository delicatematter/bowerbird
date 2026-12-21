// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { CONNECTION_COLUMNS, ColumnTable } from "../columns";
import { Fragment, useEffect, useRef, useState, type CSSProperties, type DragEvent, type ReactNode } from "react";
import { ResetIconButton } from "../icons";
import { ApiError, call, type OperationError } from "../api";
import { BinButton } from "../bin";
import { Confirm, useConfirm } from "../confirm";
import { Empty, ErrorBox, ItemTrouble, Loading, Spinner, NotFound, PathName, announceChange, toOperationError, useAction, useLibraryConfig, useLoad, useMediaPaths, refusalWords, When } from "../common";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { RULE_KINDS, defaultKey, kindsWord, movedPast, put, tagSuggestions, tagsOf, type RuleKind } from "../placement-rules";
import { useLocation } from "../router";
import { refusalWords as scanRefusalWords } from "../scan";
import { AddressCell } from "../address-cell";
import { DraftProvider, FieldEditor, Input, PlainRow, NotSetUp, PinnedText, useSecretList, FieldError, FieldKey, HelpMark, type InForce, RequiredMark, SecretNamesUnder, errorLookup, useDraft, useShown, type Access } from "../fields";
import { defaults, same } from "../draft";
import { DraftDialog, DraftPage } from "../form";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { ExplainPanel } from "../explain-placement";
import { useFocusBack } from "../panel";
import { Switch } from "../switch";
import { ReachedState, askRow, useReachTest } from "../reach";
import { ButtonPrimary, ButtonSecondary } from "../button";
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
  MediaPathCheckOutput,
} from "../types";
import {
  CERTIFICATE_WORDS,
  COVERED_LABEL,
  DONE_LABEL,
  EXPLAIN_LABEL,
  FOLDER_STATE_LABEL,
  MEDIA_PATH_PROMISE,
  UNSORTED_LABEL,
  PROBE_LABEL,
  NOT_VALID_YAML,
  OIDC,
  OIDC_ENABLED,
  OIDC_WORD,
  PASSWORD_ENABLED,
  PLACEMENT_METHOD_LABEL,
  PRIMARY_MATCHING,
  WARNING_KIND_LABEL,
  ordinal,
  configItemWords,
  configKindMany,
  configKindOne,
  capitalized,
  countOf,
  everyOther,
  groupWords,
  itemTroubleWord,
  kindWord,
  typedName,
} from "../words";
import { Help, HintScope, tipText } from "../help";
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

/** Every setting homed on `page`, by section, as fields; with `only`, just those keys in that order, in one panel under `title`. */
/** `after`: rows that are no setting, drawn after `only`'s in its group. */
export function SettingValues({ page, only, title, after }: { page: SettingsPage; only?: string[]; title?: ReactNode; after?: ReactNode }) {
  if (HOMES[page].settings.length === 0) return null;
  return <Values page={page} only={only} title={title} after={after} />;
}

/** `?key=serve.mode` lands on that field once the page is `ready`, as Compare's Go Active does. */
function useLanding(ready: boolean) {
  const landing = useLocation().query.get("key");
  useEffect(() => {
    if (!ready || !landing) return;
    const field = document.querySelector(`[data-key="${CSS.escape(landing)}"]`);
    field?.scrollIntoView({ block: "center" });
    field?.querySelector<HTMLElement>("input, select, button")?.focus({ preventScroll: true });
  }, [ready, landing]);
}

function Values({ page, only, title, after }: { page: SettingsPage; only?: string[]; title?: ReactNode; after?: ReactNode }) {
  const loaded = useSettings();
  const draft = useDraft();
  useLanding(loaded.status === "ready" && !only);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields } = loaded.value;
  const access = settingsAccess(loaded.value, draft, page);
  if (only) {
    return (
      <SettingsGroup title={title}>
        {only.flatMap((key) => {
          const field = fieldAt(fields, key);
          return field ? [<FieldEditor key={key} field={field} access={access} />] : [];
        })}
        {after}
      </SettingsGroup>
    );
  }
  const sections = fields.filter(
    (section) => !APART.includes(section.key) && homedOn(section, page) && section.fields.some((field) => !APART.includes(field.key) && homedOn(field, page)),
  );
  return (
    <>
      {sections.map((section) => (
        <SettingsGroup key={section.key} title={groupWords(section.key)} data-section={section.key}>
          {section.fields.map((field) => (APART.includes(field.key) ? null : <FieldEditor key={field.key} field={field} access={access} />))}
        </SettingsGroup>
      ))}
    </>
  );
}

/** How `page`'s fields read and write the draft of the settings. */
function settingsAccess({ values, origins }: SettingsGetOutput, draft: ReturnType<typeof useDraft>, page: SettingsPage): Access {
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
  };
}

/** Whether `auth.oidc` as stored or drafted signs in: a block without `enabled` does. */
const oidcOn = (oidc: unknown) => oidc != null && typeof oidc === "object" && (oidc as { enabled?: unknown }).enabled !== false;

/**
 * Sign-in's Password and OIDC sections (#2944). A switch the server would refuse from this Session is drawn disabled, its
 * `?` saying why: password sign-in turns off only from a Session OIDC made while OIDC is on, OIDC only from a password
 * Session, and on only with the DNS name (#2694). Off, OIDC keeps its fields for turning on again.
 */
export function SignInMethods({ signIn, account, password }: { signIn: SessionState; account: ReactNode; password: (on: boolean) => ReactNode }) {
  const loaded = useSettings();
  const draft = useDraft();
  useLanding(loaded.status === "ready");
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields } = loaded.value;
  const access = settingsAccess(loaded.value, draft, "account");
  const passwordField = fieldAt(fields, PASSWORD_ENABLED);
  const group = fieldAt(fields, OIDC);
  const oidcField = fieldAt(fields, OIDC_ENABLED);
  if (!passwordField || !group || !oidcField) return null;
  const oidc = access.read(OIDC);
  // A drafted `enabled` sits under its own key, which a read of the group does not see.
  const on = oidc.value != null && access.read(OIDC_ENABLED).value !== false;
  const wasOn = oidcOn(oidc.original);
  const passwordOn = access.read(PASSWORD_ENABLED).value !== false;
  const named = access.read("auth.public_url").value != null;
  const passwordLock = !passwordOn ? undefined : !on ? tipText("auth.password_needs_oidc") : signIn.by_oidc ? undefined : tipText("auth.password_off", { provider: signIn.oidc ?? OIDC_WORD });
  const oidcLock = on ? (signIn.by_oidc ? tipText("auth.oidc_off") : undefined) : named ? undefined : tipText("auth.oidc_needs_name");
  const turn = (next: boolean) => {
    if (oidc.original == null) access.write(OIDC, next ? { ...(defaults(group) as object), enabled: true } : undefined);
    else access.write(OIDC_ENABLED, next);
  };
  const oidcAccess: Access = {
    ...access,
    read: (key) => (key === OIDC_ENABLED ? { value: on, original: wasOn } : access.read(key)),
    write: (key, value) => (key === OIDC_ENABLED ? turn(value !== false) : access.write(key, value)),
  };
  return (
    <>
      <SettingsGroup title="Account">
        {account}
        <Locked field={passwordField} access={access} lock={passwordLock} />
        {password(passwordOn)}
      </SettingsGroup>
      <SettingsGroup
        title={
          <>
            OIDC {on && <NotSetUp field={group} access={access} />}
          </>
        }
      >
        <Locked field={oidcField} access={oidcAccess} lock={oidcLock} />
        {on &&
          group.fields
            .filter((field) => field.key !== OIDC_ENABLED)
            .map((field) => <FieldEditor key={field.key} field={field} access={access} above={group} />)}
        {on && <RedirectUrl publicUrl={access.read("auth.public_url").value} />}
      </SettingsGroup>
    </>
  );
}

/** A Field drawn disabled while `lock` says why, in its `?`. */
function Locked({ field, access, lock }: { field: Field; access: Access; lock?: ReactNode }) {
  if (!lock) return <FieldEditor field={field} access={access} />;
  return <FieldEditor field={{ ...field, restarts: null }} access={{ ...access, disabled: true }} reason={lock} />;
}

/** The address a person allows at the OIDC provider: the DNS name and `/sign-in`. */
function RedirectUrl({ publicUrl }: { publicUrl: unknown }) {
  const address = typeof publicUrl === "string" && publicUrl !== "" ? `${publicUrl.replace(/\/+$/, "")}/sign-in` : undefined;
  return (
    <div className="field">
      <FieldKey plain name="Redirect URL" />
      <div className="field-value">{address ? <PinnedText name="Redirect URL" text={address} copy /> : <span className="muted">Unset</span>}</div>
    </div>
  );
}

/** The DNS name section: `auth.public_url`, then `auth.lets_encrypt` that needs it. */
export function DnsName() {
  return (
    <SettingsGroup title="DNS name">
      <DnsNameRow />
      <LetsEncrypt />
    </SettingsGroup>
  );
}

/** `auth.public_url` behind a switch, off while unset; OIDC needs it, so it stays on while OIDC is. */
function DnsNameRow() {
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
  const needed = oidcOn(access.read(OIDC).value);
  return (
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
  );
}

/** Advanced's Matching: primary matching, always on, then each `matching` safety net as a setting row (#2917). */
export function Matching() {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const section = fieldAt(loaded.value.fields, "matching");
  if (!section) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  return (
    <SettingsGroup title="Matching" data-section="matching">
      <div className="field">
        <FieldKey plain name={PRIMARY_MATCHING}>
          <Help tip="matching.primary" about={PRIMARY_MATCHING} />
        </FieldKey>
        <div className="field-value">
          <Switch on disabled label={PRIMARY_MATCHING} onChange={() => {}} />
        </div>
      </div>
      {section.fields.map((field) => (
        <FieldEditor key={field.key} field={field} access={access} />
      ))}
    </SettingsGroup>
  );
}

/** What refreshes Let's Encrypt's state: a save, or a `certificate` run ending. */
const certificateChanged = (change: LiveMessage) =>
  change.kind === "event" && (change.event.name === "settings_saved" || change.event.name === "schedule_ran");

/** `auth.lets_encrypt`, the account email, behind a switch that needs the DNS name; then its state, expiry and failure. */
function LetsEncrypt() {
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
    <>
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
      <PlainRow name="Certificate" data-key="certificate">
        <span className={state === "failed" ? "pill pill-trouble" : state === "off" ? "pill pill-off" : "pill"}>{CERTIFICATE_WORDS[state]}</span>
        {expires_at && <When at={expires_at} />}
      </PlainRow>
      {reason && <PlainRow name="Reason">{reason}</PlainRow>}
    </>
  );
}

/**
 * Where films and shows come from, as one switch over `metadata.films` and `metadata.shows`: on, both through the
 * relay, with its address; off, TMDB for films and TheTVDB for shows, with their keys.
 */
export function MetadataSources({ children }: { children?: ReactNode }) {
  const loaded = useSettings();
  const secrets = useSecretList();
  const draft = useDraft();
  if (loaded.status === "loading" || secrets.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (secrets.status === "failed") return <ErrorBox error={secrets.error} />;
  const access = settingsAccess(loaded.value, draft, "metadata");
  const { fields } = loaded.value;
  const missing = (key: string) => {
    const named = access.read(key).value;
    const own = typeof named === "string" && named !== "" ? named : key;
    return draft.secrets[own] === undefined && !secrets.value.secrets.some((secret) => secret.name === own && secret.set);
  };
  const relayed = (read: "value" | "original") => access.read("metadata.films")[read] === "relay" || access.read("metadata.shows")[read] === "relay";
  const on = relayed("value");
  const changed = on !== relayed("original");
  const show = (key: string, more?: Partial<Field>) => {
    const field = fieldAt(fields, key);
    return field ? <FieldEditor key={key} field={{ ...field, ...more }} access={access} /> : null;
  };
  return (
    <SettingsGroup title="Sources">
      <div className={`field${changed ? " changed" : ""}`} data-key="metadata.films">
        {/* One switch over two keys: a plain name says what it picks: two stacked keys read as two settings. */}
        <FieldKey plain name="Relay">
          <Help tip="metadata.relay" about="Relay" />
          {changed && <span className="visually-hidden"> changed</span>}
        </FieldKey>
        <div className="field-value">
          <Switch
            on={on}
            label="Relay"
            onChange={(next) => {
              access.write("metadata.films", next ? "relay" : "tmdb");
              access.write("metadata.shows", next ? "relay" : "tvdb");
            }}
          />
        </div>
      </div>
      {on ? (
        show("relay.address")
      ) : (
        <>
          {/* Each source reads nothing without its key. */}
          {show("tmdb.api_key", missing("tmdb.api_key") ? { required: true, nullable: false } : undefined)}
          {show("tmdb.rate_limit")}
          {show("tvdb.api_key", access.read("metadata.shows").value === "tvdb" && missing("tvdb.api_key") ? { required: true, nullable: false } : undefined)}
          {show("tvdb.pin")}
        </>
      )}
      {children}
    </SettingsGroup>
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

/**
 * The longest key any Settings page draws, with its `?`, out of sight: `useKeyColumn` measures it with the page's own
 * keys, so every Settings page starts its controls at one x.
 */
export function KeyRuler() {
  const settings = useSettings();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  if (settings.status !== "ready" || schema.status !== "ready") return null;
  const keys = (fields: Field[], base = ""): string[] => fields.flatMap((field) => [`${base}${field.key}`, ...keys(field.fields, base)]);
  const longest = [...keys(settings.value.fields), ...keys(schema.value.fields[LIBRARY] ?? [], `${LIBRARY}.`)].reduce((a, b) => (b.length > a.length ? b : a), "");
  return (
    <span className="visually-hidden key-ruler" aria-hidden="true">
      <FieldKey name={longest}>
        <button type="button" className="help-mark" tabIndex={-1}>
          ?
        </button>
      </FieldKey>
    </span>
  );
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
  return (
    <SettingsGroup title={groupWords(LIBRARY)} className="config-item" data-item={`${kind}/${LIBRARY}`} data-section={LIBRARY}>
      {/* #1919: the keys are stored bare; the page shows them under their base, as every other key. */}
      <ItemFields kind={kind} id={LIBRARY} fields={schema.value.fields[kind] ?? []} file={file} base={LIBRARY} />
    </SettingsGroup>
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
    // A refusal of the file on disk stands at its field until that field is edited.
    ...errorLookup([...errors, ...(file?.errors ?? []).filter((error) => error.field !== "" && same(at(item, error.field), at(original, error.field)))]),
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
export function ItemErrors({ file, errors, fields, elsewhere = [] }: { file?: Item; errors: SaveFieldError[]; fields: Field[]; elsewhere?: string[] }) {
  const placed = (error: { field: string }) =>
    elsewhere.includes(error.field) || fields.some((field) => error.field === field.key || error.field.startsWith(`${field.key}.`));
  return (
    <>
      {[...(file?.errors ?? []), ...errors].filter((error) => !placed(error)).map((error, index) => (
        <FieldError key={index} field={error.field}>
          {error.message}
        </FieldError>
      ))}
    </>
  );
}

/** One Config item's fields in the nearest Draft, with what refused it, on disk or in the last save. */
function ItemFields(props: { kind: string; id: string; fields: Field[]; file?: Item; base?: string }) {
  const { kind, id, file, fields } = props;
  const { access, drafted, errors } = useItemAccess(props);
  return (
    <>
      <ItemErrors file={file} errors={errors} fields={fields.filter((field) => access.shows?.(field) ?? true)} elsewhere={kind === LIBRARY ? DEFAULT_KEYS : []} />
      {(file?.item !== null || drafted) && (
        <SecretNamesUnder value={`${kind}.${id}.`}>
          <HintScope value={`${kind}.`}>
            {fields.map((field) => (
              <FieldEditor key={field.key} field={field} access={access} label={props.base && `${props.base}.${field.key}`} />
            ))}
          </HintScope>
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
  const tip = `connections.${kind}`;
  const head = <ListHead title={tipText(tip) ? <>{many} <Help tip={tip} about={many} /></> : many} add={<ButtonPrimary label={`Add ${one}`} onClick={() => setOpen({})}>Add</ButtonPrimary>} />;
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
        <table className="stack config-rows">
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
      <ColumnTable columns={CONNECTION_COLUMNS} className="stack config-rows">
        <thead>
          <tr>
            <th>Name</th>
            <th>Address</th>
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
              address={addressOf(file)}
              state={<ReachedState reached={answer && answersOf(answer)[file.id]} testing={testing} />}
              test={<ButtonSecondary label={`Test ${file.id}`} ask={askRow(test, (tested) => answersOf(tested)[file.id])}>Test</ButtonSecondary>}
            />
          ))}
        </tbody>
      </ColumnTable>
      {failed && <ErrorBox error={failed} />}
    </>
  );
}

/** A server's `url`, as its file holds it; empty when the file has none. */
function addressOf(file: Item): string {
  const url = (file.item as { url?: unknown } | undefined)?.url;
  return typeof url === "string" ? url : "";
}

function ConfigRow(props: { kind: string; file: Item; onEdit: () => void; address?: string; state?: ReactNode; test?: ReactNode }) {
  const { kind, file } = props;
  const id = file.id;
  // Left out by Config, Ignored is the row's state, in its State column where it has one (BEHAVIORS 9.31).
  const state = props.state !== undefined;
  return (
    <tr data-item={`${kind}/${id}`}>
      <td className="row-name">
        {id}
        {!state && <ItemTrouble file={file} />}
      </td>
      {props.address !== undefined && <AddressCell url={props.address} />}
      {state && (
        <td className="nowrap" data-label="State">
          {itemTroubleWord(file) ? <ItemTrouble file={file} /> : props.state}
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
        <ResetIconButton opener={confirm.opener} onClick={() => confirm.ask(true)} />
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
          <FieldKey plain name="Name" htmlFor={`${kind}-new-name`}>
            <RequiredMark when />
          </FieldKey>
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

const MediaPathOrderHelp = () => <Help tip="storage.order" about="Media path order" />;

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
/** `page`: the page's title, whose head takes Explain and Add, so they share one line with the page's Save (rule 34). */
export function MediaPaths(props: { kinds?: readonly string[]; page?: string }) {
  const kinds = props.kinds ?? RULE_KINDS;
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const [explained, setExplained] = useState(false);
  // The page's Draft: unsaved edits of the Library item's own fields.
  const page = useDraft();
  const shown = useLocation().query.get("media_path");
  // `kind`: an Unsorted Media path dropped on that Kind's column, so its editor opens with one rule of it.
  const [open, setOpen] = useState<{ id?: string; kind?: RuleKind }>();
  // The Unsorted Media path being dragged, and the column it is over.
  const [dragged, setDragged] = useState<string>();
  const [over, setOver] = useState<string>();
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
    const defaultError = (kind: string) =>
      [...page.errors.filter((error) => error.kind === LIBRARY), ...(savedItem?.errors ?? [])].find((error) => error.field === defaultKey(kind))?.message;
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
        {explained && <ExplainPanel />}
        {ids.length === 0 ? (
          <Empty title="No Media paths" />
        ) : (
          <div className="media-board" style={{ "--kinds": kinds.length } as CSSProperties}>
            {columns.map((column) => {
              const { kind, cards, fallback } = column;
              // As placed: the untagged go to the Catch-all above it, once saved and read again (#2205).
              const takenBy = statuses.find((status) => status.takes_untagged.includes(kind as RuleKind))?.media_path_id;
              const covered = servedAsShown && fallback?.status && takenBy !== undefined && takenBy !== fallback.id ? [takenBy] : undefined;
              const drop = dragged === undefined ? {} : {
                onDragOver: (event: DragEvent) => {
                  event.preventDefault();
                  setOver(kind);
                },
                onDragLeave: () => setOver(undefined),
                onDrop: (event: DragEvent) => {
                  event.preventDefault();
                  setOpen({ id: dragged, kind: kind as RuleKind });
                  setDragged(undefined);
                  setOver(undefined);
                },
              };
              return (
                <section key={kind} className={over === kind ? "media-column drop" : "media-column"} data-kind={kind} {...drop}>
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
                    error={defaultError(kind)}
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
          <section className="media-tray unsorted">
            <h3 className="media-column-head">
              <span>
                {UNSORTED_LABEL}
                <Help tip="storage.unsorted" about={UNSORTED_LABEL} />
              </span>
            </h3>
            <ul className="media-cards">
              {tray.map((entry) => (
                <TrayCard
                  key={entry.id}
                  entry={entry}
                  onEdit={() => setOpen({ id: entry.id })}
                  onDrag={(on) => {
                    setDragged(on ? entry.id : undefined);
                    if (!on) setOver(undefined);
                  }}
                  removal={removal(entry, "")}
                />
              ))}
            </ul>
          </section>
        )}
        {open && mediaPathField && (
          <MediaPathDialog
            id={open.id}
            kind={open.kind}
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
  const actions = (
    <>
      <button type="button" aria-pressed={explained} onClick={() => setExplained(!explained)}>
        {EXPLAIN_LABEL}
      </button>
      {addable && <ButtonPrimary label="Add Media path" onClick={() => setOpen({})}>Add</ButtonPrimary>}
    </>
  );
  return (
    <>
      {props.page && <PageHead title={props.page} actions={actions} />}
      <ListHead
        title={
          <>
            Media paths <MediaPathOrderHelp />
          </>
        }
        add={!props.page && actions}
      />
      {body()}
    </>
  );
}

/** How files are put in a Media path, by its saved filesystem; nothing while unknown. */
function methodOf(status?: MediaPathStatus): { word: string; tip?: string; detail?: string; trouble?: string } | undefined {
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const probe = status?.probe;
  if (status !== undefined && first === undefined) return { word: FOLDER_STATE_LABEL.read_only, detail: probe?.error ?? undefined, trouble: "trouble" };
  if (probe?.error) return { word: FOLDER_STATE_LABEL.failed, detail: probe.error, trouble: "trouble" };
  if (first) return { word: PLACEMENT_METHOD_LABEL[first], tip: `placement.${first}` };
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
          <span className="trouble">{WARNING_KIND_LABEL.scan_refused}</span>
          <Help text={scanRefusalWords(refused)} about={`${WARNING_KIND_LABEL.scan_refused} on ${id}${suffix}`} />
        </span>
      )}
      {method && (
        <span className="nowrap media-method">
          <span className={method.trouble}>{method.word}</span>
          <Help tip={method.tip} text={method.detail} about={`${method.word} on ${id}${suffix}`} />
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
              <span className="rule-tag">{tag}</span>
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
      <span className="trouble">{COVERED_LABEL}</span>
      <Help tip="storage.covered" fill={{ by: by.join(", ") }} about={`${id} covered${suffix}`} />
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
          <Help tip="storage.last" about={label} />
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
  /** What refused this Kind's Default, in the last save or on disk. */
  error?: string;
}) {
  const { kind, entry, suffix } = props;
  const [changing, setChanging] = useState(false);
  const remove = useRemove(props.removal ?? { id: "", named: "", others: [], defaultOf: [], onRemove: () => {} });
  const words = everyOther(kind);
  return (
    <div className={props.error ? "media-default invalid" : "media-default"} data-media-path={entry?.id} data-kind={kind}>
      <span className="media-default-head">
        <span>
          {words}
          <Help tip={`storage.default.${kind}`} about={words} />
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
          {entry ? <span className="row-name">{entry.id}</span> : <span className="trouble">None</span>}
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
      {props.error && <FieldError>{props.error}</FieldError>}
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
      <button type="button" onClick={props.onClose}>
        Cancel
      </button>
    </div>
  );
}

/** An Unsorted Media path: its `::` grip drags it onto a Kind's column; Edit is the keyboard's way. */
function TrayCard(props: { entry: Placed; onEdit: () => void; onDrag: (on: boolean) => void; removal: Removal }) {
  const { entry } = props;
  const remove = useRemove(props.removal);
  const draggable = entry.editable;
  return (
    <li
      className="media-card"
      data-media-path={entry.id}
      draggable={draggable}
      onDragStart={(event) => {
        // Firefox starts a drag only with data set.
        event.dataTransfer?.setData("text/plain", entry.id);
        props.onDrag(true);
      }}
      onDragEnd={() => props.onDrag(false)}
    >
      <span className="media-card-line">
        {draggable && (
          <span className="grip" aria-hidden="true">
            ::
          </span>
        )}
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

const FILESYSTEM = "storage.filesystem";

/** A Probe of the typed folder's filesystem: running, then what it found. */
type Probed = { state: "running" } | { state: "found" } | { state: "unsure" } | { state: "failed"; why: string };

function ProbeMark({ probed }: { probed?: Probed }) {
  switch (probed?.state) {
    case undefined:
      return null;
    case "running":
      return <Spinner label={PROBE_LABEL.running} />;
    case "found":
      return (
        <span className="probe-found" role="img" aria-label={PROBE_LABEL.found}>
          ✓
        </span>
      );
    case "unsure":
      return (
        <span className="nowrap">
          {PROBE_LABEL.unsure}
          <Help tip="storage.unsure" about={PROBE_LABEL.unsure} />
        </span>
      );
    case "failed":
      return (
        <span className="nowrap trouble">
          {PROBE_LABEL.failed}
          <Help text={probed.why} about={PROBE_LABEL.failed} />
        </span>
      );
  }
}

/**
 * Add (no `id`) or edit one Media path: it saves the Library item with it in place, or last when new. `onDone` has
 * the Media paths saved, or nothing on Cancel.
 */
function MediaPathDialog(props: {
  id?: string;
  /** Opens with one rule of this Kind added. */
  kind?: RuleKind;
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
  const [probed, setProbed] = useState<Probed>();
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(adding ? value : before, key) }),
    write: (key, next) => write(withAt(value, key, next) as Record<string, unknown>),
    pinned: (key) => at(value, key) !== undefined,
    ...lookup,
    input: (input) =>
      input.field.key !== FILESYSTEM ? undefined : (
        <span className="probe-line">
          <Input field={input.field} value={input.value} disabled={input.disabled} label={input.field.key} describedBy={input.describedBy} errors={input.errors} onChange={input.onChange} />
          <ProbeMark probed={probed} />
          {(probed === undefined || probed.state === "failed") && (
            <button
              type="button"
              disabled={folder === "" || input.disabled}
              onClick={() => {
                setProbed({ state: "running" });
                void call<MediaPathCheckOutput>("media_path_check", { path: folder, ...(adding ? {} : { media_path_id: id }) }).then(
                  (checked) => {
                    const found = checked.filesystem;
                    if (!found) return setProbed({ state: "failed", why: checked.overlaps ?? checked.error ?? "" });
                    input.onChange(found.kind);
                    setProbed({ state: found.unsure ? "unsure" : "found" });
                  },
                  (error: unknown) => setProbed({ state: "failed", why: toOperationError(error).message }),
                );
              }}
            >
              {PROBE_LABEL.probe}
            </button>
          )}
        </span>
      ),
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
  const filesystem = storage?.fields.find((child) => child.key === FILESYSTEM);
  const rules = (Array.isArray(at(value, "placement")) ? at(value, "placement") : []) as PlacementRule[];
  // Dropped on a Kind's column: the editor opens edited, with one rule of that Kind.
  useEffect(() => {
    if (props.kind) write(withAt(value, "placement", [...rules, { kind: props.kind }]) as Record<string, unknown>);
  }, []);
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
  // A result is the folder's it probed.
  useEffect(() => setProbed(undefined), [folder]);
  const savedFolder = at(before, "path");
  const { checks, check } = useFolderCheck([folder], adding ? undefined : id);
  const savedHere = folder !== "" && folder === savedFolder;
  const overlaps = overlapOf(checks[folder], savedHere);
  // As onboarding's step: a folder is added or moved only once it is found and overlaps nothing (BEHAVIORS 8.10).
  const folderReady = folder !== "" && (savedHere || (checks[folder]?.folder === true && !overlaps));
  return (
    <DraftDialog
      label={adding ? "Add Media path" : id}
      head={
        adding ? (
          <div className="dialog-head">
            <h2>
              Add Media path <Help tip="storage.scan_reads_only" about="Add Media path" />
            </h2>
          </div>
        ) : undefined
      }
      name={id}
      dirty={adding ? !same(added, BLANK_MEDIA_PATH) : draft.changes > 0}
      submit={adding ? "Add" : "Save"}
      ready={id !== "" && !taken && folderReady}
      onClose={() => props.onDone()}
    >
      <HintScope value="library.media_paths.">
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
            changed={!adding && !same(rules, at(before, "placement") ?? [])}
            errors={errors.filter((error) => error.field === `${own}.placement`).map((error) => error.message)}
            rowError={(index) => errors.find((error) => error.field.startsWith([own, "placement", index, ""].join(".")))?.message}
            onChange={(next) => write(withAt(value, "placement", next) as Record<string, unknown>)}
          />
        )}
        {filesystem && <FieldEditor field={filesystem} access={access} />}
      </HintScope>
      <HintScope value="library.">
        {unset.map((child) => (
          <FieldEditor key={child.key} field={child} access={library} />
        ))}
      </HintScope>
    </DraftDialog>
  );
}

/** Placement rules, one row each with the bin, and Add under them for an empty row. */
export function Rules(props: {
  id: string;
  field: Field;
  rules: PlacementRule[];
  tags: string[];
  errors: string[];
  changed?: boolean;
  /** What no rule means, where it is not none. */
  empty?: string;
  /** What a save refused of one row. */
  rowError?: (index: number) => string | undefined;
  onChange: (rules: PlacementRule[]) => void;
}) {
  const { id, field, rules, onChange } = props;
  // Each row's own key, so a row removed above another leaves its typed Tags in place.
  const next = useRef(0);
  const [keys, setKeys] = useState<number[]>([]);
  // The row Add made: its Kind takes focus.
  const [added, setAdded] = useState<number>();
  const rowKeys = keys.length === rules.length ? keys : rules.map(() => next.current++);
  if (rowKeys !== keys) setKeys(rowKeys);
  const set = (index: number, rule: PlacementRule) => onChange(rules.map((other, at) => (at === index ? rule : other)));
  return (
    <div className={`field${props.changed ? " changed" : ""}${props.errors.length > 0 ? " invalid" : ""}`} data-key={field.key}>
      <FieldKey name={field.key}>
        <HelpMark field={field} name={field.key} />
      </FieldKey>
      <div className="field-value rules">
        {rules.length === 0 && props.empty && <span className="muted">{props.empty}</span>}
        {rules.length > 0 && (
          <ul className="rule-rows">
            {rules.map((rule, index) => (
              <RuleRow
                key={rowKeys[index]}
                fresh={rowKeys[index] === added}
                error={props.rowError?.(index)}
                list={`rule-tags-${id}-${rowKeys[index]}`}
                n={index + 1}
                rule={rule}
                tags={props.tags}
                onChange={(next) => set(index, next)}
                onRemove={() => {
                  setKeys(rowKeys.filter((_, at) => at !== index));
                  onChange(rules.filter((_, at) => at !== index));
                }}
              />
            ))}
          </ul>
        )}
        <ButtonSecondary
          label="Add rule"
          onClick={() => {
            const key = next.current++;
            setKeys([...rowKeys, key]);
            setAdded(key);
            // Kind not picked yet: a save refuses it at its row.
            onChange([...rules, {} as PlacementRule]);
          }}
        >
          Add
        </ButtonSecondary>
        {props.errors.map((error) => (
          <FieldError key={error}>{error}</FieldError>
        ))}
      </div>
    </div>
  );
}

/** One rule: its Kind, then Tags suggested from those Titles have. */
function RuleRow(props: { fresh: boolean; error?: string; list: string; n: number; rule: PlacementRule; tags: string[]; onChange: (rule: PlacementRule) => void; onRemove: () => void }) {
  const { rule } = props;
  // As typed, so a space between two Tags stays while the rule keeps them parsed.
  const [typed, setTyped] = useState((rule.tags ?? []).join(" "));
  const withTags = (kind: RuleKind | undefined, text: string) => {
    const tags = tagsOf(text);
    return { ...(kind ? { kind } : {}), ...(tags.length > 0 ? { tags } : {}) } as PlacementRule;
  };
  return (
    <li className="rule-row">
      <select aria-label={`Kind of rule ${props.n}`} autoFocus={props.fresh} value={rule.kind ?? ""} onChange={(event) => props.onChange(withTags(event.target.value as RuleKind, typed))}>
        {!rule.kind && <option value="" />}
        {RULE_KINDS.map((option) => (
          <option key={option} value={option}>
            {kindWord(option)}
          </option>
        ))}
      </select>
      <input
        aria-label={`Tags of rule ${props.n}`}
        placeholder="Tags"
        list={props.list}
        value={typed}
        onChange={(event) => {
          setTyped(event.target.value);
          props.onChange(withTags(rule.kind, event.target.value));
        }}
      />
      <datalist id={props.list}>
        {tagSuggestions(typed, props.tags).map((suggestion) => (
          <option key={suggestion} value={suggestion} />
        ))}
      </datalist>
      <BinButton label={`Remove rule ${props.n}`} onClick={props.onRemove} />
      {props.error && <FieldError>{props.error}</FieldError>}
    </li>
  );
}
