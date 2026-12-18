import { useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { MetadataNotice } from "../attribution";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { DraftProvider } from "../fields";
import { Link } from "../router";
import { useKeyColumn } from "../key-column";
import type { InstallRotateOutput, SystemInfoOutput, User } from "../types";
import { Account } from "./Account";
import { ClientHead } from "./Downloads";
import { TrackersAndAdapters } from "./Adapters";
import { ORGANIZER } from "./Organizer";
import { TUNER } from "../tuner";
import { ConfigItems, DnsName, MediaPaths, MetadataSources, SettingValues, type SettingsPage } from "./SettingsBlocks";
import { Schedules } from "./Schedules";
import { Stats } from "./Stats";
import { Secrets } from "./Secrets";
import { IMPORT_STEP_PATH, ONBOARDING_PATH } from "../onboarding";
import { Warnings } from "./Warnings";
import { CompareConnections } from "./CompareConnections";

type Entry = { page: SettingsPage | typeof ORGANIZER; label: string };

/** Drawn full width without the side list, not as a subpage. */
const DENSE: string[] = [ORGANIZER, TUNER];

/** The subpages in the side list. */
export const SETTINGS: Entry[] = [
  { page: ORGANIZER, label: "Organizer" },
  { page: "storage", label: "Storage" },
  { page: "tuner", label: "Tuner" },
  { page: "trackers", label: "Trackers" },
  { page: "downloads", label: "Downloads" },
  { page: "metadata", label: "Metadata" },
  { page: "account", label: "Sign-in and Tokens" },
  { page: "connections", label: "Connections" },
  { page: "schedules", label: "Schedules" },
  { page: "warnings", label: "Warnings" },
  { page: "stats", label: "Stats" },
  { page: "advanced", label: "Advanced" },
];

/** Where `/settings` lands: the Organizer draws no side list to go on from. */
export const FIRST_SETTINGS = "/settings/storage";

export function isSettingsPage(page: string): page is SettingsPage {
  return !DENSE.includes(page) && SETTINGS.some((entry) => entry.page === page);
}

/** A side list of the subpages beside the one open; a list across the top on a narrow window. */
export function SettingsLayout({ path, children }: { path: string; children: ReactNode }) {
  const page = useRef<HTMLDivElement>(null);
  useKeyColumn(page);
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
      <div className="settings-page" ref={page}>
        {children}
      </div>
    </div>
  );
}

/** Which Bowerbird is running. */
function Build() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), false);
  if (info.status === "loading") return <Loading />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  const { version, commit } = info.value;
  return (
    <dl className="fields">
      <dt>Version</dt>
      <dd>{version}</dd>
      <dt>Commit</dt>
      <dd>
        {commit === "unknown" ? (
          <span className="muted">unknown</span>
        ) : (
          <code title={commit}>{commit.slice(0, 8)}</code>
        )}
      </dd>
    </dl>
  );
}

/** The id this install sends to its relay, and Rotate, which makes a new one. */
function InstallId() {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), false);
  const rotate = useAction();
  const [rotated, setRotated] = useState<string>();
  if (info.status === "loading") return <Loading />;
  if (info.status === "failed") return <ErrorBox error={info.error} />;
  return (
    <dl className="fields">
      <dt>Install ID</dt>
      <dd>
        <code>{rotated ?? info.value.install_id}</code>{" "}
        <button type="button" disabled={rotate.pending} onClick={() => void rotate.run(() => call<InstallRotateOutput>("install_rotate", {}), (out) => setRotated(out.install_id))}>
          Rotate
        </button>
        {rotate.error && <ErrorBox error={rotate.error} />}
      </dd>
    </dl>
  );
}

function Subpage(props: { page: SettingsPage; head: ReactNode; children?: ReactNode }) {
  return (
    <section>
      {props.head}
      {props.children}
      <ConfigItems page={props.page} />
      <SettingValues page={props.page} />
    </section>
  );
}

/** One subpage: its own blocks, its Config items, then its settings, all saved by one Save. */
export function SettingsSubpage(props: { page: SettingsPage; user: User; onChanged: () => void }) {
  return (
    <DraftProvider key={props.page}>
      <Blocks {...props} />
    </DraftProvider>
  );
}

function Blocks({ page, user, onChanged }: { page: SettingsPage; user: User; onChanged: () => void }) {
  switch (page) {
    case "storage":
      return (
        <Subpage page={page} head={<PageHead title="Storage" />}>
          <MediaPaths />
          <p>
            <Link to={ONBOARDING_PATH}>Onboarding</Link> · <Link to={IMPORT_STEP_PATH}>Import</Link>
          </p>
        </Subpage>
      );
    case "tuner":
      return null;
    case "trackers":
      return <TrackersAndAdapters />;
    case "downloads":
      return <Subpage page={page} head={<ClientHead title="Downloads" />} />;
    case "metadata":
      return (
        <section>
          <PageHead title="Metadata" />
          <MetadataNotice />
          <InstallId />
          <MetadataSources />
        </section>
      );
    case "account":
      return (
        <>
          <Account user={user} onChanged={onChanged} />
          <SettingValues page={page} />
        </>
      );
    case "connections":
      return (
        <section>
          <PageHead title="Connections" />
          <CompareConnections />
          <ConfigItems page={page} />
        </section>
      );
    case "warnings":
      return (
        <>
          <Warnings />
          <SettingValues page={page} />
        </>
      );
    case "schedules":
      return (
        <>
          <Schedules />
          <SettingValues page={page} />
        </>
      );
    case "stats":
      return <Stats />;
    case "advanced":
      return (
        <Subpage page={page} head={<PageHead title="Advanced" />}>
          <Build />
          <DnsName />
          <Secrets />
        </Subpage>
      );
  }
}
