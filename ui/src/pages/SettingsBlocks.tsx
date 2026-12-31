// What a Settings subpage edits of Config and the settings: only the keys and Config kinds
// `settings-homes.json` gives it, each drawn from its Field.
import { MoveArrows, type Moved } from "../move-arrows";
import { CONNECTION_COLUMNS, ColumnTable, type Columns } from "../columns";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { call, type OperationError } from "../api";
import { BinButton } from "../bin";
import { deleteOf } from "../confirm";
import { useHold, useRefusal } from "../form-hold";
import { Empty, ErrorBox, ItemTrouble, KindMark, Loading, PathName, Spinner, announceChange, toOperationError, useLibraryConfig, useLoad, useChoices, useMediaPaths, refusalWords, When, withCode } from "../common";
import { SWITCH_PATH } from "../compare";
import { NotFound } from "../not-found";
import { FolderMark, folderOf, useFolderCheck } from "../folder-check";
import { downloadsAsked, folderAsked, folderReason, overlapOf } from "../folder-mark";
import { BrowseFolder } from "../folder-pick";
import { TailscaleSetup } from "../tailscale-dialog";
import { afterPress } from "../press";
import { Link, redirect, useLocation } from "../router";
import { RULE_KINDS, TAG_MAX_CHARS, addedId, kindSwitched, kindsWord, lacking, lastFor, libraryChanges, libraryWithout, movedPast, needsTag, put, sharedKinds, shares, stepPast, tagEntries, tagsFitting, tagTooLong, tagsOf, tagsText, takes, withEveryKind, withTags, type RuleKind } from "../placement-rules";
import { refusalLabel, refusalWords as scanRefusalWords } from "../scan";
import { AddressCell } from "../address-cell";
import { DraftProvider, FieldEditor, Input, LockedWhy, PlainRow, PinnedText, useSecretList, FieldError, FieldKey, HelpMark, RequiredMark, SecretNamesUnder, errorLookup, useDraft, type Access } from "../fields";
import { defaults, lastKey, same, typedSecrets, withEdit } from "../draft";
import { nameExample, nameValues } from "../naming";
import { inShadow } from "../nav";
import { DraftDialog, DraftPage } from "../form";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { Checkbox } from "../checkbox";
import { TagsBox } from "../tags-box";
import { ConnectButton } from "../connect-button";
import { askRow, reachedAsked, useReachTest } from "../reach";
import { ButtonLink, ButtonPrimary, ButtonSecondary, CheckedMark, type Asked } from "../button";
import { useSettings } from "../settings";
import { clientIn, isClient } from "../download-client";
import { LIST, hasKey, keyGiven, readsAnew, withKind } from "../lists";
import { useListPreview } from "../list-preview";
import { at, withAt } from "../tree";
import { configApplied, useNow, type LiveMessage } from "../live";
import { SIGN_IN_PAGE } from "./SignIn";
import { FeedbackSent, type useFeedbackSent } from "./FeedbackSent";
import HOMES from "../settings-homes.json";
import type {
  ConfigListOutput,
  ConfigSchemaOutput,
  DownloadFolderListOutput,
  Field,
  Item,
  JellyfinTestOutput,
  List,
  ListAnswer,
  ListSource,
  ListTestOutput,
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
  CERTIFICATE_FAILED,
  FILES_COPIED,
  LACKS,
  SWITCH_TO_ACTIVE,
  NOT_SET,
  pillClass,
  NOT_VALID_YAML,
  OIDC,
  PASSWORD_ENABLED,
  PASSWORD_LIMITS,
  SIGN_IN_PROVIDER,
  ALLOWED_DOMAINS,
  ALLOWED_EMAILS,
  ALLOWS_NO_ONE,
  OIDC_NEEDS_NAME,
  REQUIRED,
  SHADOW,
  wholeNumber,
  choiceWords,
  configItemWords,
  configKindMany,
  configKindOne,
  capitalized,
  countOf,
  groupWords,
  kindWord,
  typedName,
  shownError,
} from "../words";
import { Help, HintScope, tipText } from "../help";
import type { Off } from "../want-actions";
import type { RowStyle } from "../row-styles";
import { TableRow } from "../table-row";

export type SettingsPage = keyof typeof HOMES;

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

export { useSettings };

/** The folders a Media path's `download_folder` is filled in with, none while the client does not say. */
export function useDownloadFolders(): { known: boolean; folders?: DownloadFolderListOutput } {
  const loaded = useLoad("download_folder_list", () => call<DownloadFolderListOutput>("download_folder_list"), configApplied);
  return {
    known: loaded.status !== "loading",
    folders: loaded.status === "ready" ? loaded.value : undefined,
  };
}

export function fieldAt(fields: Field[], key: string): Field | undefined {
  for (const field of fields) {
    if (field.key === key) return field;
    const below = fieldAt(field.fields, key);
    if (below) return below;
  }
  return undefined;
}

/** Keys and sections a page draws with a block of its own, so the sections leave them out. */
const APART = ["server", "matching", "security", "webhook", "naming.rules", "naming.film_file", "naming.episode_file"];

/** Every setting homed on `page`, by section, as fields; with `only`, just those keys in that order, in one panel. `title` stands in for a group's own. The section the page is named for has no heading (rule 56). */
/** `after`: rows that are no setting, drawn after `only`'s in its group. `under`: what acts on a section, below its fields. */
export function SettingValues({ page, only, needs, title, add, after, under }: { page: SettingsPage; only?: string[]; needs?: string[]; title?: ReactNode; add?: ReactNode; after?: ReactNode; under?: Record<string, ReactNode> }) {
  if (HOMES[page].settings.length === 0) return null;
  return <Values page={page} only={only} needs={needs} title={title} add={add} after={after} under={under} />;
}

/**
 * Just the settings `only`, as rows of a panel around them. `needs`: those that have to be given here, though the setting is optional.
 * `own`: a form's own take on a field. Its form names what they are of, so each reads by the last part of its key.
 */
