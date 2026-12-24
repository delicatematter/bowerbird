// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { MoveArrows, type Moved } from "../move-arrows";
import { CONNECTION_COLUMNS, ColumnTable } from "../columns";
import { Fragment, useEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { call, type OperationError } from "../api";
import { BinButton } from "../bin";
import { AskDelete } from "../delete";
import { useRefusal } from "../form-hold";
import { Empty, ErrorBox, ItemTrouble, KindMark, Loading, Spinner, PathName, announceChange, toOperationError, useLibraryConfig, useLoad, useMediaPaths, refusalWords, When } from "../common";
import { SWITCH_PATH } from "../compare";
import { NotFound } from "../not-found";
import { FolderState, folderOf, overlapOf, useFolderCheck } from "../folder-check";
import { BrowseFolder } from "../folder-pick";
import { Link, redirect, useLocation } from "../router";
import { foundFor, probeOf, type Probed, type Settled } from "../filesystem-probe";
import { RULE_KINDS, defaultKey, kindSwitched, kindsWord, libraryChanges, libraryWithout, movedPast, put, tagsOf, tagsText, takes, withRulesOf, type RuleKind } from "../placement-rules";
import { refusalLabel, refusalWords as scanRefusalWords } from "../scan";
import { AddressCell } from "../address-cell";
import { DraftProvider, FieldEditor, Input, PlainRow, PinnedText, useSecretList, FieldError, FieldKey, HelpMark, RequiredMark, SecretNamesUnder, errorLookup, useDraft, type Access } from "../fields";
import { defaults, same } from "../draft";
import { storedOn, turned } from "../lets-encrypt";
import { inShadow } from "../nav";
import { DraftDialog, DraftPage } from "../form";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { ExplainPanel } from "../explain-placement";
import { useFocusBack } from "../panel";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { Checkbox } from "../checkbox";
import { TagsBox } from "../tags-box";
import { ConnectButton } from "../connect-button";
import { askRow, reachedAsked, useReachTest } from "../reach";
import { AskedMark, AskingButton, ButtonPrimary, ButtonSecondary } from "../button";
import { at, withAt } from "../tree";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  Field,
  FilesystemPreset,
  Item,
  JellyfinTestOutput,
  MediaPathStatus,
  Mode,
  PlexTestOutput,
  Reached,
  PlacementRule,
  SaveFieldError,
  SessionState,
  SettingsGetOutput,
  SystemInfoOutput,
} from "../types";
import {
  CERTIFICATE_WORDS,
  EXPLAIN_LABEL,
  FILESYSTEM_LABEL,
  FOLDER_STATE_LABEL,
  SWITCH_TO_ACTIVE,
  UNSORTED_LABEL,
  PROBE_LABEL,
  NOT_SET,
  NOT_VALID_YAML,
  OIDC,
  OIDC_ENABLED,
  OIDC_WORD,
  PASSWORD_ENABLED,
  PASSWORD_LIMITS,
  ALLOWED_DOMAINS,
  ALLOWED_EMAILS,
  ALLOWS_NO_ONE,
  REQUIRED,
  SHADOW,
  ordinal,
  wholeCountOf,
  configItemWords,
  configKindMany,
  configKindOne,
  capitalized,
  countOf,
  everyOther,
  groupWords,
  kindWord,
  typedName,
  shownError,
} from "../words";
import { Help, HintScope, tipText } from "../help";
import { rowClick, TableRow } from "../table-row";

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
const APART = ["server", "matching"];

/** Every setting homed on `page`, by section, as fields; with `only`, just those keys in that order, in one panel. `title` stands in for a group's own. */
/** `after`: rows that are no setting, drawn after `only`'s in its group. `under`: what acts on a section, below its fields. */
export function SettingValues({ page, only, needs, title, add, after, under }: { page: SettingsPage; only?: string[]; needs?: string[]; title?: ReactNode; add?: ReactNode; after?: ReactNode; under?: Record<string, ReactNode> }) {
  if (HOMES[page].settings.length === 0) return null;
  return <Values page={page} only={only} needs={needs} title={title} add={add} after={after} under={under} />;
}

/** Just the settings `only`, as rows of a panel around them. `needs`: those that have to be given here, though the setting is optional. */
export function SettingRows({ page, only, needs }: { page: SettingsPage; only: string[]; needs?: string[] }) {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const access = settingsAccess(loaded.value, draft, page);
  if (needs) access.given = (key) => (needs.includes(key) ? [draft.secrets[key], access.read(key).value].some((value) => value != null && value !== "") : undefined);
  return only.flatMap((key) => {
    const field = fieldAt(loaded.value.fields, key);
    return field ? [<FieldEditor key={key} field={field} access={access} />] : [];
  });
}

/** `?key=server.mode` lands on that field once the page is `ready`. */
function useLanding(ready: boolean) {
  const landing = useLocation().query.get("key");
  useEffect(() => {
    if (!ready || !landing) return;
    const field = document.querySelector(`[data-key="${CSS.escape(landing)}"]`);
    field?.scrollIntoView({ block: "center" });
    field?.querySelector<HTMLElement>("input, select, button")?.focus({ preventScroll: true });
  }, [ready, landing]);
}

