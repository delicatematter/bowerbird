import { useState, type ReactNode } from "react";
import { call } from "../api";
import { PageHead, SettingsGroup } from "../page-head";
import { ADAPTERS } from "./AdapterPage";
import { AskedMark, ButtonSecondary } from "../button";
import { MetadataCredits, MetadataInUse } from "../attribution";
import { anyLoading, ErrorBox, Loading, readBack, useAction, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { deleteOf } from "../confirm";
import { DraftProvider, PlainRow, useSecretList } from "../fields";
import { Link } from "../router";
import type { CacheClearOutput, ConfigSchemaOutput, InstallRotateOutput, SystemInfoOutput, User, WebhookKeyRotateOutput } from "../types";
import { WebhookKey, useWebhookKey } from "../webhook-key";
import { useClientSwitch } from "../client-switch";
import { pickedOnly } from "../download-client";
import { useSettings } from "../settings";
import { Account } from "./Account";
import { ClientConnect, useChosenClient, useClientState } from "./Downloads";
import { TrackersAndAdapters } from "./Adapters";
import { Tuner } from "./Tuner";
import { NameRules } from "./NameRules";
import { ConfigItems, Feedback, Https, Matching, MediaPaths, MetadataSources, Security, Server, SettingValues, useDownloadChecks, useSavedLibrary, type SettingsPage } from "./SettingsBlocks";
import { useFeedbackSent } from "./FeedbackSent";
import { Schedules } from "./Schedules";
import { Secrets } from "./Secrets";
import { Automations } from "./Automations";
import { useConfigList } from "./Trackers";
import { Warnings } from "./Warnings";
import { CompareConnections } from "./CompareConnections";
import { ROTATING_LABEL, STEP_MARK_WORDS } from "../words";

type Entry = { page: SettingsPage; label: string };

/** The subpages in the side list. */
export const SETTINGS: Entry[] = [
  { page: "storage", label: "Storage" },
  { page: "tuner", label: "Tuner" },
  { page: "trackers", label: "Trackers" },
  { page: "downloads", label: "Downloads" },
  { page: "metadata", label: "Metadata" },
  { page: "automations", label: "Automations" },
  { page: "account", label: "Sign-in and tokens" },
  { page: "connections", label: "Connections" },
  { page: "schedules", label: "Schedules" },
  { page: "warnings", label: "Warnings" },
  { page: "advanced", label: "Advanced" },
];

/** Where `/settings` lands. */
export const FIRST_SETTINGS = "/settings/storage";

export function isSettingsPage(page: string): page is SettingsPage {
  return SETTINGS.some((entry) => entry.page === page);
}

/** A side list of the subpages beside the one open; a list across the top on a narrow window. */
export function SettingsLayout({ path, children }: { path: string; children: ReactNode }) {
  return (
    <div className="settings-layout">
      <nav className="settings-side" aria-label="Settings">
        <ul>
          {SETTINGS.map(({ page, label }) => {
            const to = `/settings/${page}`;
            // An Adapter's page is opened from Trackers.
            const on = path === to || path.startsWith(`${to}/`) || (page === "trackers" && path.startsWith(`${ADAPTERS}/`));
            return (
              <li key={page}>
                <Link to={to} current={on}>
                  {label}
                </Link>
              </li>
            );
          })}
        </ul>
      </nav>
      <SettingsPane>{children}</SettingsPane>
    </div>
  );
}

/** Where settings are drawn. */
export function SettingsPane({ children }: { children: ReactNode }) {
  return <div className="settings-page">{children}</div>;
}

/** Which Bowerbird is running. */
function Build() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), false);
  if (info.status === "loading") return <Loading />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  const { version, commit } = info.value;
  return (
    <SettingsGroup title="Build">
      <PlainRow name="Version">{version}</PlainRow>
      <PlainRow name="Commit">{commit === "unknown" ? <span className="muted">unknown</span> : <code title={commit}>{commit.slice(0, 8)}</code>}</PlainRow>
    </SettingsGroup>
  );
}

/** The id this install sends to its relay, and Rotate, which makes a new one. */
function InstallId() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}));
  const rotate = useAction();
  if (info.status === "loading") return <Loading />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  return (
    <PlainRow name="Install ID">
      <code>{info.value.install_id}</code>
      <ButtonSecondary disabled={rotate.pending} onClick={() => void rotate.run(() => call<InstallRotateOutput>("install_rotate", {}))}>
        Rotate
      </ButtonSecondary>
      {rotate.error && <ErrorBox error={rotate.error} />}
    </PlainRow>
  );
}

/** How long webhooks are sent again, the key they are signed with, and Rotate, which makes a new one. */
function Webhooks() {
  const [rotated, setRotated] = useState(false);
  return (
    <SettingValues
      page="advanced"
      only={["webhook.max_retry_duration"]}
      title="Webhooks"
      after={
        <PlainRow name="Public key" tip="webhook.key">
          <WebhookKey />
          <ButtonSecondary
            label="Rotate the webhook signing key"
            confirm={{ title: "Rotate the webhook signing key?", text: "Each receiver must take the new public key", action: "Rotate", doing: ROTATING_LABEL }}
            onClick={async () => {
              setRotated(false);
              await call<WebhookKeyRotateOutput>("webhook_key_rotate", {});
              await readBack();
              setRotated(true);
            }}
          >
            Rotate
          </ButtonSecondary>
          {rotated && (
            <>
              <AskedMark asked={{ ok: true }} done={STEP_MARK_WORDS.done} />
              <span>Download the new public key</span>
            </>
          )}
        </PlainRow>
      }
    />
  );
}

