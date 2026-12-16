import { useState, type ReactNode } from "react";
import { call } from "../api";
import { MetadataNotice } from "../attribution";
import { ErrorBox, Loading, useAction, useLoad } from "../common";
import { DraftProvider } from "../fields";
import { Link } from "../router";
import type { CompareTestOutput, SystemInfoOutput, User } from "../types";
import { Account } from "./Account";
import { ClientPill, Downloads } from "./Downloads";
import { Trackers } from "./Trackers";
import { Profiles } from "./Profiles";
import { ConfigItems, MediaPaths, SettingValues, type SettingsPage } from "./SettingsBlocks";
import { Schedules } from "./Schedules";
import { Secrets } from "./Secrets";
import { IMPORT_STEP_PATH, ONBOARDING_PATH } from "../onboarding";
import { Warnings, useOpenWarnings } from "./Warnings";
import { REACHED_WORDS, countOf, pillClass } from "../words";

type Entry = { page: SettingsPage; label: string };

/** The subpages in the side list; the first is where `/settings` lands. */
export const SETTINGS: Entry[] = [
  { page: "library", label: "Library" },
  { page: "profiles", label: "Profiles" },
  { page: "trackers", label: "Trackers" },
  { page: "downloads", label: "Downloads" },
  { page: "metadata", label: "Metadata" },
  { page: "account", label: "Sign-in and Tokens" },
  { page: "connections", label: "Connections" },
  { page: "schedules", label: "Schedules" },
  { page: "warnings", label: "Warnings" },
  { page: "advanced", label: "Advanced" },
];

export const FIRST_SETTINGS = `/settings/${SETTINGS[0]?.page ?? "library"}`;

export function isSettingsPage(page: string): page is SettingsPage {
  return SETTINGS.some((entry) => entry.page === page);
}

export type Waiting = { page: SettingsPage; count: number; words: string[] };

/** What waits for a person in Settings: open Warnings; the header and the side list both read it. */
export function useWaiting(): Waiting[] {
  const warnings = useOpenWarnings();
  return warnings > 0 ? [{ page: "warnings", count: warnings, words: [countOf(warnings, "Warning")] }] : [];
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
          <code title={commit}>{commit.slice(0, 8)}</code>
        )}
      </dd>
    </dl>
  );
}

/** Tests the stored Sonarr and Radarr of the `compare` section, as last saved. */
function CompareTest() {
  const test = useAction();
  const [reached, setReached] = useState<CompareTestOutput>();
  const sources = [
    ["Sonarr", reached?.sonarr],
    ["Radarr", reached?.radarr],
  ] as const;
  return (
    <>
      {sources.map(
        ([name, word]) =>
          word && (
            <span key={name} className={pillClass(word === "ready" ? undefined : "trouble")}>
              {name} {REACHED_WORDS[word]}
            </span>
          ),
      )}
      <button type="button" disabled={test.pending} onClick={() => test.run(() => call<CompareTestOutput>("compare_test"), setReached)}>
        Test
      </button>
      {test.error && <ErrorBox error={test.error} />}
    </>
  );
}

function Subpage(props:{ page: SettingsPage; title: string; head?: ReactNode; children?: ReactNode }) {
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
          <MediaPaths />
          <p>
            <Link to={ONBOARDING_PATH}>Onboarding</Link> · <Link to={IMPORT_STEP_PATH}>Import</Link>
          </p>
        </Subpage>
      );
    case "profiles":
      return (
        <>
          <Profiles />
          <SettingValues page={page} />
        </>
      );
    case "trackers":
      return <Trackers />;
    case "downloads":
      return (
        <Downloads>
          {(client, list) => (
            <Subpage page={page} title="Downloads" head={<ClientPill client={client} />}>
              {list}
            </Subpage>
          )}
        </Downloads>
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
      return <Subpage page={page} title="Connections" head={<CompareTest />} />;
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