function Values({ page, only, needs, title, add, after, under }: Parameters<typeof SettingValues>[0]) {
  const loaded = useSettings();
  const draft = useDraft();
  const library = useLibraryConfig();
  useLanding(loaded.status === "ready" && !only);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields } = loaded.value;
  const access = settingsAccess(loaded.value, draft, page);
  if (only) {
    return (
      <SettingsGroup title={title} add={add}>
        <SettingRows page={page} only={only} needs={needs} />
        {after}
      </SettingsGroup>
    );
  }
  const sections = fields.filter(
    (section) => !APART.includes(section.key) && homedOn(section, page) && section.fields.some((field) => !APART.includes(field.key) && homedOn(field, page)),
  );
  // A Library item, once there is one, stands above these and has the Save bar.
  const first = draft.bar && library.status === "ready" && !library.value.kinds[0]?.items.some((item) => item.id === LIBRARY);
  return (
    <>
      {sections.map((section, index) => (
        <Fragment key={section.key}>
          <SettingsGroup title={title ?? groupWords(section.key)} add={first && index === 0 && draft.bar} data-section={section.key}>
            {first && index === 0 && draft.failed && <ErrorBox error={draft.failed} />}
            {section.fields.map((field) => (APART.includes(field.key) ? null : <FieldEditor key={field.key} field={field} access={access} />))}
          </SettingsGroup>
          {under?.[section.key]}
        </Fragment>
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
 * Your Account, then Password sign-in and OIDC, a section each. A switch the server would refuse from this Session is drawn disabled, its
 * `?` saying why: password sign-in turns off only from a Session OIDC made while OIDC is on, OIDC only from a password
 * Session, and on only with the DNS name. Off, OIDC keeps its fields for turning on again.
 */
export function SignInMethods({ signIn, account, lists, password }: { signIn: SessionState; account: ReactNode; /** Users and Tokens, above the settings so a laptop shows them whole. */ lists: ReactNode; password: (on: boolean) => ReactNode }) {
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
  const named = access.read("server.public_url").value != null;
  const passwordLock = !passwordOn ? undefined : !on ? tipText("auth.password_needs_oidc") : signIn.by_oidc ? undefined : tipText("auth.password_off", { provider: signIn.oidc ?? OIDC_WORD });
  const oidcLock = on ? (signIn.by_oidc ? tipText("auth.oidc_off") : undefined) : named ? undefined : tipText("auth.oidc_needs_name");
  const turn = (next: boolean) => {
    if (oidc.original == null) access.write(OIDC, next ? { ...(defaults(group) as object), enabled: true } : undefined);
    else access.write(OIDC_ENABLED, next);
  };
  // Stored by an older build with both lists empty: the reason shows before any save.
  const blank = (which: "value" | "original") => [ALLOWED_EMAILS, ALLOWED_DOMAINS].every((key) => ((access.read(key)[which] ?? []) as unknown[]).length === 0);
  const noOne = wasOn && blank("original") && blank("value");
  const oidcAccess: Access = {
    ...access,
    errorOf: (key) => access.errorOf(key) ?? (noOne && key === ALLOWED_EMAILS ? ALLOWS_NO_ONE : undefined),
    read: (key) => (key === OIDC_ENABLED ? { value: on, original: wasOn } : access.read(key)),
    write: (key, value) => (key === OIDC_ENABLED ? turn(value !== false) : access.write(key, value)),
  };
  return (
    <>
      <SettingsGroup title="Account">{account}</SettingsGroup>
      {lists}
      <SettingsGroup title="Password sign-in">
        <FeatureSwitch field={passwordField} access={access} lock={passwordLock} />
        {password(passwordOn)}
        {passwordOn &&
          PASSWORD_LIMITS.map((key) => {
            const field = fieldAt(fields, key);
            return field && <FieldEditor key={key} field={field} access={access} />;
          })}
      </SettingsGroup>
      <SettingsGroup
        title="OIDC"
      >
        <FeatureSwitch field={oidcField} access={oidcAccess} lock={oidcLock} />
        {on &&
          group.fields
            .filter((field) => field.key !== OIDC_ENABLED)
            .map((field) => <FieldEditor key={field.key} field={field} access={oidcAccess} above={group} />)}
        {on && <RedirectUrl publicUrl={access.read("server.public_url").value} />}
      </SettingsGroup>
    </>
  );
}

/** A feature's `<feature>.enabled`: its section's first row (rule 21). */
const FeatureSwitch = (props: Parameters<typeof Locked>[0]) => <Locked {...props} />;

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
      <div className="field-value">{address ? <PinnedText name="Redirect URL" text={address} copy /> : <span className="muted">{NOT_SET}</span>}</div>
    </div>
  );
}

/** Advanced's Server: `server` but for Let's Encrypt, which has a section of its own. */
export function Server() {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const section = fieldAt(loaded.value.fields, "server");
  if (!section) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  return (
    <SettingsGroup title="Server" data-section="server">
      {/* The metrics' one switch needs no head of its own. */}
      {section.fields.flatMap((field) => (field.key === METRICS ? field.fields : [field])).map((field) =>
        field.key === LETS_ENCRYPT || field.key === LETS_ENCRYPT_EMAIL ? null : field.key === MODE && !field.pinned && inShadow(at(loaded.value.values, MODE) as Mode) ? (
          <LeaveShadow key={field.key} />
        ) : (
          <FieldEditor key={field.key} field={field} access={access} />
        ),
      )}
    </SettingsGroup>
  );
}

/** Advanced's Matching: each `matching` safety net as a setting row. */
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
      {section.fields.map((field) => (
        <FieldEditor key={field.key} field={field} access={access} />
      ))}
    </SettingsGroup>
  );
}

const MODE = "server.mode";
const METRICS = "server.metrics";

/** `server.mode` while it is Shadow: Active is reached only through its page. */
function LeaveShadow() {
  return (
    <PlainRow name={MODE} tip={MODE} code data-key={MODE}>
      <span className="pill">{SHADOW}</span>{" "}
      <Link className="button" to={SWITCH_PATH}>
        {SWITCH_TO_ACTIVE}…
      </Link>
    </PlainRow>
  );
}

const LETS_ENCRYPT = "server.lets_encrypt";
const LETS_ENCRYPT_ENABLED = "server.lets_encrypt.enabled";
const LETS_ENCRYPT_EMAIL = "server.lets_encrypt_email";

/** What refreshes Let's Encrypt's state: a save, or a `certificate` run ending. */
const certificateChanged = (change: LiveMessage) =>
  change.kind === "event" && (change.event.name === "settings_saved" || change.event.name === "schedule_ran");

/**
 * Advanced's Let's Encrypt: its switch, which needs the DNS name, then the account's email; while on, the certificate's
 * state, expiry and failure.
 */
export function LetsEncrypt() {
  const loaded = useSettings();
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), certificateChanged);
  const draft = useDraft();
  if (loaded.status === "loading" || info.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  const enabledField = fieldAt(loaded.value.fields, LETS_ENCRYPT_ENABLED);
  const emailField = fieldAt(loaded.value.fields, LETS_ENCRYPT_EMAIL);
  if (!enabledField || !emailField) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  const enabled = access.read(LETS_ENCRYPT_ENABLED);
  const email = access.read(LETS_ENCRYPT_EMAIL);
  const wasOn = storedOn(enabled.original, email.original);
  const on = typeof enabled.value === "boolean" ? enabled.value : wasOn;
  const lock = on || access.read("server.public_url").value ? undefined : tipText("server.lets_encrypt_needs_name");
  const { state, expires_at, reason } = info.value.certificate;
  const own: Access = {
    ...access,
    // An empty email is refused before a save.
    fresh: true,
    read: (key) => (key === LETS_ENCRYPT_ENABLED ? { value: on, original: wasOn } : access.read(key)),
    write: (key, value) =>
      access.write(key, key === LETS_ENCRYPT_ENABLED ? turned(value === true, { enabled: enabled.original, email: email.original }, email.value) : value),
  };
  return (
    <SettingsGroup title="Let's Encrypt">
      <FeatureSwitch field={{ ...enabledField, nullable: false, default: false }} access={own} lock={lock} />
      {on && <FieldEditor field={{ ...emailField, nullable: false, required: true }} access={own} />}
      {on && (
        <PlainRow name="Certificate" data-key="certificate">
          <span className={state === "failed" ? "pill pill-trouble" : state === "off" ? "pill pill-off" : "pill"}>{CERTIFICATE_WORDS[state]}</span>
          {expires_at && <When at={expires_at} />}
        </PlainRow>
      )}
      {on && reason && <PlainRow name="Reason">{shownError(reason)}</PlainRow>}
    </SettingsGroup>
  );
}

/**
 * Where films and shows come from, as one switch over `metadata.films` and `metadata.shows`: on, both through the
 * relay, with its address and `children`; off, TMDB for films and TheTVDB for shows, a group each.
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
  const sources = [access.read("metadata.films"), access.read("metadata.shows")];
  const on = sources.some(({ value }) => value === "relay");
  const changed = sources.some(({ value, original }) => !same(value, original));
  const show = (key: string, more?: Partial<Field>) => {
    const field = fieldAt(fields, key);
    return field ? <FieldEditor key={key} field={{ ...field, ...more }} access={access} /> : null;
  };
  return (
    <>
      <SettingsGroup title="Relay">
        <div className={`field${changed ? " changed" : ""}`} data-key="metadata.films">
          {/* One switch over two keys: a plain name says what it picks: two stacked keys read as two settings. */}
          <FieldKey plain name="Relay">
            <Help tip="metadata.relay" about="Relay" />
            {changed && <span className="visually-hidden"> changed</span>}
          </FieldKey>
          <div className="field-value">
            <Checkbox type="switch"
              on={on}
              label="Relay"
              onChange={(next) => {
                access.write("metadata.films", next ? "relay" : "tmdb");
                access.write("metadata.shows", next ? "relay" : "tvdb");
              }}
            />
          </div>
        </div>
        {on && show("metadata.relay_url")}
        {on && children}
      </SettingsGroup>
      {!on && (
        <>
          {/* Each source reads nothing without its key. */}
          <SettingsGroup title="TMDB">
            {show("tmdb.api_key", missing("tmdb.api_key") ? { required: true, nullable: false } : undefined)}
            {show("tmdb.rate_limit.calls")}
            {show("tmdb.rate_limit.at_once")}
            {show("tmdb.rate_limit.daily", { example: null })}
          </SettingsGroup>
          <SettingsGroup title="TheTVDB">
            {show("tvdb.api_key", access.read("metadata.shows").value === "tvdb" && missing("tvdb.api_key") ? { required: true, nullable: false } : undefined)}
            {show("tvdb.pin")}
          </SettingsGroup>
        </>
      )}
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