/** Every cache holds answers of the metadata sources, so none is named. */
function MetadataCaches() {
  const [deleted, setDeleted] = useState(false);
  return (
    <SettingsGroup title="Caches">
      <PlainRow name="Metadata caches" tip="metadata.caches">
        <ButtonSecondary
          label="Delete the metadata caches"
          confirm={{ ...deleteOf("the metadata caches"), text: "The next metadata refresh looks every title up again" }}
          onClick={async () => {
            setDeleted(false);
            await call<CacheClearOutput>("cache_clear", {});
            setDeleted(true);
          }}
        >
          Delete…
        </ButtonSecondary>
        {deleted && <AskedMark asked={{ ok: true }} done={STEP_MARK_WORDS.done} />}
      </PlainRow>
    </SettingsGroup>
  );
}

/** A page of several blocks: only its head while what they stand on `waits`. */
function Subpage({ title, waits, children }: { title: string; waits: boolean; children: ReactNode }) {
  return (
    <section>
      <PageHead title={title} />
      {waits ? <Loading /> : children}
    </section>
  );
}

function StorageSettings() {
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const waits = anyLoading(useSettings(), useMediaPaths(), useLibraryConfig(), schema);
  return waits ? (
    <Subpage title="Storage" waits>
      {null}
    </Subpage>
  ) : (
    <StorageBlocks />
  );
}

/** Mounted once the Library is read, so its download folders are asked about at once. */
function StorageBlocks() {
  const folders = useDownloadChecks(useSavedLibrary());
  return (
    <Subpage title="Storage" waits={folders.waits}>
      <MediaPaths folders={folders} />
      <ConfigItems page="storage" />
      <SettingValues page="storage" />
      <NameRules />
    </Subpage>
  );
}

function MetadataSettings() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}));
  const sent = useFeedbackSent();
  return (
    <Subpage title="Metadata" waits={anyLoading(useSettings(), useSecretList(), info) || (!sent.items && !sent.error)}>
      <MetadataInUse />
      <MetadataSources>
        <InstallId />
      </MetadataSources>
      <MetadataCaches />
      <Feedback sent={sent} />
      <MetadataCredits />
    </Subpage>
  );
}

function ConnectionSettings() {
  return (
    <Subpage title="Connections" waits={anyLoading(useSettings(), useSecretList(), useConfigList("jellyfin_sink"), useConfigList("plex_server"), useConfigList("list"))}>
      <CompareConnections />
      <ConfigItems page="connections" />
    </Subpage>
  );
}

/** The tracker list is not waited for: see Security in design-language.md's exceptions. */
function AdvancedSettings() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}));
  const waits = anyLoading(useSettings(), useSecretList(), info, useWebhookKey());
  return (
    <>
      <Subpage title="Advanced" waits={waits}>
        <Server />
        <Https />
        <Matching />
        <Security />
        <Webhooks />
        <ConfigItems page="advanced" />
        <SettingValues page="advanced" />
      </Subpage>
      {!waits && (
        <>
          <Secrets />
          <Build />
        </>
      )}
    </>
  );
}

function DownloadSettings() {
  const client = useClientState();
  return (
    <section>
      <PageHead title="Downloads" />
      <ConfigItems page="downloads" />
      <SettingValues page="downloads" under={{ [useChosenClient()]: <ClientConnect shown={client} /> }} />
    </section>
  );
}

/** One subpage: its own blocks, its Config items, then its settings, all saved by one Save. Storage's Media paths save themselves. */
export function SettingsSubpage(props: { page: SettingsPage; user: User; onChanged: () => void }) {
  const settings = useSettings();
  const values = settings.status === "ready" ? settings.value.values : undefined;
  const switching = useClientSwitch(values);
  // Warnings has no setting, the Tuner saves by its own Apply (rule 38), and Trackers and Automations save each thing where it is edited.
  if (["warnings", "tuner", "trackers", "automations"].includes(props.page)) return <Blocks {...props} />;
  return (
    <>
      <DraftProvider key={props.page} inHead={props.page === "storage"} only={pickedOnly(values)} ask={props.page === "downloads" ? switching.ask : undefined}>
        <Blocks {...props} />
      </DraftProvider>
      {switching.dialog}
    </>
  );
}

function Blocks({ page, user, onChanged }: { page: SettingsPage; user: User; onChanged: () => void }) {
  switch (page) {
    case "storage":
      return <StorageSettings />;
    case "tuner":
      return <Tuner />;
    case "trackers":
      return <TrackersAndAdapters />;
    case "downloads":
      return <DownloadSettings />;
    case "metadata":
      return <MetadataSettings />;
    case "automations":
      return <Automations />;
    case "account":
      return <Account user={user} onChanged={onChanged} />;
    case "connections":
      return <ConnectionSettings />;
    case "warnings":
      return <Warnings />;
    case "schedules":
      return <Schedules />;
    case "advanced":
      return <AdvancedSettings />;
  }
}