export function SettingRows({ page, only, needs, own }: { page: SettingsPage; only: string[]; needs?: string[]; own?: (field: Field) => Field }) {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const access = settingsAccess(loaded.value, draft, page);
  if (needs) access.given = (key) => (needs.includes(key) ? [draft.secrets[key], access.read(key).value].some((value) => value != null && value !== "") : undefined);
  return only.flatMap((key) => {
    const field = fieldAt(loaded.value.fields, key);
    return field ? [<FieldEditor key={key} field={own?.(field) ?? field} access={access} label={own && lastKey(key)} />] : [];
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
  const client = clientIn(loaded.value.values, draft.settings);
  const homed = fields.filter(
    (section) => (!isClient(section.key) || section.key === client) && !APART.includes(section.key) && homedOn(section, page) && section.fields.some((field) => !APART.includes(field.key) && homedOn(field, page)),
  );
  // The one with no heading comes first: under another's fields it would read as part of them.
  const sections = [...homed.filter(({ key }) => key === page), ...homed.filter(({ key }) => key !== page)];
  return (
    <>
      {sections.map((section, index) => (
        <Fragment key={section.key}>
          <SettingsGroup title={title ?? (section.key === page ? "" : <GroupTitle of={section.key} />)} add={index === 0 && draft.bar} data-section={section.key}>
            {draft.bar && index === 0 && draft.failed && <ErrorBox error={draft.failed} />}
            {section.fields.map((field) => (APART.includes(field.key) ? null : <FieldEditor key={field.key} field={field} access={access} reason={nameTip(field.key)} />))}
          </SettingsGroup>
          {under?.[section.key]}
        </Fragment>
      ))}
    </>
  );
}

/** A section's heading, with its `?` where hints.ts has one for the section. */
function GroupTitle({ of }: { of: string }) {
  const title = groupWords(of);
  return (
    <>
      {title} <Help tip={of} about={title} />
    </>
  );
}

/** What a name setting can hold, where hints.ts does not say more of it. */
export function nameTip(key: string): ReactNode {
  const values = key.startsWith("naming.") && tipText(key) === undefined ? nameValues(key.slice("naming.".length)) : [];
  return values.length > 0 ? withCode(`It can hold ${new Intl.ListFormat("en-US").format(values.map((value) => `\`${value}\``))}.`) : undefined;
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
    example: (field, value) => {
      const name = field.key.startsWith("naming.") && typeof value === "string" ? nameExample(field.key.slice("naming.".length), value) : undefined;
      return name && <span className="field-example">{name}</span>;
    },
    // A key with no origin holds its default, so a reset of it is no change.
    write: (key, value) => draft.setSetting(key, value, value === undefined && !origins[key] ? undefined : at(values, key)),
    pinned: (key) => !!origins[key]?.startsWith("file ") && !(key in draft.settings),
    ...errorLookup(draft.errors.filter((error) => error.kind == null)),
    shows: (field) => homedOn(field, page),
    origin: (key) => origins[key] ?? null,
  };
}

/** Each provider's fields; Redirect URL follows OIDC's. */
const PROVIDER_GROUP: Record<string, string> = {
  oidc: OIDC,
  google_iap: "auth.google_iap",
  cloudflare_access: "auth.cloudflare_access",
  pomerium: "auth.pomerium",
  aws: "auth.aws",
};

const LONGEST_PROVIDER_KEY = "auth.cloudflare_access.audience";

/**
 * Your Account, then Password sign-in, Sign-in provider, a section each. What the server would refuse from this Session is drawn
 * disabled, the reason under it: password sign-in turns off only for someone the provider signed in, the provider changes only from a
 * password's Session. A provider not chosen keeps its fields.
 */
export function SignInMethods({ signIn, account, signOut, lists, password }: { signIn: SessionState; account: ReactNode; signOut: ReactNode; /** Users and Tokens, above the settings so a laptop shows them whole. */ lists: ReactNode; password: (on: boolean) => ReactNode }) {
  const loaded = useSettings();
  const draft = useDraft();
  useLanding(loaded.status === "ready");
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields } = loaded.value;
  const access = settingsAccess(loaded.value, draft, "account");
  const passwordField = fieldAt(fields, PASSWORD_ENABLED);
  const providerField = fieldAt(fields, SIGN_IN_PROVIDER);
  if (!passwordField || !providerField) return null;
  const provider = (access.read(SIGN_IN_PROVIDER).value ?? "none") as string;
  const saved = (access.read(SIGN_IN_PROVIDER).original ?? "none") as string;
  const passwordOn = access.read(PASSWORD_ENABLED).value !== false;
  const cameThrough = saved !== "none" && signIn.signed_in_by === (saved === "oidc" ? "oidc" : "proxy");
  const providerName = (provider === "oidc" && signIn.oidc) || choiceWords(provider, providerField);
  const passwordLock = !passwordOn ? undefined : provider === "none" ? tipText("auth.password_needs_provider") : cameThrough ? undefined : tipText("auth.password_off", { provider: providerName });
  const providerLock = saved !== "none" && signIn.signed_in_by !== "password" ? <ProviderLock passwords={signIn.password_sign_in} /> : undefined;
  // A wrong value would lock out who the proxy let in.
  const proxyLock = cameThrough && saved !== "oidc" && !passwordOn ? tipText("auth.provider_needs_password") : undefined;
  const group = fieldAt(fields, PROVIDER_GROUP[provider] ?? "");
  const oidc = fieldAt(fields, OIDC);
  // Stored with both lists empty, as in a settings file: the reason shows before any save.
  const blank = (which: "value" | "original") => [ALLOWED_EMAILS, ALLOWED_DOMAINS].every((key) => ((access.read(key)[which] ?? []) as unknown[]).length === 0);
  const noOne = saved !== "none" && blank("original") && blank("value");
  const nameless = provider === "oidc" && saved !== "oidc" && access.read("server.public_url").value == null;
  const providerAccess: Access = {
    ...access,
    errorOf: (key) =>
      nameless && key === SIGN_IN_PROVIDER ? OIDC_NEEDS_NAME : (access.errorOf(key) ?? (noOne && key === ALLOWED_EMAILS ? ALLOWS_NO_ONE : undefined)),
    write: (key, value) => {
      access.write(key, value);
      // OIDC's fields sit in a group that is unset until it is first chosen.
      if (key === SIGN_IN_PROVIDER && oidc && access.read(OIDC).original == null) access.write(OIDC, value === "oidc" ? defaults(oidc) : undefined);
    },
  };
  return (
    <>
      <SettingsGroup title="Account" add={signOut}>{account}</SettingsGroup>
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
      {/* The key column has room for any provider's keys, so a choice never moves the menu (rule 34). */}
      <SettingsGroup title="Sign-in provider" widest={LONGEST_PROVIDER_KEY}>
        <Locked field={providerField} access={providerAccess} lock={providerLock} />
        {group && (
          <>
            {/* The server refuses a proxy without any one of its own. */}
            {group.fields.map((field) => <FieldEditor key={field.key} field={provider === "oidc" ? field : { ...field, required: true }} access={providerAccess} above={group} locked={proxyLock} />)}
            {provider === "oidc" && <RedirectUrl publicUrl={access.read("server.public_url").value} />}
            {[ALLOWED_EMAILS, ALLOWED_DOMAINS].map((key) => {
              const field = fieldAt(fields, key);
              return field && <FieldEditor key={key} field={field} access={providerAccess} />;
            })}
          </>
        )}
      </SettingsGroup>
    </>
  );
}

/** The sign-in page takes a password also from someone the provider signed in. */
function ProviderLock({ passwords }: { passwords: boolean }) {
  return passwords ? <Link to={SIGN_IN_PAGE}>{tipText("auth.provider_off")}</Link> : tipText("auth.provider_needs_password");
}

/** A feature's `<feature>.enabled`: its section's first row (rule 21). */
const FeatureSwitch = (props: Parameters<typeof Locked>[0]) => <Locked {...props} />;

/** A Field drawn disabled while `lock` says why, under it. */
function Locked({ field, access, lock }: { field: Field; access: Access; lock?: ReactNode }) {
  if (!lock) return <FieldEditor field={field} access={access} />;
  return <FieldEditor field={{ ...field, restarts: null }} access={access} locked={lock} />;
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

/** Advanced's Server: `server` but for its certificate, which has a section of its own. */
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
        field.key === CUSTOM_CERTIFICATE ? null : field.key === MODE && !field.pinned && inShadow(at(loaded.value.values, MODE) as Mode) ? (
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

const crossSeedsPartly = (item: unknown) => at(item, "cross_seeding.enabled") === true && at(item, "cross_seeding.match") === "partial";

/** Security's limits on a cross-seed. */
const OF_CROSS_SEEDS = ["security.max_partial_download", "security.max_partial_piece_size"];

/**
 * Advanced's Security: its switch, then each `security` limit as a setting row. A setting stands by the switch it belongs to, but these
 * are limits for safety and stand together here, so the cross-seeds' are disabled while no tracker cross-seeds with
 * Partial. They keep their values. The archives' need no tracker, so they never wait for the list.
 */
export function Security() {
  const loaded = useSettings();
  const trackers = useLoad("config_list:tracker", () => call<ConfigListOutput>("config_list", { kind: "tracker" }), configApplied);
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const section = fieldAt(loaded.value.fields, "security");
  if (!section) return null;
  const access = settingsAccess(loaded.value, draft, "advanced");
  const partial = trackers.status === "ready" && trackers.value.kinds.some(({ items }) => items.some(({ item }) => crossSeedsPartly(item)));
  return (
    <SettingsGroup title="Security" data-section="security">
      {section.fields.flatMap((field) => (field.shape === "group" ? field.fields : [field])).map((field) => (
        <FieldEditor key={field.key} field={field} access={!partial && OF_CROSS_SEEDS.includes(field.key) ? { ...access, disabled: true } : access} />
      ))}
      {/* One line under both: they are off for one reason. */}
      {!partial && (
        <LockedWhy>
          {trackers.status === "loading" && <Spinner label="Reading the trackers" />}
          {/* `aside`: the archives' limits can still be saved. */}
          {trackers.status === "failed" && <FieldError aside>{trackers.error.message}</FieldError>}
          {trackers.status === "ready" && tipText("security.no_partial")}
        </LockedWhy>
      )}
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

const CUSTOM_CERTIFICATE = "server.custom_certificate";
const CUSTOM_CERTIFICATE_ENABLED = "server.custom_certificate.enabled";
const CERTIFICATE_PATH = "server.custom_certificate.certificate_path";
const KEY_PATH = "server.custom_certificate.key_path";

/** What refreshes the certificate's state: a save, files that fail or work again, or a renewed certificate. */
const certificateChanged = (change: LiveMessage) =>
  (change.kind === "nudge" && change.nudge.name === "certificate") ||
  (change.kind === "event" && ["config.updated", "warning.raised", "warning.closed"].includes(change.event.name));

/**
 * Advanced's HTTPS: its switch, which needs the DNS name, then the two files, picked and never typed; while saved on, the
 * certificate's state.
 */
export function Https() {
  const loaded = useSettings();
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), certificateChanged);
  const draft = useDraft();
  if (loaded.status === "loading" || info.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  const { fields } = loaded.value;
  const field = fieldAt(fields, CUSTOM_CERTIFICATE_ENABLED);
  if (!field) return null;
  const access: Access = {
    ...settingsAccess(loaded.value, draft, "advanced"),
    // A file not picked is refused before a save.
    fresh: true,
    input: ({ field, value, disabled, onChange }) => {
      if (field.key !== CERTIFICATE_PATH && field.key !== KEY_PATH) return undefined;
      const file = typeof value === "string" ? value : "";
      return (
        <>
          {/* One width, so the two Browse stand in line. */}
          <span className="picked-file">{file ? <FilePath path={file} /> : <span className="muted">{NOT_SET}</span>}</span>
          <BrowseFolder file={field.key === KEY_PATH ? "key" : "certificate"} folder={file} label={field.key} disabled={disabled} onPick={onChange} />
        </>
      );
    },
  };
  const { value, original } = access.read(CUSTOM_CERTIFICATE_ENABLED);
  const on = value === true;
  const address = access.read("server.public_url").value;
  const secure = typeof address === "string" && URL.canParse(address) && new URL(address).protocol === "https:";
  const lock = on || secure ? undefined : tipText("server.custom_certificate_needs_name");
  const { state, expires_at, reason, effect } = info.value.certificate;
  const saved = on && original === true;
  // One in use shows only when it ends.
  const failed = state === "failed";
  // Ended says it already; the last good one, still in use, does not.
  const told = reason?.startsWith("ended on ") && !!expires_at && Date.parse(expires_at) <= Date.now();
  return (
    <SettingsGroup title="HTTPS" add={<TailscaleSetup info={info.value} publicUrl={access.read("server.public_url").value} />} widest={CERTIFICATE_PATH}>
      <FeatureSwitch field={field} access={access} lock={lock} />
      {on &&
        [CERTIFICATE_PATH, KEY_PATH].map((key) => {
          const row = fieldAt(fields, key);
          return row && <FieldEditor key={key} field={{ ...row, nullable: false, required: true }} access={access} />;
        })}
      {saved && (failed || expires_at) && (
        <PlainRow name="Certificate" data-key="certificate">
          {failed && <span className={pillClass("trouble")}>{CERTIFICATE_FAILED}</span>}
          {expires_at && (
            <span>
              <EndWord at={expires_at} /> <When at={expires_at} />
            </span>
          )}
        </PlainRow>
      )}
      {saved && effect && <PlainRow name="Meanwhile">{capitalized(effect)}</PlainRow>}
      {saved && reason && !told && <PlainRow name="Reason">{capitalized(shownError(reason))}</PlainRow>}
    </SettingsGroup>
  );
}

/** Ticks with the `When` beside it. */
function EndWord({ at }: { at: string }) {
  const now = useNow();
  return <>{Date.parse(at) > now ? "Ends" : "Ended"}</>;
}

/** A path too long for its line is cut in its folder: the file's name tells it from the other. */
function FilePath({ path }: { path: string }) {
  const at = path.lastIndexOf("/");
  return (
    <span className="file-path" title={path}>
      <span className="pinned-value">{path.slice(0, at)}</span>
      <span className="pinned-value">{path.slice(at)}</span>
    </span>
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

/** Agents' reports to the project: the switch, then those sent. Locked while the project's relay, the address's default, is not in use. */
export function Feedback({ sent }: { sent: ReturnType<typeof useFeedbackSent> }) {
  const loaded = useSettings();
  const draft = useDraft();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { fields } = loaded.value;
  const enabled = fieldAt(fields, "feedback.enabled");
  if (!enabled) return null;
  const access = settingsAccess(loaded.value, draft, "metadata");
  const value = (key: string) => access.read(key).value;
  const relayed = value("metadata.films") === "relay" || value("metadata.shows") === "relay";
  const reachable = relayed && value("metadata.relay_url") === fieldAt(fields, "metadata.relay_url")?.default;
  return (
    <>
      <SettingsGroup title="Reports from AI agents to Bowerbird's makers">
        <FeatureSwitch field={enabled} access={access} lock={reachable ? undefined : tipText("feedback.needs_relay")} />
      </SettingsGroup>
      {value("feedback.enabled") === true && <FeedbackSent list={sent} />}
    </>
  );
}

/** The Config items of `page`'s kinds as rows. The one Library is edited on its Media paths, so only its trouble is drawn. */
export function ConfigItems({ page }: { page: SettingsPage }) {
  return (
    <>
      {HOMES[page].config.map((kind) => (kind === LIBRARY ? <LibraryTrouble key={kind} /> : <ConfigList key={kind} kind={kind} />))}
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

/** A new item of `fields`: only the keys it needs. The rest follow their defaults, and read so. */
function blank(fields: Field[]): Record<string, unknown> {
  return Object.fromEntries(fields.filter((field) => field.required).map((field) => [field.key, defaults(field)]));
}

/** What is wrong with the Library's file that no Media path's row shows. */
function LibraryTrouble() {
  const list = useLibraryConfig();
  // `MediaPaths` above says that it loads or failed to.
  const file = list.status === "ready" ? list.value.kinds[0]?.items.find((item) => item.id === LIBRARY) : undefined;
  const ids = (mediaPathList(at(file?.item, "media_paths")) ?? []).map(idOf);
  const errors = (file?.errors ?? []).filter((error) => !ids.some((id) => errorsAt([error], id).length > 0));
  if (!file || errors.length === 0) return null;
  return (
    <SettingsGroup title="">
      <ItemErrors file={{ ...file, errors }} errors={[]} fields={[]} />
    </SettingsGroup>
  );
}

/**
 * How a Config item's fields read and write it in the nearest Draft. `item` is as edited; `errors` what the last save
 * refused of it.
 */
export function useItemAccess(props: { kind: string; id: string; fields: Field[]; file?: Item; /** What a new one holds before its first edit. */ start?: unknown; input?: Access["input"]; base?: string }) {
  const { kind, id, fields, file, start, input, base } = props;
  const draft = useDraft();
  const drafted = draft.items[`${kind}/${id}`];
  // As its edits began; undefined for a new one, with nothing to go back to.
  const original = drafted?.original !== undefined ? drafted.original : file ? (file.item ?? null) : undefined;
  const item = drafted ? drafted.item : (original ?? (file ? null : start));
  const errors = draft.errors.filter((error) => error.kind === kind && error.id === id);
  const replace = (next: unknown) => draft.setItem(kind, id, next, file ? original : undefined);
  const access: Access = {
    base: base && `${base}.`,
    // A new item has nothing to differ from: none of its fields reads as changed.
    read: (key) => ({ value: at(item, key), original: at(original === undefined ? item : original, key) }),
    write: (key, value) => replace(withEdit(fields, item, original, key, value)),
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
    input,
  };
  return { access, item, original, drafted, errors, replace };
}

/** What refused a Config item, on disk or in the last save, that no field of `fields` shows beside it. `base` as `Access.base`. */
export function ItemErrors({ file, errors, fields, base = "" }: { file?: Item; errors: Pick<SaveFieldError, "field" | "message">[]; fields: Field[]; base?: string }) {
  const placed = (error: { field: string }) =>
    fields.some((field) => error.field === field.key || error.field.startsWith(`${field.key}.`));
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

/** A List's form shows the keys its kind takes. */
const listAccess = (access: Access, item: Partial<List>, replace: (next: unknown) => void): Access => ({
  ...access,
  shows: ({ key }) => hasKey(item, key),
  given: (key) => keyGiven(item, key),
  write: (key, value) => (key === "kind" ? replace(withKind(item, value as ListSource)) : access.write(key, value)),
});

/** One Config item's fields in the nearest Draft, with what refused it, on disk or in the last save. */
function ItemFields(props: { kind: string; id: string; fields: Field[]; file?: Item; start?: unknown }) {
  const { kind, id, file, fields } = props;
  const { access: own, item, drafted, errors, replace } = useItemAccess(props);
  const access = kind === LIST ? listAccess(own, (item ?? {}) as Partial<List>, replace) : own;
  return (
    <>
      <ItemErrors file={file} errors={errors} fields={fields} />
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
  const heading = capitalized(many);
  const tip = `connections.${kind}`;
  const head = <ListHead title={tipText(tip) ? <>{heading} <Help tip={tip} about={heading} /></> : heading} add={<ButtonPrimary onClick={() => setOpen({})}>{`Add ${one}`}</ButtonPrimary>} />;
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
      ) : kind === LIST ? (
        <ListRows key={saves} items={items} onEdit={(id) => setOpen({ id })} />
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

const LIST_COLUMNS: Columns = { name: "lists", widths: ["200px", "160px", null, "100px", "480px"], narrow: ["140px", "130px", null, "72px", "300px"] };

/** Lists, each with how many Titles it holds: read when drawn, and by its Connect. One that is off is not read. */
function ListRows({ items, onEdit }: { items: Item[]; onEdit: (id: string) => void }) {
  const { answer, testing, failed, test } = useReachTest<ListTestOutput>("list_test");
  const asked = (one: ListAnswer | undefined, failed?: OperationError): Asked | undefined =>
    failed ? { ok: false, reason: failed.message } : one && (one.error === null ? { ok: true } : { ok: false, reason: one.error });
  return (
    <ColumnTable columns={LIST_COLUMNS} className="stack config-rows">
      <thead>
        <TableRow rowStyle="head">
          <th>Name</th>
          <th>Kind</th>
          <th>Profile</th>
          <th className="num">Titles</th>
          <th />
        </TableRow>
      </thead>
      <tbody>
        {items.map((file) => {
          const list = (file.item ?? {}) as Partial<List>;
          const on = list.enabled !== false;
          const read = answer?.lists[file.id];
          return (
            <ConfigRow
              key={file.id}
              kind={LIST}
              file={file}
              off={!on}
              onEdit={() => onEdit(file.id)}
              connect={{
                off: file.errors.length > 0 ? { text: "Its file has an error" } : on ? undefined : { text: "Off" },
                connect: () => test().then(({ answer, failed }) => asked(answer?.lists[file.id], failed)),
                known: on ? (asked(read, failed) ?? (testing ? "asking" : undefined)) : undefined,
              }}
            >
              <td data-label="Kind">{list.kind && choiceWords(list.kind)}</td>
              <td data-label="Profile">{list.profile}</td>
              <td className="num" data-label="Titles">{on ? read?.titles != null && wholeNumber(read.titles) : <span className={pillClass("off")}>Off</span>}</td>
            </ConfigRow>
          );
        })}
      </tbody>
    </ColumnTable>
  );
}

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

/** `children`: its cells between its name and its actions. */
function ConfigRow(props: { kind: string; file: Item; off?: boolean; onEdit: () => void; address?: string; connect?: Pick<Parameters<typeof ConnectButton>[0], "connect" | "known" | "off">; children?: ReactNode }) {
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
    <TableRow rowStyle={props.off ? "off" : "plain"} data-item={`${kind}/${id}`} opens={props.onEdit}>
      <td className="row-name">
        {id}
        <ItemTrouble file={file} />
      </td>
      {props.address !== undefined && <AddressCell url={props.address} />}
      {props.children}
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
export function RemoveItem({ kind, id, name, text, onDeleted }: { kind: string; id: string; name?: string; /** What else goes. */ text?: ReactNode; onDeleted?: () => void }) {
  return (
    <BinButton
      what={`${configKindOne(kind) ?? kind} ${name ?? id}`}
      onDelete={async () => {
        await saveSettings({ config: [{ kind, id, item: null }] });
        onDeleted?.();
      }}
      text={text}
    />
  );
}

/** Delete, last in the head of an item's own page: `to`, its list, follows. `text`: what else goes. */
export function RemovePageItem({ kind, id, name, to, off, text }: { kind: string; id: string; name: string; to: string; off?: Off; text?: ReactNode }) {
  return (
    <ButtonSecondary
      label={`Delete ${name}`}
      off={off}
      confirm={{ ...deleteOf(`${configKindOne(kind) ?? kind} ${name}`), text }}
      onClick={async () => {
        await saveSettings({ config: [{ kind, id, item: null }] });
        // Past the leave guard: unsaved edits to a deleted item have nothing to keep.
        redirect(to);
      }}
    >
      Delete…
    </ButtonSecondary>
  );
}

/**
 * Add (no `id`) or edit one item of `kind`, in a dialog, or with `back` on its own page.
 * `onDone` follows a save nothing refused, and Cancel.
 */
export function ConfigItemForm(props: {
  kind: string;
  id?: string;
  back?: { to: string; label: string };
  onDone: () => void;
  /** Follows a save nothing refused, before `onDone`. */
  onSaved?: () => void;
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
  const choices = useChoices();
  const draft = useDraft();
  const preview = useListPreview();
  const [name, setName] = useState("");
  const one = configKindOne(kind) ?? kind;
  const adding = props.id === undefined;
  const id = props.id ?? name;
  const fields = schema.status === "ready" ? (schema.value.fields[kind] ?? []) : undefined;
  const found = list.status === "ready" ? list.value.kinds[0] : undefined;
  const file = adding ? undefined : found?.items.find((item) => item.id === id);
  // A List starts with the Profile a Title a person adds starts with.
  const start = fields && { ...blank(fields), ...(kind === LIST && choices.status === "ready" && { profile: choices.value.new_want_profile_id }) };
  const taken = adding && (found?.items ?? []).some((item) => item.id === id);
  const [problem, leave] = useRefusal(!adding ? undefined : name === "" ? REQUIRED : taken ? "taken" : undefined, name);
  // Typing its name drafts a new item, each field at its default, so Save can send it with nothing else changed.
  const rename = (typed: string) => {
    const to = typedName(typed);
    setName(to);
    if (to === id || !fields) return;
    let item = draft.items[`${kind}/${id}`]?.item ?? start;
    // A Secret typed before the name is one of the item as it is named now.
    for (const [secret, value] of Object.entries(draft.secrets)) {
      const own = `${kind}.${id}.`;
      if (!secret.startsWith(own)) continue;
      const moved = `${kind}.${to}.${secret.slice(own.length)}`;
      draft.setSecret(secret, undefined);
      draft.setSecret(moved, value);
      item = Object.fromEntries(Object.entries(item as object).map(([key, held]) => [key, held === secret ? moved : held]));
    }
    draft.setItem(kind, id, null, null);
    draft.setItem(kind, to, item, undefined);
  };
  const failed = list.status === "failed" ? list.error : schema.status === "failed" ? schema.error : undefined;
  // An early return: every hook must stay above it.
  if (back && !adding && list.status === "ready" && !file && !draft.items[`${kind}/${id}`]) return <NotFound />;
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
      <ItemFields kind={kind} id={id} fields={fields} file={file} start={start} />
    </>
  );
  const drafted = draft.items[`${kind}/${id}`];
  const dirty = adding ? name !== "" || (fields !== undefined && !same(drafted?.item, start)) : draft.changes > 0;
  const ready = !!fields && id !== "";
  const named = capitalized(configItemWords(kind, id) ?? id);
  const label = adding ? `Add ${one}` : named;
  const submit = adding ? (`Add ${one}` as const) : "Save";
  const list_item = (drafted?.item ?? file?.item ?? start) as Partial<List> | undefined;
  const typed = Object.entries(draft.secrets).some(([secret]) => secret.startsWith(`${kind}.${id}.`));
  const previews = kind === LIST && !!list_item && readsAnew(list_item, file?.item as Partial<List> | undefined, typed);
  return back ? (
    <DraftPage title={adding ? label : id} back={back} submit={submit} ready={ready}>
      {body}
    </DraftPage>
  ) : (
    <DraftDialog
      label={label}
      dirty={dirty}
      submit={previews ? "Preview" : submit}
      before={
        previews
          ? async (shown) => {
              if (!(await draft.check())) return "refused";
              shown();
              return preview.ask({ list_id: id, list: list_item as List, secrets: typedSecrets(draft.secrets) }, submit);
            }
          : undefined
      }
      ready={ready}
      loading={!failed && (!fields || list.status !== "ready" || (kind === LIST && choices.status === "loading"))}
      onClose={onDone}
    >
      {body}
      {preview.dialog}
    </DraftDialog>
  );
}

/** A Media path as the table draws it. */
type Placed = {
  id: string;
  path?: string;
  films: boolean;
  shows: boolean;
  tags: string[][];
  /** Absent for one not saved yet. */
  status?: MediaPathStatus;
  /** Its own `download_folder`. */
  downloads?: string;
  /** In the Library item, so Edit and Remove change it. */
  editable: boolean;
  said?: SaidOfPath;
  /** Files are copied into it from its download folder. */
  copies?: boolean;
  /** What it lacks and what refused it, each under the key it is of. */
  refused: Refused[];
  /** Edited in a Library not saved yet. */
  changed?: boolean;
};

type Refused = { key: string; why: ReactNode };

/** What setup says of a Media path: why its folder cannot be used, whether files are copied into it, and what refused it. */
export type SaidOfPath = { failed?: ReactNode; refused?: Refused[]; copies?: boolean };

/** The refusals of one Media path, by its key each names. */
export const errorsAt = (errors: { field: string; message: string }[], id: string): Refused[] =>
  errors.filter(({ field }) => field === `media_paths.${id}` || field.startsWith(`media_paths.${id}.`)).map(({ field, message }) => ({ key: field.split(".")[2] ?? "", why: message }));

/** A Media path as the folder check takes it. */
const checkedAs = (entry: unknown) => ({ id: idOf(entry), path: folderOf(String(at(entry, "path") ?? "")), download_folder: folderOf(String(at(entry, DOWNLOAD_FOLDER) ?? "")) });

/** The folder the Library gives a Media path. */
const folderIn = (item: unknown, id?: string): string | undefined => {
  const path = at(mediaPathList(at(item, "media_paths"))?.find((entry) => idOf(entry) === id), "path");
  return typeof path === "string" ? path : undefined;
};

/** A Media path's last move; `n` makes each one new, so a second move the same way refocuses too. */
type Moving = Moved & { id: unknown };

/** The Library as saved; undefined while it is read, or when its file cannot be. */
export function useSavedLibrary(): unknown {
  const list = useLibraryConfig();
  return list.status === "ready" ? list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY)?.item : undefined;
}

/** Each download folder of the Library `item`, checked. */
export function useDownloadChecks(item: unknown) {
  const entries = mediaPathList(at(item, "media_paths")) ?? [];
  return useFolderCheck([...new Set(entries.map((entry) => folderOf(String(at(entry, DOWNLOAD_FOLDER) ?? ""))))], entries.map(checkedAs), () => undefined, true);
}

/**
 * The Media paths as a table, in the order a Title is matched: the last one that takes a Kind takes the rest of it. The
 * one form adds and edits one. Setup's step is the same table: `page` puts its name and buttons in the page's head, and
 * `held` is a Library not saved yet, which every change goes to in place of a save.
 */
export function MediaPaths(props: {
  /** The page's own, as the page waits for its first answers. */
  folders: ReturnType<typeof useDownloadChecks>;
  page?: boolean;
  /** `from`: the Library as its edits began. */
  held?: { item: Record<string, unknown>; from: Record<string, unknown>; onChange: (item: Record<string, unknown>) => void };
  said?: (id: string) => SaidOfPath;
  onRemoved?: (id: string) => void;
}) {
  const { held, folders } = props;
  const loaded = useMediaPaths();
  const list = useLibraryConfig();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const shown = useLocation().query.get("media_path");
  // `moved`: the Library after a move that leaves this Media path in need of a Tag.
  const [open, setOpen] = useState<{ id?: string; moved?: Record<string, unknown> }>();
  const client = useDownloadFolders();
  const [refused, setRefused] = useState<OperationError>();
  // A move or removal shows at once, and the next one builds on it before the save's reload.
  const [sent, setSent] = useState<Record<string, unknown>>();
  // Saves go one after another, so a quick second move is not lost to the first.
  const queue = useRef<{ last: Promise<void>; waiting: number }>({ last: Promise.resolve(), waiting: 0 });
  // The row last moved, so its arrow keeps focus after React reorders the rows.
  const [moving, setMoving] = useState<Moving>();
  const stored = list.status === "ready" ? list.value.kinds[0]?.items.find((entry) => entry.id === LIBRARY) : undefined;
  const savedItem: Item | undefined = held ? { id: LIBRARY, item: held.item, errors: [] } : stored;
  useEffect(() => {
    if (queue.current.waiting === 0) setSent(undefined);
  }, [list.status === "ready" ? list.value : undefined]);
  const ready = loaded.status === "ready" && list.status === "ready";
  const inOrder = mediaPathList(at(held?.item ?? sent ?? savedItem?.item, "media_paths")) ?? [];
  useEffect(() => {
    if (shown) document.querySelector(`[data-media-path="${CSS.escape(shown)}"]`)?.scrollIntoView({ block: "start" });
  }, [shown, ready]);
  const failed = [loaded, list, schema].find((load) => load.status === "failed");
  // An unreadable Library file is fixed on disk, not here.
  const addable = list.status === "ready" && schema.status === "ready" && savedItem?.item !== null;
  const add = addable && <ButtonPrimary onClick={() => setOpen({})}>Add media path</ButtonPrimary>;
  const changes = held && libraryChanges(held.from, held.item);
  const body = () => {
    if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
    if (loaded.status !== "ready" || list.status !== "ready" || schema.status !== "ready") return <Loading />;
    const mediaPathField = schema.value.fields.library?.find((field) => field.key === "media_paths")?.item ?? undefined;
    const item = held?.item ?? sent ?? mapping(savedItem?.item) ?? {};
    const media_paths = mediaPathList(at(item, "media_paths"));
    const statuses = loaded.value.media_paths;
    const ids = [...new Set([...(media_paths ?? []).map(idOf), ...(held ? [] : statuses.map((status) => status.media_path_id))])];
    const placed: Placed[] = ids.map((id) => {
      const status = statuses.find((s) => s.media_path_id === id);
      const entry = media_paths?.find((e) => idOf(e) === id);
      const path = at(entry, "path");
      const said = props.said?.(id);
      const own = (entry ?? status ?? {}) as Parameters<typeof takes>[0];
      const downloads = folderOf(String(at(entry, DOWNLOAD_FOLDER) ?? ""));
      const downloadsNow = folderAsked(downloads, folders.checks[downloads], !said);
      const refused = [
        ...(entry ? lacking(item, entry).map((key) => ({ key: key === "kind" ? "tags" : key, why: LACKS[key] })) : []),
        ...(said?.refused ?? []),
        ...errorsAt(savedItem?.errors ?? [], id),
        ...(typeof downloadsNow === "object" && !downloadsNow.ok ? [{ key: DOWNLOAD_FOLDER, why: downloadsNow.reason ?? overlapOf(folders.checks[downloads], false) ?? "" }] : []),
      ];
      return {
        id,
        path: typeof path === "string" ? path : status?.path,
        downloads,
        films: takes(own, "film"),
        shows: takes(own, "show"),
        tags: tagEntries(own),
        status,
        editable: entry !== undefined && mediaPathField !== undefined,
        said,
        copies: said ? said.copies : status?.copies,
        refused: refused.filter((one, index) => refused.findIndex((other) => other.why === one.why) === index),
        changed: held && changes?.paths.includes(id),
      };
    });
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
    const move = (one: Placed, by: -1 | 1) => {
      const step = one.editable ? stepPast(placed.filter((other) => other.editable), one, by) : undefined;
      if (!step) return undefined;
      return () => {
        const entries = media_paths ?? [];
        const find = (id: string) => entries.find((entry) => idOf(entry) === id);
        const [entry, past] = [find(one.id), find(step.past.id)];
        if (!entry || !past) return;
        const moved = { ...item, media_paths: movedPast(entries, entry, past, by) };
        if (step.asks) return setOpen({ id: step.asks.id, moved });
        save(moved);
        setMoving((last) => ({ id: one.id, by, n: (last?.n ?? 0) + 1 }));
      };
    };
    return (
      <>
        {refused && <ErrorBox error={refused} />}
        {ids.length === 0 ? (
          <Empty title="No media paths" />
        ) : (
          <PathTable
            placed={placed}
            move={move}
            moving={moving}
            onFocused={() => setMoving(undefined)}
            onEdit={(id) => setOpen({ id })}
            remove={(one) => <RemovePath entry={one} others={placed.filter((other) => other !== one)} held={held !== undefined} onRemove={() => save(libraryWithout(item, one.id), () => props.onRemoved?.(one.id))} />}
          />
        )}
        {open && mediaPathField && (
          <MediaPathDialog
            id={open.id}
            moved={open.moved}
            field={mediaPathField}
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
            downloads={client}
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
  const title = isOrdered(inOrder) ? (
    <>
      Media paths <Help tip="storage.order" about="Media path order" />
    </>
  ) : (
    "Media paths"
  );
  return (
    <>
      {props.page ? <PageHead title={title} actions={add} /> : <ListHead title={title} add={add} />}
      {body()}
    </>
  );
}

/** Why nothing can be put in a Media path. */
function troubleOf(status?: MediaPathStatus): string | undefined {
  const error = status?.probe?.error ?? undefined;
  if (status?.read_only) return folderReason("read_only", error);
  return error ? folderReason("failed", error) : undefined;
}

/** Whether the order decides anything: two Media paths share a Kind. */
const isOrdered = (paths: Parameters<typeof takes>[0][]) => paths.some((one, index) => paths.slice(index + 1).some((other) => sharedKinds(one, other).length > 0));

/** Both sides of a cell. */
const CELL_PADDING = 24;

/** The width of one character of a folder's name: every one is 0.6 em in `--mono`. */
const MONO_CHAR = "0.6 * var(--type-s)";

/** The characters of the longest folder. The least holds the head of the column. */
const folderChars = (folders: string[]) => Math.max(16, ...folders.map((folder) => folder.length));

/**
 * The Name column holds the longest name on one line, up to what leaves the other columns 540px. A letter is taken as
 * 0.58 em, wider than most in `--text`. The marks before a name take 38px.
 */
const nameWidth = (names: string[]) =>
  `max(13.5cqi, min(max(184px, ${CELL_PADDING + 38}px + ${Math.max(0, ...names.map((name) => name.length))} * 0.58 * var(--type-base)), 100cqi - 540px))`;

/** The least room for Tags, in pixels: one or two of them and the count of the rest. */
const TAGS_ROOM = 150 + CELL_PADDING;

/**
 * Path and Download folder are as wide as their longest folder, so each stands on one line, and Tags takes the rest. Two
 * that leave Tags less than `TAGS_ROOM` share what is over it by their lengths, at least 190px on a narrow window.
 */
function pathColumns(ordered: boolean, split: boolean, placed: Placed[]): Columns {
  const name = "media-paths";
  if (!split) return { name, widths: ["14%", null, "40%", "72px"] };
  const [path, downloads] = [folderChars(placed.map((one) => one.path ?? "")), folderChars(placed.map((one) => one.downloads ?? ""))];
  const named = nameWidth(placed.map((one) => one.id));
  const others = (ordered ? 60 + 156 : 100) + TAGS_ROOM + 2 * CELL_PADDING;
  const width = (chars: number) => `calc(${CELL_PADDING}px + min(${chars} * ${MONO_CHAR} + 2px, max(190px, 100cqi - ${named} - ${others}px) * ${chars / (path + downloads)}))`;
  return { name, widths: [...(ordered ? ["60px"] : []), named, width(path), width(downloads), null, ordered ? "156px" : "100px"] };
}

/** Every Media path, a row each: in the order they are matched where that decides something, else with no number and no arrows. */
function PathTable(props: {
  placed: Placed[];
  /** One press of an arrow, none where it is off. */
  move: (one: Placed, by: -1 | 1) => (() => void) | undefined;
  moving?: Moving;
  onFocused: () => void;
  onEdit: (id: string) => void;
  remove: (one: Placed) => ReactNode;
}) {
  const { placed } = props;
  const alone = placed.length === 1;
  const ordered = isOrdered(placed);
  // The only Media path takes everything: nothing to tell apart.
  const split = !(alone && RULE_KINDS.every((kind) => takes(placed[0], kind)));
  return (
    <div className="media-paths-room">
      <ColumnTable columns={pathColumns(ordered, split, placed)} className={ordered ? "stack media-paths in-order" : "stack media-paths"}>
        <thead>
          <TableRow rowStyle="head">
            {ordered && <th>Order</th>}
            <th>Name</th>
            <th>Path</th>
            <th>Download folder</th>
            {split && <th>Tags</th>}
            <th />
          </TableRow>
        </thead>
        <tbody>
          {placed.map((one, index) => {
            const { id, editable, changed, copies } = one;
            const trouble = troubleShown(one);
            const setup = one.said !== undefined;
            const folder = one.refused.filter(({ key }) => key === DOWNLOAD_FOLDER);
            const tags = one.refused.filter(({ key }) => split && ["films", "shows", "tags"].includes(key));
            const path = one.refused.filter((why) => !folder.includes(why) && !tags.includes(why));
            const rowStyle: RowStyle = trouble || one.refused.length > 0 ? "invalid" : changed ? "changed" : "plain";
            const edit = editable ? () => props.onEdit(id) : undefined;
            return (
              <TableRow key={id} rowStyle={rowStyle} data-media-path={id} opens={edit}>
                {ordered && <td className="media-order figure">{index + 1}</td>}
                <td className="media-name">
                  {split && (
                    <span className="media-kinds">
                      {RULE_KINDS.filter((kind) => takes(one, kind)).map((kind) => (
                        <KindMark key={kind} kind={kind} />
                      ))}
                    </span>
                  )}
                  <span className={changed ? "row-name tone-pending" : "row-name"}>
                    {id}
                    {changed && <span className="visually-hidden"> changed</span>}
                  </span>
                </td>
                <td>
                  <span className="media-line">
                    {one.path && <PathName path={one.path} />}
                    {trouble}
                  </span>
                  <Reasons of={path} setup={setup} />
                </td>
                <td className="media-folder">
                  {(one.downloads || folder.length > 0) && (
                    <span className="media-line" data-label="Downloads">
                      {one.downloads && <PathName path={one.downloads} />}
                      {copies && (
                        <span className="tone-attention type-small nowrap">
                          <Help tip="storage.copies" about={`${FILES_COPIED}: ${id}`} head={FILES_COPIED} />
                        </span>
                      )}
                    </span>
                  )}
                  <Reasons of={folder} setup={setup} />
                </td>
                {split && (
                  <td>
                    <PathTags one={one} last={RULE_KINDS.filter((kind) => lastFor(placed, kind) === one)} />
                    <Reasons of={tags} setup={setup} />
                  </td>
                )}
                <td className="row-actions">
                  {ordered && <MoveArrows name={id} movable={editable} up={props.move(one, -1)} down={props.move(one, 1)} moved={props.moving?.id === id ? props.moving : undefined} onFocused={props.onFocused} />}
                  {edit && (
                    <button type="button" aria-label={`Edit media path ${id}`} onClick={edit}>
                      Edit
                    </button>
                  )}
                  {editable && !alone && props.remove(one)}
                </td>
              </TableRow>
            );
          })}
        </tbody>
      </ColumnTable>
    </div>
  );
}

/** Why a row is refused, in the cell it is about. In setup it holds Next; in Settings the table has no Save to hold. */
const Reasons = ({ of, setup }: { of: Refused[]; setup: boolean }) =>
  of.map(({ why }, index) => (
    <FieldError key={index} aside={!setup}>
      {why}
    </FieldError>
  ));

/** How many of the Tags in `line` its one line holds, counted again whenever its width or a Tag's changes. */
function useTagsShown(line: RefObject<HTMLElement | null>, tags: string[], last: RuleKind[]): number {
  const [shown, setShown] = useState(tags.length);
  useLayoutEffect(() => {
    const at = line.current;
    if (!at) return;
    const widths = (of: string) => [...at.querySelectorAll(`:scope > ${of}`)].map((one) => one.getBoundingClientRect().width);
    const count = () => {
      const [more = 0] = widths(".media-tags-whole > .nowrap");
      const [after = 0] = widths(".kind");
      setShown(tagsFitting(widths(".media-tags-whole > .tag"), { room: at.getBoundingClientRect().width, gap: parseFloat(getComputedStyle(at).columnGap), more, after }));
    };
    count();
    const observer = new ResizeObserver(count);
    for (const one of [at, ...at.querySelectorAll(":scope > *, .media-tags-whole > *")]) observer.observe(one);
    return () => observer.disconnect();
  }, [tags.join(), last.join()]);
  return shown;
}

/**
 * A Media path's Tags, `+` joining those a Title must have together, then Any where it is the `last` of a Kind and takes
 * the rest. The Tags its line has no room for are in the tip of their count, and a first one too long for it is cut. Each
 * is in the page a second time, unseen and whole, to be measured.
 */
function PathTags({ one, last }: { one: Placed; last: RuleKind[] }) {
  const tags = one.tags.map((entry) => entry.join(" + "));
  const line = useRef<HTMLSpanElement>(null);
  const shown = useTagsShown(line, tags, last);
  const more = tags.slice(shown);
  const both = RULE_KINDS.every((kind) => takes(one, kind));
  if (tags.length === 0 && last.length === 0) return null;
  return (
    <span ref={line} className="media-line media-tags">
      <span className="media-tags-whole">
        {tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
        <span className="nowrap type-small">+{tags.length} more</span>
      </span>
      {tags.slice(0, shown).map((tag) => (
        <span key={tag} className="tag" title={tag}>
          {tag}
        </span>
      ))}
      {more.length > 0 && (
        <span className="nowrap type-small">
          <Help text={more.join(", ")} about={one.id} head={shown > 0 ? `+${more.length} more` : countOf(more.length, "tag")} label={`${countOf(more.length, shown > 0 ? "more tag" : "tag")} on ${one.id}`} />
        </span>
      )}
      {last.length > 0 && (
        <span className="kind">
          {both && last.length === 1 && <KindMark kind={last[0]} />}
          Any
        </span>
      )}
    </span>
  );
}

/** What is wrong with its folder: its scan's refusal, as the Library head reads it, then `troubleOf`. In setup, its folder's failed check. */
function troubleShown({ status, said }: Placed): ReactNode {
  if (said) return said.failed && <FieldError aside>{said.failed}</FieldError>;
  const refused = status?.refused && !status.scanning ? status.refused : undefined;
  const trouble = troubleOf(status);
  if (!refused && !trouble) return undefined;
  return (
    <>
      {refused && (
        <FieldError aside>
          {refusalLabel(refused)} · {scanRefusalWords(refused)}
        </FieldError>
      )}
      {trouble && <FieldError aside>{trouble}</FieldError>}
    </>
  );
}

/** The bin of a Media path. One whose going leaves a Kind no Media path takes says so, and offers no Remove (BEHAVIORS 8.32). */
function RemovePath({ entry, others, held, onRemove }: { entry: Placed; others: Placed[]; /** In a Library not saved yet. */ held: boolean; /** As `Delete.onDelete`: a promise keeps the dialog open until it ends. */ onRemove: () => unknown }) {
  const { status } = entry;
  // The one left alone takes everything.
  const untaken = others.length === 1 ? [] : RULE_KINDS.filter((kind) => takes(entry, kind) && !others.some((other) => takes(other, kind)));
  const refused = held ? untaken.map((kind) => `no media path takes ${kindsWord(kind)}`) : (status?.remove_refused ?? []);
  const has = status && status.held.files > 0 ? status.held : undefined;
  return (
    <BinButton word="Remove" what={`media path ${entry.id}`} refused={refused.length > 0 ? refusalWords(refused) : undefined} text={has && `${countOf(has.titles, "title")} · on disk · in library · not scanned`} onDelete={onRemove} />
  );
}

const BLANK_MEDIA_PATH = { id: "", path: "" };

const DOWNLOAD_FOLDER = "download_folder";

/**
 * Add (no `id`) or edit one Media path, where `put` puts it: the save changes that one, not the others. `onDone` says
 * whether it saved.
 */
function MediaPathDialog(props: {
  id?: string;
  /** The Library after the move this opened for: a save saves both, and leaving drops the move. */
  moved?: Record<string, unknown>;
  field: Field;
  file?: Item;
  /** Its folder as saved, absent for one not saved yet. */
  folder?: string;
  /** Takes the Library as edited, in place of a save, with the name of the one edited; answers what it refused of it. */
  keep?: (item: Record<string, unknown>, id: string) => Promise<SaveFieldError[]>;
  tags: string[];
  downloads: ReturnType<typeof useDownloadFolders>;
  onDone: (saved: boolean) => void;
}) {
  const { keep } = props;
  return (
    <DraftProvider onSaved={() => props.onDone(true)} keep={keep && ((items) => {
      const edited = items[`${LIBRARY}/${LIBRARY}`];
      const item = mapping(edited?.item) ?? {};
      const added = addedId(mediaPathList(at(edited?.original, "media_paths")) ?? [], mediaPathList(item.media_paths) ?? []);
      return keep(item, props.id ?? String(added ?? ""));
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
  const start = props.moved ?? base;
  const was = mediaPathList(at(start, "media_paths")) ?? [];
  const current = mapping(edited?.item) ?? start;
  const drafted = mediaPathList(at(edited?.item, "media_paths"));
  const defaultFolder = props.downloads.folders?.default;
  // The only Media path takes everything.
  const bare = adding && was.length === 0 ? withEveryKind(BLANK_MEDIA_PATH) : BLANK_MEDIA_PATH;
  const blank = defaultFolder ? { ...bare, [DOWNLOAD_FOLDER]: defaultFolder } : bare;
  const [added, setAdded] = useState<Record<string, unknown>>(blank);
  const id = adding ? idOf(added) : (props.id ?? "");
  const before = was.find((entry) => idOf(entry) === id);
  const value = adding ? added : (drafted?.find((entry) => idOf(entry) === id) ?? before);
  const listed = (name: unknown) => was.some((entry) => idOf(entry) === name);
  const taken = adding && listed(id);
  const [nameRefused, leave] = useRefusal(!adding ? undefined : id === "" ? REQUIRED : taken ? "taken" : undefined, id);
  const write = (next: Record<string, unknown>) => {
    if (adding) setAdded(next);
    draft.setItem(LIBRARY, LIBRARY, { ...current, media_paths: put(was, next) }, file ? base : undefined);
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
    fresh: adding,
    given: (key) => (key === DOWNLOAD_FOLDER ? downloads !== "" : undefined),
    ...lookup,
    errorOf: (key) => lookup.errorOf(key) ?? (key === "path" ? overlaps : key === DOWNLOAD_FOLDER ? downloadOverlaps : undefined),
    example: ({ key }) => {
      const asked = key === "path" ? folderAsked(folder, checks[folder], savedHere) : key === DOWNLOAD_FOLDER ? downloadsAsked(downloads, downloadCheck.fresh[downloads], copied) : undefined;
      return typeof asked === "object" && !asked.ok && asked.reason ? <FieldError aside>{asked.reason}</FieldError> : undefined;
    },
    input: (input) =>
      input.field.key === "path" ? (
        <>
          <Input field={input.field} value={input.value} disabled={input.disabled} label={input.field.key} describedBy={input.describedBy} errors={input.errors} onChange={input.onChange} />
          <BrowseFolder folder={folder} label={input.field.key} disabled={input.disabled} onPick={input.onChange} />
          <FolderMark folder={folder} check={checks[folder]} saved={savedHere} />
        </>
      ) : input.field.key === DOWNLOAD_FOLDER ? (
        <>
          <Input field={input.field} value={input.value} disabled={input.disabled} label={input.field.key} describedBy={input.describedBy} errors={input.errors} onChange={input.onChange} />
          <BrowseFolder folder={downloads} label={input.field.key} disabled={input.disabled} onPick={input.onChange} />
          <CheckedMark asked={downloadsAsked(downloads, downloadCheck.fresh[downloads], copied)} />
        </>
      ) : undefined,
  };
  // The client answered after the form opened.
  useEffect(() => {
    if (!adding || !defaultFolder || at(added, DOWNLOAD_FOLDER) !== undefined) return;
    const next = { ...added, [DOWNLOAD_FOLDER]: defaultFolder };
    if (same(added, bare)) setAdded(next);
    else write(next);
  }, [defaultFolder]);
  // The move is an edit of its own.
  useEffect(() => {
    if (props.moved) draft.setItem(LIBRARY, LIBRARY, props.moved, base);
  }, []);
  const others = was.filter((entry) => idOf(entry) !== id);
  const on = RULE_KINDS.filter((kind) => value !== undefined && takes(value, kind));
  const [useRefused, leaveUse] = useRefusal(on.length === 0 ? LACKS.kind : undefined, on);
  // Every Kind needs a Media path that takes it.
  const stays = RULE_KINDS.filter((kind) => on.includes(kind) && takes(before ?? bare, kind) && !others.some((other) => takes(other, kind)));
  const switchKind = (kind: RuleKind, to: boolean) => write(kindSwitched(value ?? {}, kind, to));
  // Every refusal no field here draws, named by its key. Another Media path's path naming this one is the other half
  // of an overlap already under its path, so it is not read twice.
  const naming = new RegExp(`Media path ${id.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&")}(?![a-z0-9-])`);
  const half = (error: SaveFieldError) => id !== "" && /^media_paths\.[^.]+\.path$/.test(error.field) && naming.test(error.message);
  const elsewhere = errors.filter(
    (error) => !error.field.startsWith(`${own}.`) && !half(error),
  );
  const nameError = nameRefused ?? lookup.errorOf("id");
  const typedFolder = at(value, "path");
  const folder = folderOf(typeof typedFolder === "string" ? typedFolder : "");
  const typedDownloads = at(value, DOWNLOAD_FOLDER);
  const downloads = folderOf(typeof typedDownloads === "string" ? typedDownloads : "");
  const around = others.map(checkedAs);
  const { fresh: checks, check, copiesInto } = useFolderCheck([folder], around, () => (adding ? undefined : id), false, () => downloads);
  const downloadCheck = useFolderCheck([downloads], id === "" ? around : [...around, { id, path: folder }], () => undefined, true);
  const downloadOverlaps = overlapOf(downloadCheck.fresh[downloads], false);
  const savedHere = folder !== "" && folder === props.folder;
  const overlaps = overlapOf(checks[folder], savedHere);
  // A path that is no folder is its own field's to say.
  const copied = folder === "" || overlaps || checks[folder]?.folder === false ? false : copiesInto(folder);
  // One left as saved keeps, though its drive is off now.
  const downloadsReady = downloads === folderOf(String(at(before, DOWNLOAD_FOLDER) ?? "")) || (downloadCheck.fresh[downloads]?.folder === true && !downloadOverlaps);
  // As onboarding's step: a folder is added or moved only once it is found and overlaps nothing (BEHAVIORS 8.10).
  const folderReady = folder !== "" && (savedHere || (checks[folder]?.folder === true && !overlaps));
  return (
    <DraftDialog
      label={adding ? "Add media path" : id}
      dirty={adding ? !same(added, blank) : draft.changes > 0}
      submit={adding ? "Add media path" : "Save"}
      ready={id !== "" && folderReady && downloadsReady && lacking(current, value ?? {}).length === 0}
      onClose={() => props.onDone(false)}
    >
      <HintScope value="library.media_paths.">
        <ItemErrors errors={elsewhere} fields={[]} />
        <div onBlur={leaveUse}>
          <PlainRow name="Use for" tip={stays.length > 0 ? "storage.only" : undefined} fill={{ kinds: stays.map(kindsWord).join(" or ") }} data-key="use_for" changed={!adding && RULE_KINDS.some((kind) => on.includes(kind) !== (before !== undefined && takes(before, kind)))}>
            <span className="use-for">
              {RULE_KINDS.map((kind) => {
                const word = capitalized(kindsWord(kind));
                return (
                  <label key={kind} className="switch-word">
                    <Checkbox type="switch" on={on.includes(kind)} label={word} disabled={stays.includes(kind)} onChange={(to) => switchKind(kind, to)} />
                    <span className="kind">
                      <KindMark kind={kind} decorative />
                      {word}
                    </span>
                  </label>
                );
              })}
            </span>
            {useRefused && <FieldError>{LACKS.kind}</FieldError>}
          </PlainRow>
        </div>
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
          .filter((child) => !["id", "films", "shows", "tags"].includes(child.key))
          .map((child) =>
            child.key === "path" ? (
              <div key={child.key} onBlur={() => check(folder)}>
                <FieldEditor field={child} access={access} />
              </div>
            ) : child.key === DOWNLOAD_FOLDER ? (
              <div key={child.key} onBlur={() => (downloadCheck.check(downloads), check(folder))}>
                <FieldEditor field={{ ...child, required: true }} access={access} />
              </div>
            ) : (
              <FieldEditor key={child.key} field={child} access={access} />
            ),
          )}
        {(tagEntries(value).length > 0 || on.some((kind) => shares(current, id, kind))) && (
          <PathTagsRow
            tags={tagEntries(value)}
            known={props.tags}
            needed={needsTag(current, value ?? {})}
            told={props.moved !== undefined}
            changed={!adding && !same(tagEntries(value), tagEntries(before))}
            error={errors.find((error) => error.field === `${own}.tags` || error.field.startsWith(`${own}.tags.`))?.message}
            onChange={(next) => write(withTags(value ?? {}, next))}
          />
        )}
      </HintScope>
    </DraftDialog>
  );
}