/** The Library's default Media path for each Kind. */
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

/** A new item of `fields`: only the keys it needs. The rest follow their defaults, and read so. */
function blank(fields: Field[]): Record<string, unknown> {
  return Object.fromEntries(fields.filter((field) => field.required).map((field) => [field.key, defaults(field)]));
}

/** The one Library item's fields; never removed whole. */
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
    <SettingsGroup title={groupWords(LIBRARY)} add={draft.bar} className="config-item" data-item={`${kind}/${LIBRARY}`} data-section={LIBRARY}>
      {draft.bar && draft.failed && <ErrorBox error={draft.failed} />}
      {/* The keys are stored bare; the page shows them under their base, as every other key. */}
      <ItemFields kind={kind} id={LIBRARY} fields={schema.value.fields[kind] ?? []} file={file} base={LIBRARY} />
    </SettingsGroup>
  );
}

/**
 * How a Config item's fields read and write it in the nearest Draft. `item` is as edited; `errors` what the last save
 * refused of it.
 */
export function useItemAccess(props: { kind: string; id: string; file?: Item; input?: Access["input"]; base?: string }) {
  const { kind, id, file, input, base } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  // As its edits began; undefined for a new one, with nothing to go back to.
  const original = drafted?.original !== undefined ? drafted.original : file ? (file.item ?? null) : undefined;
  const item = drafted ? drafted.item : original;
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  const replace = (next: unknown) => draft.setItem(kind, id, next, file ? original : undefined);
  const access: Access = {
    base: base && `${base}.`,
    // A new item has nothing to differ from: none of its fields reads as changed.
    read: (key) => ({ value: at(item, key), original: at(original === undefined ? item : original, key) }),
    write: (key, value) => replace(withAt(item, key, value)),
    pinned: (key) => at(item, key) !== undefined,
    // A refusal of the file on disk stands at its field until that field, or the Secret it names, is edited.
    ...errorLookup([
      ...errors,
      ...(file?.errors ?? []).filter((error) => {
        const held = at(item, error.field);
        const secret = typeof held === "string" && held !== "" ? held : `${kind}.${id}.${error.field}`;
        return error.field !== "" && same(held, at(original, error.field)) && draft.secrets[secret] === undefined;
      }),
    ]),
    fresh: original === undefined,
    // Each Media path is edited in its own dialog, and the Defaults on their cards (`MediaPaths`).
    shows: (field) => !(kind === LIBRARY && (field.key === "media_paths" || DEFAULT_KEYS.includes(field.key))),
    input,
    media_paths: kind === LIBRARY ? (mediaPathList(at(item, "media_paths")) ?? []).map(idOf) : undefined,
  };
  return { access, item, original, drafted, errors, replace };
}

