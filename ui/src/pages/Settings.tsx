import { useState, type ReactNode } from "react";
import { call } from "../api";
import { PageHead, SettingsGroup } from "../page-head";
import { AskedMark, ButtonSecondary } from "../button";
import { MetadataCredits, MetadataInUse } from "../attribution";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { AskDelete } from "../delete";
import { DraftProvider, PlainRow } from "../fields";
import { Link } from "../router";
import type { CacheClearOutput, InstallRotateOutput, SystemInfoOutput, User } from "../types";
import { useClientSwitch } from "../client-switch";
import { pickedOnly } from "../download-client";
import { namesWords } from "../naming";
import { useSaveConfirm } from "../save-confirm";
import { useSettings } from "../settings";
import { Account } from "./Account";
import { ClientConnect, useChosenClient, useClientState } from "./Downloads";
import { TrackersAndAdapters } from "./Adapters";
import { Tuner } from "./Tuner";
import { NameRules } from "./NameRules";
import { ConfigItems, Feedback, LetsEncrypt, Matching, MediaPaths, MetadataSources, Server, SettingValues, type SettingsPage } from "./SettingsBlocks";
import { Schedules } from "./Schedules";
import { Secrets } from "./Secrets";
import { TagRules } from "./TagRules";
import { Warnings } from "./Warnings";
import { CompareConnections } from "./CompareConnections";
import { STEP_MARK_WORDS } from "../words";

type Entry = { page: SettingsPage; label: string };

/** The subpages in the side list. */
export const SETTINGS: Entry[] = [
  { page: "storage", label: "Storage" },
  { page: "tuner", label: "Tuner" },
  { page: "trackers", label: "Trackers" },
  { page: "downloads", label: "Downloads" },
  { page: "metadata", label: "Metadata" },
  { page: "account", label: "Sign-in and Tokens" },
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
            const on = path === to || path.startsWith(`${to}/`);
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

/** Every cache holds answers of the metadata sources, so none is named. */
function MetadataCaches() {
  const [deleted, setDeleted] = useState(false);
  return (
    <SettingsGroup title="Caches">
      <PlainRow name="Metadata caches" tip="metadata.caches">
        <AskDelete
          what="the metadata caches"
          onDelete={async () => {
            setDeleted(false);
            await call<CacheClearOutput>("cache_clear", {});
            setDeleted(true);
          }}
          button={(ask) => (
            <button type="button" aria-label="Delete the metadata caches" onClick={ask}>
              Delete…
            </button>
          )}
        >
          <p>The next metadata refresh looks every Title up again</p>
        </AskDelete>
        {deleted && <AskedMark asked={{ ok: true }} done={STEP_MARK_WORDS.done} />}
      </PlainRow>
    </SettingsGroup>
  );
}

function Subpage(props: { page: SettingsPage; head: ReactNode; children?: ReactNode; after?: ReactNode }) {
  return (
    <section>
      {props.head}
      {props.children}
      <ConfigItems page={props.page} />
      <SettingValues page={props.page} />
      {props.after}
    </section>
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
  const naming = useSaveConfirm(namesWords);
  const asks = props.page === "downloads" ? switching : props.page === "storage" ? naming : undefined;
  // Warnings has no setting, the Tuner saves by its own Apply (rule 38), and Trackers saves each thing where it is edited.
  if (["warnings", "tuner", "trackers"].includes(props.page)) return <Blocks {...props} />;
  return (
    <>
      <DraftProvider key={props.page} inHead={props.page === "storage"} only={pickedOnly(values)} ask={asks?.ask}>
        <Blocks {...props} />
      </DraftProvider>
      {asks?.dialog}
    </>
  );
}

function Blocks({ page, user, onChanged }: { page: SettingsPage; user: User; onChanged: () => void }) {
  switch (page) {
    case "storage":
      return (
        <Subpage page={page} head={<PageHead title="Storage" />} after={<NameRules />}>
          <MediaPaths />
        </Subpage>
      );
    case "tuner":
      return <Tuner />;
    case "trackers":
      return <TrackersAndAdapters />;
    case "downloads":
      return <DownloadSettings />;
    case "metadata":
      return (
        <section>
          <PageHead title="Metadata" />
          <TagRules />
          <MetadataInUse />
          <MetadataSources>
            <InstallId />
          </MetadataSources>
          <MetadataCaches />
          <Feedback />
          <MetadataCredits />
        </section>
      );
    case "account":
      return <Account user={user} onChanged={onChanged} />;
    case "connections":
      return (
        <section>
          <PageHead title="Connections" />
          <CompareConnections />
          <ConfigItems page={page} />
        </section>
      );
    case "warnings":
      return <Warnings />;
    case "schedules":
      return (
        <>
          <Schedules />
          <SettingValues page={page} title="General" />
        </>
      );
    case "advanced":
      return (
        <>
          <Subpage page={page} head={<PageHead title="Advanced" />}>
            <Server />
            <LetsEncrypt />
            <Matching />
          </Subpage>
          <Secrets />
          <Build />
        </>
      );
  }
}
