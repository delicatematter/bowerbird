import type { ReactNode } from "react";
import { call } from "../api";
import { MetadataNotice } from "../attribution";
import { Ago, Empty, ErrorBox, Loading, useLoad } from "../common";
import { Link } from "../router";
import type { BackupListOutput, User, WarningListOutput } from "../types";
import { sizeLabel } from "../words";
import { Account } from "./Account";
import { OnDisk, useOnDiskWaiting } from "./OnDisk";
import { Profiles } from "./Profiles";
import { ConfigItems, Roots, SettingValues, type SettingsPage } from "./SettingsBlocks";
import { Schedules } from "./Schedules";
import { ONBOARDING_PATH } from "./Onboarding";
import { Warnings, warningsChanged } from "./Warnings";

type Entry = { page: SettingsPage; label: string };

/** The subpages in the side list; the first is where `/settings` lands. */
export const SETTINGS: Entry[] = [
  { page: "library", label: "Library" },
  { page: "disk", label: "On disk" },
  { page: "profiles", label: "Profiles" },
  { page: "indexers", label: "Indexers" },
  { page: "downloads", label: "Downloads" },
  { page: "metadata", label: "Metadata" },
  { page: "account", label: "Sign-in and Tokens" },
  { page: "connections", label: "Connections" },
  { page: "backups", label: "Backups" },
  { page: "schedules", label: "Schedules" },
  { page: "takeover", label: "Takeover" },
  { page: "warnings", label: "Warnings" },
  { page: "advanced", label: "Advanced" },
];

const FIRST = `/settings/${SETTINGS[0]?.page ?? "library"}`;

/** Old top-level addresses and where they live now. */
export const MOVED: Record<string, string> = {
  "/disk": "/settings/disk",
  "/warnings": "/settings/warnings",
  "/profiles": "/settings/profiles",
  "/config": "/settings/library",
  "/account": "/settings/account",
};

/** Settings addresses that changed: Settings itself opens its first subpage; Config was split up. */
export const RENAMED: Record<string, string> = {
  "/settings": FIRST,
  "/settings/config": FIRST,
};

export function isSettingsPage(page: string): page is SettingsPage {
  return SETTINGS.some((entry) => entry.page === page);
}

export function useOpenWarnings(): { open: number; dismissed: number } {
  const all = useLoad("warning_list", () => call<WarningListOutput>("warning_list", { limit: 1 }), warningsChanged);
  const hidden = useLoad(
    "warning_list:dismissed",
    () => call<WarningListOutput>("warning_list", { dismissed: true, limit: 1 }),
    warningsChanged,
  );
  return {
    open: all.status === "ready" ? all.value.total : 0,
    dismissed: hidden.status === "ready" ? hidden.value.total : 0,
  };
}

function Count({ page }: { page: SettingsPage }) {
  const disk = useOnDiskWaiting();
  const warnings = useOpenWarnings();
  const count = page === "disk" ? disk.files + disk.picks + disk.notFound : page === "warnings" ? warnings.open : 0;
  return count > 0 ? <span className="nav-count">{count}</span> : null;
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
                <Link to={to} className={on ? "on" : undefined}>
                  {label}
                  <Count page={page} />
                </Link>
              </li>
            );
          })}
        </ul>
      </nav>
      <div className="settings-page">{children}</div>
    </div>
  );
}

function Subpage(props: { page: SettingsPage; title: string; children?: ReactNode }) {
  return (
    <section>
      <div className="page-head">
        <h1>{props.title}</h1>
      </div>
      {props.children}
      <ConfigItems page={props.page} />
      <SettingValues page={props.page} />
    </section>
  );
}

/** One subpage: its own blocks, its Config items, then its settings. */
export function SettingsSubpage({ page, user, onChanged }: { page: SettingsPage; user: User; onChanged: () => void }) {
  switch (page) {
    case "library":
      return (
        <Subpage page={page} title="Library">
          <Roots />
          <p>
            <Link to={ONBOARDING_PATH}>Onboarding</Link>
          </p>
        </Subpage>
      );
    case "disk":
      return <OnDisk />;
    case "profiles":
      return (
        <>
          <Profiles />
          <ConfigItems page={page} />
          <SettingValues page={page} />
        </>
      );
    case "indexers":
      return <Subpage page={page} title="Indexers" />;
    case "downloads":
      return <Subpage page={page} title="Downloads" />;
    case "metadata":
      return (
        <Subpage page={page} title="Metadata">
          <MetadataNotice />
        </Subpage>
      );
    case "account":
      return (
        <>
          <Account user={user} onChanged={onChanged} />
          <SettingValues page={page} />
        </>
      );
    case "connections":
      return <Subpage page={page} title="Connections" />;
    case "backups":
      return (
        <Subpage page={page} title="Backups">
          <BackupList />
        </Subpage>
      );
    case "takeover":
      return <Subpage page={page} title="Takeover" />;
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
    case "advanced":
      return <Subpage page={page} title="Advanced" />;
  }
}

function BackupList() {
  const loaded = useLoad(
    "backup_list",
    () => call<BackupListOutput>("backup_list", {}),
    (change) => change.kind === "event" && change.event.name.startsWith("backup_"),
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { backups } = loaded.value;
  if (backups.length === 0) return <Empty title="No backup yet" />;
  return (
    <table className="list">
      <tbody>
        {backups.map((backup) => (
          <tr key={backup.name}>
            <td>
              <code>{backup.name}</code>
            </td>
            <td className="muted">
              <Ago at={backup.created_at} />
            </td>
            <td className="muted">{sizeLabel(backup.size_bytes)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