/** What refused a Config item, on disk or in the last save, that no field of `fields` shows beside it. `base` as `Access.base`. */
export function ItemErrors({ file, errors, fields, elsewhere = [], base = "" }: { file?: Item; errors: SaveFieldError[]; fields: Field[]; elsewhere?: string[]; base?: string }) {
  const placed = (error: { field: string }) =>
    elsewhere.includes(error.field) || fields.some((field) => error.field === field.key || error.field.startsWith(`${field.key}.`));
  return (
    <>
      {[...(file?.errors ?? []), ...errors].filter((error) => !placed(error)).map((error, index) => (
        <FieldError key={index} aside field={error.field && `${base}${error.field}`}>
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
              <Locked key={field.key} field={field} access={access} />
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

/** Servers of `kind`, each with whether it answers: tested when drawn, and by its Connect. */
function TestedRows(props: { kind: string; items: Item[]; onEdit: (id: string) => void }) {
  const { kind } = props;
  const { answer, testing, failed, test } = useReachTest<Tested>(TESTS[kind]);
  return (
    <>
      <ColumnTable columns={CONNECTION_COLUMNS} className="stack config-rows">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Address</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {props.items.map((file) => (
            <ConfigRow
              key={file.id}
              kind={kind}
              file={file}
              onEdit={() => props.onEdit(file.id)}
              address={addressOf(file)}
              connect={{ connect: askRow(test, (tested) => answersOf(tested)[file.id]), known: reachedAsked(answer && answersOf(answer)[file.id], failed, testing) }}
            />
          ))}
        </tbody>
      </ColumnTable>
    </>
  );
}

/** A server's `url`, as its file holds it; empty when the file has none. */
function addressOf(file: Item): string {
  const url = (file.item as { url?: unknown } | undefined)?.url;
  return typeof url === "string" ? url : "";
}

function ConfigRow(props: { kind: string; file: Item; onEdit: () => void; address?: string; connect?: Pick<Parameters<typeof ConnectButton>[0], "connect" | "known"> }) {
  const { kind, file } = props;
  const id = file.id;
  const actions = (
    <>
      <button type="button" aria-label={`Edit ${id}`} onClick={props.onEdit}>
        Edit
      </button>
      <RemoveItem kind={kind} id={id} />
    </>
  );
  return (
    <TableRow rowStyle="plain" data-item={`${kind}/${id}`} opens={props.onEdit}>
      <td className="row-name">
        {id}
        <ItemTrouble file={file} />
      </td>
      {props.address !== undefined && <AddressCell url={props.address} />}
      <td className="row-actions">
        {props.connect ? (
          <ConnectButton name={id} {...props.connect}>
            {actions}
          </ConnectButton>
        ) : (
          actions
        )}
      </td>
    </TableRow>
  );
}

/** Delete for a Config item on disk, in its row; its own page has `RemovePageItem`. */
export function RemoveItem({ kind, id, name }: { kind: string; id: string; name?: string }) {
  return (
    <BinButton
      what={`${configKindOne(kind) ?? kind} ${name ?? id}`}
      onDelete={async () => {
        await saveSettings({ config: [{ kind, id, item: null }] });
      }}
    />
  );
}

/** Delete at the foot of an item's own page: `to`, its list, follows. `children`: what else goes. */
export function RemovePageItem({ kind, id, name, to, disabled, children }: { kind: string; id: string; name: string; to: string; disabled?: boolean; children?: ReactNode }) {
  return (
    <div className="page-remove">
      <AskDelete
        what={`${configKindOne(kind) ?? kind} ${name}`}
        onDelete={async () => {
          await saveSettings({ config: [{ kind, id, item: null }] });
          // Past the leave guard: unsaved edits to a deleted item have nothing to keep.
          redirect(to);
        }}
        button={(ask) => (
          <button type="button" aria-label={`Delete ${name}`} disabled={disabled} onClick={ask}>
            Delete…
          </button>
        )}
      >
        {children}
      </AskDelete>
    </div>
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
  const [problem, leave] = useRefusal(!adding ? undefined : name === "" ? REQUIRED : taken ? "taken" : undefined, name);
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
  if (back && !adding && list.status === "ready" && !file) return <NotFound />;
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
  const ready = !!fields && id !== "";
  const named = configItemWords(kind, id) ?? id;
  const label = adding ? `Add ${one}` : named;
  return back ? (
    <DraftPage title={adding ? label : id} back={back} submit={adding ? "Add" : "Save"} ready={ready} after={props.after}>
      {body}
    </DraftPage>
  ) : (
    <DraftDialog
      label={label}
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
  said?: SaidOfPath;
  /** Edited in a Library not saved yet. */
  changed?: boolean;
};

/** What setup says of a Media path: its folder's state now, the filesystem of one that is found, what Radarr and Sonarr have there, and what refused it. */
export type SaidOfPath = { state?: ReactNode; filesystem?: FilesystemPreset; theirs?: ReactNode; refused?: ReactNode };

/** One Kind's column: the Media paths with a rule for it, in Config's order, then its Default. */
type Column = { kind: string; cards: Placed[]; defaultId?: string; fallback?: Placed };

function columnsOf(kinds: readonly string[], placed: Placed[], item: unknown): Column[] {
  return kinds.map((kind) => {
    const set = at(item, defaultKey(kind));
    const defaultId = typeof set === "string" ? set : undefined;
    const taking = placed.filter((entry) => entry.rules.some((rule) => rule.kind === kind));
    return { kind, cards: taking, defaultId, fallback: placed.find((entry) => entry.id === defaultId) };
  });
}

/** The folder the Library gives a Media path. */
const folderIn = (item: unknown, id?: string): string | undefined => {
  const path = at(mediaPathList(at(item, "media_paths"))?.find((entry) => idOf(entry) === id), "path");
  return typeof path === "string" ? path : undefined;
};

/** A card's or Default card's move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = Moved & { id: string; kind: string };

/**
 * The Media paths as a board: a column per Kind, each its cards in Config's order and its Default last, then
 * those that take nothing new. The one form adds and edits one. Setup's step is the same board: `page` puts its name and
 * buttons in the page's head, and `held` is a Library not saved yet, which every change goes to in place of a save.
 */
export function MediaPaths(props: {
  kinds?: readonly string[];
  page?: boolean;
  /** `from`: the Library as its edits began. */
  held?: { item: Record<string, unknown>; from: Record<string, unknown>; onChange: (item: Record<string, unknown>) => void };
  said?: (id: string) => SaidOfPath;
  onRemoved?: (id: string) => void;
}) {
  const { held } = props;
  const kinds = props.kinds ?? RULE_KINDS;
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const [explained, setExplained] = useState(false);
  // The page's Draft: unsaved edits of the Library item's own fields.
  const page = useDraft();
  const shown = useLocation().query.get("media_path");
  // `use`: an Unsorted Media path put to use for these Kinds, so its editor opens with them on.
  const [open, setOpen] = useState<{ id?: string; use?: RuleKind[] }>();
  const [refused, setRefused] = useState<OperationError>();
  // A move, removal or new Default shows at once, and the next one builds on it before the save's reload.
  const [sent, setSent] = useState<Record<string, unknown>>();
  // Saves go one after another, so a quick second move is not lost to the first.
  const queue = useRef<{ last: Promise<void>; waiting: number }>({ last: Promise.resolve(), waiting: 0 });
  // The card last moved, so its arrow keeps focus after React reorders the cards.
  const [moving, setMoving] = useState<Moving>();
  const stored = list.status === "ready" ? list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY) : undefined;
  const savedItem: Item | undefined = held ? { id: LIBRARY, item: held.item, errors: [] } : stored;
  useEffect(() => {
    if (queue.current.waiting === 0) setSent(undefined);
  }, [list.status === "ready" ? list.value : undefined]);
  const ready = loaded.status === "ready" && list.status === "ready";
  useEffect(() => {
    if (shown) document.querySelector(`[data-media-path="${CSS.escape(shown)}"]`)?.scrollIntoView({ block: "start" });
  }, [shown, ready]);
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  // An unreadable Library file is fixed on disk, not here.
  const addable = list.status === "ready" && schema.status === "ready" && savedItem?.item !== null;
  const add = addable && <ButtonPrimary label="Add Media path" onClick={() => setOpen({})}>Add</ButtonPrimary>;
  // With none there is nothing to explain.
  const none = loaded.status === "ready" && loaded.value.media_paths.length === 0 && !mediaPathList(at(held?.item ?? sent ?? savedItem?.item, "media_paths"))?.length;
  const changes = held && libraryChanges(held.from, held.item);
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const item = held?.item ?? sent ?? mapping(savedItem?.item) ?? {};
    const media_paths = mediaPathList(at(item, "media_paths"));
    const statuses = loaded.value.media_paths;
    const ids = [...new Set([...(media_paths ?? []).map(idOf), ...(held ? [] : statuses.map((status) => status.media_path_id))])];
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
        said: props.said?.(id),
        changed: held && changes?.paths.includes(id),
      };
    });
    // Only what `next` changes: a move saves the order, a new Default its key.
    const save = (next: Record<string, unknown>, onSaved?: () => void) => {
      if (held) return held.onChange(next);
      setSent(next);
      setRefused(undefined);
      queue.current.waiting++;
      queue.current.last = queue.current.last
        .then(() => saveSettings({ config: [{ kind: LIBRARY, id: LIBRARY, item: next, was: item }] }))
        .then(
          () => {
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
    // The page's own save judged the Default its edits began on: a new one since answers it.
    const judged = page.items[`${LIBRARY}/${LIBRARY}`]?.item;
    const defaultError = (kind: string) =>
      [...page.errors.filter((error) => error.kind === LIBRARY && same(at(judged, defaultKey(kind)), at(item, defaultKey(kind)))), ...(savedItem?.errors ?? [])].find((error) => error.field === defaultKey(kind))?.message;
    const move = (kind: string, cards: Placed[], index: number, by: -1 | 1) => {
      const entries = media_paths ?? [];
      const find = (id: string) => entries.find((entry) => idOf(entry) === id);
      const [entry, past] = [find(cards[index].id), find(cards[index + by].id)];
      if (!entry || !past) return;
      save({ ...item, media_paths: movedPast(entries, entry, past, by) });
      setMoving((last) => ({ id: entry.id as string, kind, by, n: (last?.n ?? 0) + 1 }));
    };
    const remove = (id: string, defaults: Record<string, string>) => save(libraryWithout(item, id, defaults), () => props.onRemoved?.(id));
    const change = (kind: string, id: string) =>
      save({ ...item, [defaultKey(kind)]: id });
    // The first place a Media path shows keeps its controls' plain names; a later one names its column.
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
              return (
                <section key={kind} className="media-column" data-kind={kind}>
                  <h3 className="media-column-head">
                    {capitalized(kindsWord(kind))}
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
                    suffix={fallback ? suffix(fallback.id, `${kind} default`, everyOther(kind)) : ""}
                    error={defaultError(kind)}
                    changed={fallback?.changed || changes?.defaults.some((one) => one === kind)}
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
                {UNSORTED_LABEL}
                <Help tip="storage.unsorted" about={UNSORTED_LABEL} />
              </span>
            </h3>
            <ul className="media-cards">
              {tray.map((entry) => (
                <TrayCard
                  key={entry.id}
                  entry={entry}
                  kinds={kinds as readonly RuleKind[]}
                  onUse={(use) => setOpen({ id: entry.id, use })}
                  onEdit={() => setOpen({ id: entry.id })}
                  removal={removal(entry, "")}
                />
              ))}
            </ul>
          </section>
        )}
        {open && mediaPathField && (
          <MediaPathDialog
            id={open.id}
            use={open.use}
            field={mediaPathField}
            defaults={(schema.value.fields.library ?? []).filter((child) => DEFAULT_KEYS.includes(child.key))}
            file={savedItem}
            folder={folderIn(stored?.item, open.id)}
            keep={held && (async (next, id) => {
              // Asked of the save itself, for this Media path alone: another may still have no folder here.
              const refused = await saveSettings({ config: [{ kind: LIBRARY, id: LIBRARY, item: next, was: stored?.item }], plan: true }).then(() => [], refusedFieldsOrThrow);
              const own = refused.filter((error) => error.field.startsWith(`media_paths.${id}.`));
              if (own.length === 0) held.onChange(next);
              return own;
            })}
            tags={loaded.value.tags}
            onDone={(saved) => {
              setOpen(undefined);
              // A saved list answers what a refused Remove or move said of the one before.
              if (saved) setRefused(undefined);
            }}
          />
        )}
      </>
    );
  };
  const actions = (
    <>
      {!none && (
        <button type="button" aria-pressed={explained} onClick={() => setExplained(!explained)}>
          {EXPLAIN_LABEL}
        </button>
      )}
      {add}
    </>
  );
  const title = (
    <>
      Media paths <MediaPathOrderHelp />
    </>
  );
  return (
    <>
      {props.page ? <PageHead title={title} actions={actions} /> : <ListHead title={title} add={actions} />}
      {body()}
    </>
  );
}

/** The word for a filesystem that shares blocks: every one but Plain. */
const sharesBlocks = (filesystem?: FilesystemPreset | null) => (filesystem && filesystem !== "plain" ? { word: FILESYSTEM_LABEL[filesystem], tip: "storage.shares_blocks" } : undefined);

type Method = { word: string; tip?: string; detail?: string; trouble?: string };

/** A Media path's filesystem where it shares blocks, or why nothing can be put there; nothing for a hard link. */
function methodOf(status?: MediaPathStatus): Method | undefined {
  // The server gives no effective methods only to a Media path its probe found read-only.
  const first = status?.effective_methods[0];
  const probe = status?.probe;
  if (status !== undefined && first === undefined) return { word: FOLDER_STATE_LABEL.read_only, detail: probe?.error ?? undefined, trouble: "trouble" };
  if (probe?.error) return { word: FOLDER_STATE_LABEL.failed, detail: probe.error, trouble: "trouble" };
  return first === "block_share" || first === "reflink" ? sharesBlocks(status?.storage.filesystem) : undefined;
}

/** Its scan's refusal, as the Library head reads it, then `methodOf`. In setup, its folder's state now. */
function PathState({ entry: { id, status, said }, suffix }: { entry: Placed; suffix: string }) {
  const method: Method | undefined = said?.state ? sharesBlocks(said.filesystem) : methodOf(status);
  const refused = !said?.state && status?.refused && !status.scanning ? status.refused : undefined;
  return (
    <>
      {said?.state && <span className="nowrap media-method">{said.state}</span>}
      {refused && (
        <span className="nowrap media-method">
          <span className="trouble">{refusalLabel(refused)}</span>
          <Help text={scanRefusalWords(refused)} about={`${refusalLabel(refused)} on ${id}${suffix}`} />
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

/** Its name, with the edited mark while a change to it, or to the Default it is, is not saved. */
function PathId({ entry, changed = entry.changed }: { entry: Placed; changed?: boolean }) {
  return (
    <span className={changed ? "row-name tone-pending" : "row-name"}>
      {entry.id}
      {changed && <span className="visually-hidden"> changed</span>}
    </span>
  );
}

/** Its folder, then the films and shows in it; in setup, those Radarr and Sonarr have there. */
function PathHolds({ entry: { path, status, said } }: { entry: Placed }) {
  const held = (["film", "show"] as const).map((kind) => ({ kind, count: status?.held[`${kind}s`] ?? 0 })).filter(({ count }) => count > 0);
  return (
    <>
      {path && <PathName path={path} />}
      {said?.theirs ??
        held.map(({ kind, count }) => (
          <span key={kind} className="kind media-holds">
            <KindMark kind={kind} decorative />
            {wholeCountOf(count, kind)}
          </span>
        ))}
    </>
  );
}

/** What a Media path takes, by rule or as a default, when that is only Kinds other than `kind`. */
function otherKinds(kind: string, entry: Placed): string | undefined {
  const takes = [...new Set([...entry.rules.map((rule) => rule.kind), ...(entry.status?.default_for ?? [])])];
  if (takes.includes(kind as RuleKind)) return undefined;
  return takes.map(kindsWord).join(", ");
}

/** A Media path's Tags for one Kind; `+` joins those one rule needs together. */
function RuleTags({ rules, kind }: { rules: PlacementRule[]; kind: string }) {
  const own = rules.filter((rule) => rule.kind === kind);
  if (own.some((rule) => !rule.tags?.length)) return null;
  return (
    <span className="media-tags">
      {own.map((rule, index) => (
        <Fragment key={index}>
          {(rule.tags ?? []).map((tag, at) => (
            <Fragment key={tag}>
              {at > 0 && <span className="muted">+</span>}
              <span className="tag">{tag}</span>
            </Fragment>
          ))}
        </Fragment>
      ))}
    </span>
  );
}

type Removal = {
  id: string;
  /** Where this Remove is, beside its Media path's name: empty where the Media path first shows. */
  named: string;
  others: { id: string }[];
  /** The Kinds whose Default it is: the confirm picks the next one of each. */
  defaultOf: string[];
  status?: MediaPathStatus;
  /** As `Delete.onDelete`: a promise keeps the dialog open until it ends. */
  onRemove: (defaults: Record<string, string>) => unknown;
};

/** The last Media path cannot go; a Default goes in one save with the Default picked in its place (BEHAVIORS 8.32). */
function RemovePath(props: Removal) {
  const { id, named, others, defaultOf, status } = props;
  const [picked, setPicked] = useState<Record<string, string>>({});
  const what = `Media path ${id}`;
  if (others.length === 0) {
    return (
      <span className="nowrap">
        <BinButton word="Remove" what={what} onDelete={() => undefined} disabled />
        <Help tip="storage.last" about={`Remove ${what}${named}`} />
      </span>
    );
  }
  const refused = status?.remove_refused ?? [];
  const held = status && status.held.files > 0 ? status.held : undefined;
  const chosen = Object.fromEntries(defaultOf.map((kind) => [defaultKey(kind), picked[kind] ?? others[0].id]));
  return (
    <BinButton word="Remove" what={what} refused={refused.length > 0 ? <p>{refusalWords(refused)}</p> : undefined} onDelete={() => props.onRemove(chosen)}>
      {held && (
        <p>
          {countOf(held.titles, "Title")} · on disk · in Library · not scanned
        </p>
      )}
      {defaultOf.map((kind) => (
        <label key={kind}>
          {everyOther(kind)} →{" "}
          <select aria-label={`${everyOther(kind)} then`} value={chosen[defaultKey(kind)]} onChange={(event) => setPicked({ ...picked, [kind]: event.target.value })}>
            {others.map((other) => (
              <option key={other.id} value={other.id}>
                {other.id}
              </option>
            ))}
          </select>
        </label>
      ))}
    </BinButton>
  );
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
  /** The other Kinds' columns it shows in. */
  also: string[];
  suffix: string;
  onEdit: () => void;
  removal: Removal;
}) {
  const { entry, kind, suffix } = props;
  const { id } = entry;
  const column = capitalized(kindsWord(kind));
  return (
    <li className="media-card" data-media-path={id} {...rowClick(entry.editable && props.onEdit)}>
      <MoveArrows place={ordinal(props.position)} name={id} within={` in ${column}`} movable={entry.editable} up={props.up} down={props.down} moved={props.moved} onFocused={props.onFocused} />
      <span className="media-card-line">
        <PathId entry={entry} />
        <RuleTags rules={entry.rules} kind={kind} />
      </span>
      <span className="row-actions">
        {entry.editable && (
          <>
            <button type="button" aria-label={`Edit Media path ${id}${suffix}`} onClick={props.onEdit}>
              Edit
            </button>
            <RemovePath {...props.removal} />
          </>
        )}
      </span>
      <span className="media-card-line media-card-sub">
        <PathHolds entry={entry} />
        <PathState entry={entry} suffix={suffix} />
        {props.also.length > 0 && <span className="muted">· also {props.also.map(kindsWord).join(", ")}</span>}
      </span>
      {entry.said?.refused && <span className="media-card-sub">{entry.said.refused}</span>}
    </li>
  );
}

/** A Kind's Default: where what no card above takes goes. Change picks another in place, saved at once. */
function DefaultCard(props: {
  kind: string;
  /** Absent while the Library names no listed Media path as this Kind's Default. */
  entry?: Placed;
  placed: Placed[];
  suffix: string;
  onChange: (id: string) => void;
  onEdit: () => void;
  removal?: Removal;
  /** What refused this Kind's Default, in the last save or on disk. */
  error?: string;
  /** The Default or its Media path is edited, not saved. */
  changed?: boolean;
}) {
  const { kind, entry, suffix } = props;
  const [changing, setChanging] = useState(false);
  const words = everyOther(kind);
  return (
    <div className={props.error ? "media-default invalid" : "media-default"} data-media-path={entry?.id} data-kind={kind}>
      <span className="media-default-head">
        <span>
          {words}
          <Help tip={`storage.default.${kind}`} about={words} />
        </span>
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
          {entry ? <PathId entry={entry} changed={props.changed} /> : <span className="trouble">{NOT_SET}</span>}
          <span className="row-actions">
            <button type="button" aria-label={`Change ${words}`} onClick={() => setChanging(true)}>
              Change
            </button>
            {entry?.editable && (
              <>
                <button type="button" aria-label={`Edit Media path ${entry.id}${suffix}`} onClick={props.onEdit}>
                  Edit
                </button>
                {props.removal && <RemovePath {...props.removal} />}
              </>
            )}
          </span>
        </span>
      )}
      {!changing && entry && (
        <span className="media-card-line">
          <PathHolds entry={entry} />
          <PathState entry={entry} suffix={suffix} />
        </span>
      )}
      {entry?.said?.refused}
      {props.error && <FieldError>{props.error}</FieldError>}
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
            {[methodOf(other.status)?.word, otherKinds(kind, other)].filter(Boolean).join(" · ")}
          </span>
        </button>
      ))}
      <button type="button" onClick={props.onClose}>
        Cancel
      </button>
    </div>
  );
}

/** An Unsorted Media path: a button per Kind puts it to use, and one for both. */
function TrayCard(props: {
  entry: Placed;
  kinds: readonly RuleKind[];
  onUse: (kinds: RuleKind[]) => void;
  onEdit: () => void;
  removal: Removal;
}) {
  const { entry, kinds } = props;
  const uses = [...kinds.map((kind) => ({ word: `Use for ${kindsWord(kind)}`, use: [kind] })), ...(kinds.length > 1 ? [{ word: "Use for both", use: [...kinds] }] : [])];
  return (
    <li className="media-card" data-media-path={entry.id} {...rowClick(entry.editable && props.onEdit)}>
      <span className="media-card-line">
        <PathId entry={entry} />
        <PathHolds entry={entry} />
        <PathState entry={entry} suffix="" />
      </span>
      <span className="row-actions">
        {entry.editable && (
          <>
            {uses.map(({ word, use }) => (
              <ButtonSecondary key={word} label={`${word}: Media path ${entry.id}`} onClick={() => props.onUse(use)}>
                {word}
              </ButtonSecondary>
            ))}
            <button type="button" aria-label={`Edit Media path ${entry.id}`} onClick={props.onEdit}>
              Edit
            </button>
            <RemovePath {...props.removal} />
          </>
        )}
      </span>
      {entry.said?.refused && <span className="media-card-sub">{entry.said.refused}</span>}
    </li>
  );
}

const BLANK_MEDIA_PATH = { id: "", path: "" };

const FILESYSTEM = "storage.filesystem";
const DOWNLOAD_FOLDER = "download_folder";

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
  }
}