type RuleListProps = {
  rules: PlacementRule[];
  tags: string[];
  onChange: (rules: PlacementRule[]) => void;
};

/** A Media path's Tags on a line: a chip an entry, its Tags joined with `+`, then Add Tag. `needed`: at least one; `told`: said at once, not on leaving the row. */
function PathTagsRow({ tags, known, needed, told, changed, error, onChange }: { tags: string[][]; known: string[]; needed: boolean; told: boolean; changed: boolean; error?: string; onChange: (tags: string[][]) => void }) {
  const [typed, setTyped] = useState("");
  const form = tagsOf(typed);
  const tooLong = form.some(tagTooLong);
  const none = needed && tags.length === 0 ? LACKS.tags : undefined;
  const [refused, leave] = useRefusal(tooLong ? `at most ${TAG_MAX_CHARS} characters` : none, typed);
  const shown = refused ?? error ?? (told ? none : undefined);
  // Left by a press on Save, the Tag is added before its click.
  useHold(form.length > 0);
  const has = (entry: string[]) => tags.some((other) => same(other, entry));
  const add = () => {
    if (form.length === 0 || tooLong) return;
    if (!has(form)) onChange([...tags, form]);
    setTyped("");
  };
  return (
    <div
      className={`field${changed ? " changed" : ""}${shown ? " invalid" : ""}`}
      data-key="tags"
      onBlur={(event) => {
        afterPress(add);
        leave(event);
      }}
    >
      <span className="field-key">
        Tags
        <RequiredMark when={needed} />
        <Help tip="library.media_paths.tags" about="Tags" />
      </span>
      <div className="field-value">
        <ul className="tags">
          {tags.map((entry) => {
            const words = entry.join(" + ");
            return (
              <li key={words} className="tag">
                {words}
                <ButtonLink label={`Remove tag ${words}`} confirm={deleteOf(`tag ${words}`, "Remove")} onClick={() => onChange(tags.filter((other) => other !== entry))}>
                  ×
                </ButtonLink>
              </li>
            );
          })}
          <li className="tag-add">
            <TagsBox label="Add tag" placeholder="Add tag" typed={typed} known={known} has={(tag) => has([tag])} invalid={tooLong} onType={setTyped} onEnter={add} />
          </li>
        </ul>
        {shown && <FieldError>{shown}</FieldError>}
      </div>
    </div>
  );
}

