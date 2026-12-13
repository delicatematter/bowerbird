import type { ReactNode } from "react";
import { call } from "../api";
import { MetadataNotice } from "../attribution";
import { ErrorBox, Loading, useLoad } from "../common";
import { DraftProvider } from "../fields";
import { Link } from "../router";
import type { SystemInfoOutput, User, WarningListOutput } from "../types";
import { Account } from "./Account";
import { ClientPill, Downloads } from "./Downloads";
import { Indexers } from "./Indexers";
import { OnDisk, useOnDiskWaiting } from "./OnDisk";
import { Profiles } from "./Profiles";
import { ConfigItems, Roots, SettingValues, useUnknownPages, type SettingsPage } from "./SettingsBlocks";
import { Schedules } from "./Schedules";
import { Secrets } from "./Secrets";
import { IMPORT_STEP_PATH, ONBOARDING_PATH } from "./Onboarding";
import { Warnings, warningsChanged } from "./Warnings";
import { Tooltip } from "../tooltip";
import { countOf } from "../words";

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
  { page: "schedules", label: "Schedules" },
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

export type Waiting = { page: SettingsPage; count: number; words: string[] };

/** What waits for a person, by subpage in side-list order; the header and the side list both read it. */
export function useWaiting(): Waiting[] {
  const disk = useOnDiskWaiting();
  const warnings = useOpenWarnings();
  const unknown = useUnknownPages();
  return SETTINGS.flatMap(({ page }) => {
    const keys = unknown.filter((home) => home === page).length;
    const counts: [number, string][] = [];
    if (page === "disk") {
      counts.push([disk.files, `${disk.files} not recognised`], [disk.picks, `${disk.picks} to pick`]);
      counts.push([disk.notFound, `${disk.notFound} not found`]);
    }
    if (page === "warnings") counts.push([warnings.open, countOf(warnings.open, "Warning")]);
    counts.push([keys, countOf(keys, "unknown setting")]);
    const shown = counts.filter(([n]) => n > 0);
    const count = shown.reduce((sum, [n]) => sum + n, 0);
    return count > 0 ? [{ page, count, words: shown.map(([, words]) => words) }] : [];
  });
}

function Count({ count }: { count?: number }) {
  return count ? <span className="nav-count">{count}</span> : null;
}

/** A side list of the subpages beside the one open; a list across the top on a narrow window. */
export function SettingsLayout({ path, children }: { path: string; children: ReactNode }) {
  const waiting = useWaiting();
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
                  <Count count={waiting.find((w) => w.page === page)?.count} />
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
          <Tooltip text={commit} focusable>
            <code>{commit.slice(0, 8)}</code>
          </Tooltip>
        )}
      </dd>
    </dl>
  );
}

function Subpage(props: { page: SettingsPage; title: string; head?: ReactNode; children?: ReactNode }) {
  return (
    <section>
      <div className="page-head">
        <h1>{props.title}</h1>
        {props.head}
      </div>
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
    case "library":
      return (
        <Subpage page={page} title="Library">
          <Roots />
          <p>
            <Link to={ONBOARDING_PATH}>Onboarding</Link> · <Link to={IMPORT_STEP_PATH}>Import</Link>
          </p>
        </Subpage>
      );
    case "disk":
      return <OnDisk />;
    case "profiles":
      return (
        <>
          <Profiles />
          <SettingValues page={page} />
        </>
      );
    case "indexers":
      return <Indexers />;
    case "downloads":
      return (
        <Subpage page={page} title="Downloads" head={<ClientPill />}>
          <Downloads />
        </Subpage>
      );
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
      return (
        <Subpage page={page} title="Advanced">
          <Build />
          <Secrets />
        </Subpage>
      );
  }
}