/**
 * Add (no `id`) or edit one Media path, where `put` puts it: the save changes that one, not the others. `onDone` says
 * whether it saved.
 */
function MediaPathDialog(props: {
  id?: string;
  /** Opens with these Kinds switched on. */
  use?: RuleKind[];
  field: Field;
  /** The Library's `default_for_films` and `default_for_shows`. */
  defaults: Field[];
  file?: Item;
  /** Its folder as saved, absent for one not saved yet. */
  folder?: string;
  /** Takes the Library as edited, in place of a save, with the name of the one edited; answers what it refused of it. */
  keep?: (item: Record<string, unknown>, id: string) => Promise<SaveFieldError[]>;
  tags: string[];
  onDone: (saved: boolean) => void;
}) {
  const { keep } = props;
  return (
    <DraftProvider onSaved={() => props.onDone(true)} keep={keep && ((items) => {
      const item = mapping(items[`${LIBRARY}/${LIBRARY}`]?.item) ?? {};
      return keep(item, props.id ?? idOf(mediaPathList(item.media_paths)?.at(-1)));
    })}>
      <MediaPathFields {...props} />
    </DraftProvider>
  );
}

function MediaPathFields(props: Parameters<typeof MediaPathDialog>[0]) {
  const { field, file } = props;
  const draft = useDraft();
  const adding = props.id === undefined;
  // As the edits began. None saved yet: the first Media path makes the Library item.
  const edited = draft.items[`${LIBRARY}/${LIBRARY}`];
  const base = mapping(edited?.original) ?? mapping(file?.item) ?? { media_paths: [] };
  const was = mediaPathList(at(base, "media_paths")) ?? [];
  const current = mapping(edited?.item) ?? base;
  const drafted = mediaPathList(at(edited?.item, "media_paths"));
  // No placement: what a save with only an id and a folder makes, a Media path that takes nothing new.
  const [added, setAdded] = useState<Record<string, unknown>>(BLANK_MEDIA_PATH);
  const id = adding ? idOf(added) : (props.id ?? "");
  const before = was.find((entry) => idOf(entry) === id);
  const value = adding ? added : (drafted?.find((entry) => idOf(entry) === id) ?? before);
  const listed = (name: unknown) => was.some((entry) => idOf(entry) === name);
  const taken = adding && listed(id);
  const [nameRefused, leave] = useRefusal(!adding ? undefined : id === "" ? REQUIRED : taken ? "taken" : undefined, id);
  const write = (next: Record<string, unknown>, defaults: Record<string, unknown> = {}) => {
    if (adding) setAdded(next);
    // The first one takes whatever no rule takes: there is no other.
    const usual = was.length === 0 ? Object.fromEntries(props.defaults.map((child) => [child.key, idOf(next)])) : {};
    draft.setItem(LIBRARY, LIBRARY, { ...current, ...usual, ...defaults, media_paths: put(was, next) }, file ? base : undefined);
  };
  const errors = draft.errors.filter((error) => error.kind === LIBRARY && error.id === LIBRARY);
  const own = `media_paths.${id}`;
  const lookup = errorLookup(
    errors.filter((error) => error.field.startsWith(`${own}.`)).map((error) => ({ ...error, field: error.field.slice(own.length + 1) })),
  );
  // A saved filesystem stands for its folder; any other is probed for by itself.
  const [settled, setSettled] = useState<Settled | undefined>(() => (at(before, FILESYSTEM) ? { folder: folderOf(String(at(before, "path") ?? "")), probed: false } : undefined));
  const [pressed, setPressed] = useState(false);
  const access: Access = {
    read: (key) => ({ value: at(value, key), original: at(adding ? value : before, key) }),
    write: (key, next) => write(withAt(value, key, next) as Record<string, unknown>),
    pinned: (key) => at(value, key) !== undefined,
    fresh: adding,
    ...lookup,
    input: (input) =>
      input.field.key === "path" ? (
        <>
          <Input field={input.field} value={input.value} disabled={input.disabled} label={input.field.key} describedBy={input.describedBy} errors={input.errors} onChange={input.onChange} />
          <BrowseFolder folder={folder} label={input.field.key} disabled={input.disabled} onPick={input.onChange} />
        </>
      ) : input.field.key !== FILESYSTEM ? undefined : (
        <span className="probe-line">
          <Input field={input.field} value={input.value} disabled={input.disabled} label={input.field.key} describedBy={input.describedBy} errors={input.errors} onChange={(kind) => (setSettled({ folder, probed: false }), input.onChange(kind))} />
          <span className="probe-state">
            <ProbeMark probed={probed} />
            {!probed && (unanswered || (settled && !settled.probed && (folder === "" || settled.folder === folder))) && (
              <AskingButton
                waits={pressed}
                disabled={folder === "" || input.disabled}
                onClick={() => {
                  if (pressed) return;
                  setPressed(true);
                  void recheck([folder]).then(() => {
                    setPressed(false);
                    setSettled((was) => (was?.folder === folder ? undefined : was));
                  });
                }}
              >
                {PROBE_LABEL.probe}
              </AskingButton>
            )}
            {unanswered && <AskedMark asked={{ ok: false, reason: checks[folder]?.error }} held={pressed} />}
          </span>
        </span>
      ),
  };
  // A save without both defaults is refused, so one the Library lacks is picked here, adding or editing.
  const unset = was.length === 0 ? [] : props.defaults.filter((child) => !listed(at(base, child.key)));
  const library: Access = {
    read: (key) => ({ value: at(current, key), original: at(base, key) }),
    write: (key, next) => draft.setItem(LIBRARY, LIBRARY, withAt(current, key, next) as Record<string, unknown>, file ? base : undefined),
    ...errorLookup(errors),
    // One the Library lacks: refused until picked.
    fresh: true,
    media_paths: [...was.map(idOf), ...(id === "" || listed(id) ? [] : [id])],
  };
  const storage = field.fields.find((child) => child.key === "storage");
  const placementField = field.fields.find((child) => child.key === "placement");
  const filesystem = storage?.fields.find((child) => child.key === FILESYSTEM);
  const rules = (Array.isArray(at(value, "placement")) ? at(value, "placement") : []) as PlacementRule[];
  // A rule with no Tag takes its whole Kind, as the Default does: the engine would make this one the Default.
  const kept = (Array.isArray(at(before, "placement")) ? at(before, "placement") : []) as PlacementRule[];
  const untagged = (rule: PlacementRule) => Boolean(rule.kind) && !rule.tags?.length && !kept.some((other) => same(other, rule));
  // Put to use from the board: the editor opens edited, with a rule of each Kind to fill in.
  useEffect(() => {
    if (props.use) write(props.use.reduce((entry, kind) => kindSwitched(current, base, entry, kind, true).mediaPath, value ?? {}));
  }, []);
  // The first Media path is every Default, before it has a name too.
  const first = adding && was.length === 0;
  const others = was.map(idOf).filter((name) => name !== id);
  const on = RULE_KINDS.filter((kind) => first || (value !== undefined && takes(current, value, kind)));
  // What the list of a Kind that is off still shows, and switching it on brings back.
  const [offRules, setOffRules] = useState<Partial<Record<RuleKind, PlacementRule[]>>>({});
  const rulesFor = (kind: RuleKind) => (on.includes(kind) ? rules.filter((rule) => rule.kind === kind) : (offRules[kind] ?? (isDefault(base, kind) ? [] : [{ kind }])));
  const isDefault = (library: unknown, kind: RuleKind) => id !== "" && at(library, defaultKey(kind)) === id;
  // The Defaults it is: switched off here, each names the one that takes over. Always drawn, so a switch moves nothing.
  const defaultOf = others.length === 0 ? [] : props.defaults.filter((child) => id !== "" && at(base, child.key) === id);
  // A Default needs another Media path to go to.
  const stays = (kind: RuleKind) => first || (isDefault(current, kind) && others.length === 0);
  const switchKind = (kind: RuleKind, to: boolean) => {
    const { mediaPath, defaults } = kindSwitched(current, base, value ?? {}, kind, to, to ? rulesFor(kind) : undefined);
    if (!to) setOffRules({ ...offRules, [kind]: rulesFor(kind) });
    write(mediaPath, defaults);
  };
  // Every refusal no field here draws, named by its key. Another Media path's path naming this one is the other half
  // of an overlap already under its path, so it is not read twice.
  const naming = new RegExp(`Media path ${id.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&")}(?![a-z0-9-])`);
  const half = (error: SaveFieldError) => id !== "" && /^media_paths\.[^.]+\.path$/.test(error.field) && naming.test(error.message);
  const elsewhere = errors.filter(
    (error) => !error.field.startsWith(`${own}.`) && ![...unset, ...defaultOf].some((child) => child.key === error.field) && !half(error),
  );
  const nameError = nameRefused ?? lookup.errorOf("id");
  const typedFolder = at(value, "path");
  const folder = folderOf(typeof typedFolder === "string" ? typedFolder : "");
  const { checks, check, recheck } = useFolderCheck([folder], () => (adding ? undefined : id));
  const probed = probeOf(folder, checks[folder], settled);
  const unanswered = checks[folder]?.failed === true;
  const typedDownloads = at(value, DOWNLOAD_FOLDER);
  const downloads = folderOf(typeof typedDownloads === "string" ? typedDownloads : "");
  const downloadCheck = useFolderCheck([downloads], () => undefined, true);
  const downloadOverlaps = overlapOf(downloadCheck.checks[downloads], false);
  const found = foundFor(folder, checks[folder], settled);
  useEffect(() => {
    if (!found) return;
    setSettled({ folder, probed: true });
    // Plain is what none means, so finding it where none is saved changes nothing.
    if (found !== (at(value, FILESYSTEM) ?? "plain")) write(withAt(value, FILESYSTEM, found) as Record<string, unknown>);
  }, [folder, found]);
  const savedHere = folder !== "" && folder === props.folder;
  const overlaps = overlapOf(checks[folder], savedHere);
  // As onboarding's step: a folder is added or moved only once it is found and overlaps nothing (BEHAVIORS 8.10).
  const folderReady = folder !== "" && (savedHere || (checks[folder]?.folder === true && !overlaps));
  return (
    <DraftDialog
      label={adding ? "Add Media path" : id}
      dirty={adding ? !same(added, BLANK_MEDIA_PATH) : draft.changes > 0}
      submit={adding ? "Add" : "Save"}
      ready={id !== "" && folderReady}
      onClose={() => props.onDone(false)}
    >
      <HintScope value="library.media_paths.">
        <ItemErrors errors={elsewhere} fields={[]} />
        <PlainRow name="Use for" tip={RULE_KINDS.some(stays) ? "storage.only" : undefined} data-key="use_for" changed={!adding && RULE_KINDS.some((kind) => on.includes(kind) !== (before !== undefined && takes(base, before, kind)))}>
          <span className="use-for">
            {RULE_KINDS.map((kind) => {
              const word = capitalized(kindsWord(kind));
              return (
                <span key={kind} className="switch-word">
                  <Checkbox type="switch" on={on.includes(kind)} label={word} disabled={stays(kind)} onChange={(to) => switchKind(kind, to)} />
                  <span className="kind">
                    <KindMark kind={kind} decorative />
                    {word}
                  </span>
                </span>
              );
            })}
          </span>
        </PlainRow>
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
            ) : child.key === DOWNLOAD_FOLDER ? (
              <div key={child.key} onBlur={() => downloadCheck.check(downloads)}>
                <FieldEditor field={child} access={access} />
                <p className="folder-state">
                  {downloads !== "" && <FolderState folder={downloads} check={downloadCheck.checks[downloads]} saved={false} />}
                  {downloadOverlaps && !lookup.errorOf(DOWNLOAD_FOLDER) && <FieldError>{downloadOverlaps}</FieldError>}
                </p>
              </div>
            ) : (
              <FieldEditor key={child.key} field={child} access={access} />
            ),
          )}
        {filesystem && <FieldEditor field={filesystem} access={access} />}
        {placementField && (
          <Rules
            field={placementField}
            rules={rules}
            lists={RULE_KINDS.map((kind) => ({ kind, rules: rulesFor(kind), off: !on.includes(kind) }))}
            tags={props.tags}
            changed={!adding && !same(rules, at(before, "placement") ?? [])}
            errors={errors.filter((error) => error.field === `${own}.placement`).map((error) => error.message)}
            untagged={untagged}
            rowError={(index) => errors.find((error) => error.field.startsWith([own, "placement", index, ""].join(".")))?.message}
            onChange={(next) => {
              // A Kind that is on and loses its last rule is off, with an empty row.
              setOffRules(Object.fromEntries(Object.entries(offRules).filter(([kind]) => !on.includes(kind as RuleKind))));
              write(withAt(value, "placement", next) as Record<string, unknown>);
            }}
          />
        )}
      </HintScope>
      <HintScope value="library.">
        {unset.map((child) => (
          <FieldEditor key={child.key} field={child} access={library} />
        ))}
        {defaultOf.map((child) => (
          <FieldEditor key={child.key} field={{ ...child, required: true }} access={{ ...library, fresh: false }} />
        ))}
      </HintScope>
    </DraftDialog>
  );
}