/** A Tracker's placement rules, a row each. */
export function Rules({ field, name = field.key, errors, changed, empty, ...list }: RuleListProps & {
  field: Field;
  /** The key as the page shows it. */
  name?: string;
  errors: string[];
  changed?: boolean;
  /** What no rule means, where it is not none. */
  empty?: string;
}) {
  const { rules } = list;
  return (
    <div className={`field${changed ? " changed" : ""}${errors.length > 0 ? " invalid" : ""}`} data-key={field.key}>
      <FieldKey name={name}>
        <HelpMark field={field} name={name} />
      </FieldKey>
      <div className="field-value rules">
        {rules.length === 0 && empty && <span className="muted">{empty}</span>}
        <RuleList {...list} />
        {errors.map((error) => (
          <FieldError key={error}>{error}</FieldError>
        ))}
      </div>
    </div>
  );
}

/** One row a rule with the bin, and Add under them for an empty row. */
function RuleList({ rules, onChange, ...props }: RuleListProps) {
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
  return (
    <>
      {(rules.length > 0 || opened) && (
        <ul className="rule-rows">
          {[...rules.map((rule, index) => (
            <RuleRow
              key={rowKeys[index]}
              fresh={rowKeys[index] === added}
              name={`rule ${index + 1}`}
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
              name={`rule ${rules.length + 1}`}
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
        onClick={() => {
          const key = next.current++;
          setKeys([...rowKeys, key]);
          setAdded(key);
          // A Kind not picked yet: a save refuses it at its row.
          onChange([...rules, {} as PlacementRule]);
        }}
      >
        Add rule
      </ButtonSecondary>
    </>
  );
}

/** One rule: its Kind, then Tags suggested from those Titles have. `tagsRef`: Enter opened it, so its Tags take focus. */
function RuleRow(props: { fresh?: boolean; tagsRef?: RefObject<HTMLInputElement | null>; onEnter: (kind: RuleKind) => void; name: string; rule: PlacementRule; tags: string[]; onChange: (rule: PlacementRule) => void; onRemove: () => void }) {
  const { rule } = props;
  // As typed, so a comma after a Tag stays while the rule keeps them parsed.
  const [typed, setTyped] = useState(tagsText(rule.tags ?? []));
  const [refused, leave] = useRefusal(!rule.kind ? REQUIRED : undefined, typed);
  const withTags = (kind: RuleKind | undefined, text: string) => {
    const tags = tagsOf(text);
    return { ...(kind ? { kind } : {}), ...(tags.length > 0 ? { tags } : {}) } as PlacementRule;
  };
  return (
    <li className="rule-row" onBlur={leave}>
      <select aria-label={`Kind of ${props.name}`} autoFocus={props.fresh} value={rule.kind ?? ""} onChange={(event) => props.onChange(withTags(event.target.value as RuleKind, typed))}>
        {!rule.kind && <option value="" />}
        {RULE_KINDS.map((option) => (
          <option key={option} value={option}>
            {kindWord(option)}
          </option>
        ))}
      </select>
      <TagsBox
        label={`Tags of ${props.name}`}
        ref={props.tagsRef}
        autoFocus={props.tagsRef !== undefined}
        typed={typed}
        known={props.tags}
        onEnter={() => rule.kind && tagsOf(typed).length > 0 && props.onEnter(rule.kind as RuleKind)}
        onType={(text) => {
          setTyped(text);
          props.onChange(withTags(rule.kind, text));
        }}
      />
      <BinButton word="Remove" what={`${props.name}${typed ? `: ${typed}` : ""}`} onDelete={props.onRemove} />
      {refused && <FieldError>{refused}</FieldError>}
    </li>
  );
}