type RuleListProps = {
  rules: PlacementRule[];
  tags: string[];
  /** A rule refused, once its Tags are left, for having none. */
  untagged?: (rule: PlacementRule) => boolean;
  /** What a save refused of one row. */
  rowError?: (index: number) => string | undefined;
  onChange: (rules: PlacementRule[]) => void;
};

/** Placement rules. With `lists`, each Kind has its own, and a rule takes the Kind of the list it is in; one that is off is disabled. */
export function Rules({ field, name = field.key, errors, changed, empty, lists, ...list }: RuleListProps & {
  field: Field;
  /** The key as the page shows it. */
  name?: string;
  errors: string[];
  changed?: boolean;
  /** What no rule means, where it is not none. */
  empty?: string;
  lists?: { kind: RuleKind; rules: PlacementRule[]; off: boolean }[];
}) {
  const { rules, onChange, rowError } = list;
  return (
    <div className={`field${changed ? " changed" : ""}${errors.length > 0 ? " invalid" : ""}`} data-key={field.key}>
      <FieldKey name={name}>
        <HelpMark field={field} name={name} />
      </FieldKey>
      <div className="field-value rules">
        {rules.length === 0 && empty && <span className="muted">{empty}</span>}
        {lists ? (
          lists.map(({ kind, rules: own, off }) => (
            <div key={kind} className="rules-of">
              <span className="kind">
                <KindMark kind={kind} decorative />
                {capitalized(kindsWord(kind))}
              </span>
              <RuleList {...list} kind={kind} disabled={off} rules={own} rowError={(index) => rowError?.(rules.indexOf(own[index]))} onChange={(next) => onChange(withRulesOf(rules, kind, next))} />
            </div>
          ))
        ) : (
          <RuleList {...list} />
        )}
        {errors.map((error) => (
          <FieldError key={error}>{error}</FieldError>
        ))}
      </div>
    </div>
  );
}

/** One row a rule with the bin, and Add under them for an empty row; `kind`: every rule's, so no row asks for it. */
function RuleList({ kind, rules, onChange, disabled, ...props }: RuleListProps & { kind?: RuleKind; disabled?: boolean }) {
  // Each row's own key, so a row removed above another leaves its typed Tags in place.
  const next = useRef(0);
  const [keys, setKeys] = useState<number[]>([]);
  // The row Add made: its first box takes focus.
  const [added, setAdded] = useState<number>();
  // The row Enter opened under the last: a rule only once a Tag is typed, so left empty it refuses nothing.
  const [opened, setOpened] = useState<{ key: number; kind: RuleKind }>();
  const openedTags = useRef<HTMLInputElement>(null);
  const rowKeys = keys.length === rules.length ? keys : rules.map(() => next.current++);
  if (rowKeys !== keys) setKeys(rowKeys);
  const set = (index: number, rule: PlacementRule) => onChange(rules.map((other, at) => (at === index ? rule : other)));
  const openRow = (of: RuleKind) => (opened ? openedTags.current?.focus() : setOpened({ key: next.current++, kind: of }));
  const typeInto = (key: number, rule: PlacementRule) => {
    if (!rule.tags?.length) return setOpened({ key, kind: rule.kind as RuleKind });
    // The same key, so the field typed into stays.
    setKeys([...rowKeys, key]);
    setOpened(undefined);
    onChange([...rules, rule]);
  };
  const place = kind ? ` for ${kindsWord(kind)}` : "";
  return (
    <>
      {(rules.length > 0 || opened) && (
        <ul className="rule-rows">
          {[...rules.map((rule, index) => (
            <RuleRow
              key={rowKeys[index]}
              fresh={rowKeys[index] === added}
              error={props.rowError?.(index)}
              untagged={props.untagged?.(rule)}
              name={`rule ${index + 1}${place}`}
              fixed={kind !== undefined}
              disabled={disabled}
              rule={rule}
              tags={props.tags}
              onChange={(next) => set(index, next)}
              onEnter={openRow}
              onRemove={() => {
                setKeys(rowKeys.filter((_, at) => at !== index));
                onChange(rules.filter((_, at) => at !== index));
              }}
            />
          )), opened && (
            <RuleRow
              key={opened.key}
              tagsRef={openedTags}
              name={`rule ${rules.length + 1}${place}`}
              fixed={kind !== undefined}
              disabled={disabled}
              rule={{ kind: opened.kind }}
              tags={props.tags}
              onChange={(rule) => typeInto(opened.key, rule)}
              onEnter={openRow}
              onRemove={() => setOpened(undefined)}
            />
          )]}
        </ul>
      )}
      <ButtonSecondary
        label={`Add rule${place}`}
        disabled={disabled}
        onClick={() => {
          const key = next.current++;
          setKeys([...rowKeys, key]);
          setAdded(key);
          // A Kind not picked yet: a save refuses it at its row.
          onChange([...rules, (kind ? { kind } : {}) as PlacementRule]);
        }}
      >
        Add
      </ButtonSecondary>
    </>
  );
}

/** One rule: its Kind unless `fixed`, then Tags suggested from those Titles have. `tagsRef`: Enter opened it, so its Tags take focus. */
function RuleRow(props: { fresh?: boolean; tagsRef?: RefObject<HTMLInputElement | null>; onEnter: (kind: RuleKind) => void; error?: string; untagged?: boolean; name: string; fixed: boolean; disabled?: boolean; rule: PlacementRule; tags: string[]; onChange: (rule: PlacementRule) => void; onRemove: () => void }) {
  const { rule } = props;
  // As typed, so a comma after a Tag stays while the rule keeps them parsed.
  const [typed, setTyped] = useState(tagsText(rule.tags ?? []));
  const [known, leave] = useRefusal(props.disabled ? undefined : !rule.kind ? REQUIRED : props.untagged ? "at least one Tag" : undefined, typed);
  const error = known ?? props.error;
  // Its line keeps its room while the Kind is off, so the switch moves nothing.
  const drawn = useRef<string>(undefined);
  if (!props.disabled) drawn.current = error;
  const withTags = (kind: RuleKind | undefined, text: string) => {
    const tags = tagsOf(text);
    return { ...(kind ? { kind } : {}), ...(tags.length > 0 ? { tags } : {}) } as PlacementRule;
  };
  return (
    <li className="rule-row" onBlur={leave}>
      {!props.fixed && (
        <select aria-label={`Kind of ${props.name}`} autoFocus={props.fresh} value={rule.kind ?? ""} onChange={(event) => props.onChange(withTags(event.target.value as RuleKind, typed))}>
          {!rule.kind && <option value="" />}
          {RULE_KINDS.map((option) => (
            <option key={option} value={option}>
              {kindWord(option)}
            </option>
          ))}
        </select>
      )}
      <TagsBox
        label={`Tags of ${props.name}`}
        ref={props.tagsRef}
        autoFocus={props.tagsRef !== undefined || (props.fixed && props.fresh)}
        typed={typed}
        known={props.tags}
        disabled={props.disabled}
        onEnter={() => rule.kind && tagsOf(typed).length > 0 && props.onEnter(rule.kind as RuleKind)}
        onType={(text) => {
          setTyped(text);
          props.onChange(withTags(rule.kind, text));
        }}
      />
      <BinButton word="Remove" what={`${props.name}${typed ? `: ${typed}` : ""}`} disabled={props.disabled} onDelete={props.onRemove} />
      {drawn.current && <FieldError aside={props.disabled} held={props.disabled}>{drawn.current}</FieldError>}
    </li>
  );
}
