import { call } from "../api";
import { useLoad } from "../common";
import { Link } from "../router";
import type { WarningListOutput } from "../types";
import { useOnDiskWaiting } from "./OnDisk";
import { warningsChanged } from "./Warnings";

type Entry = { path: string; label: string; words: string };

/** Everything but the four top-level pages, grouped. */
export const SETTINGS: { group: string; entries: Entry[] }[] = [
  {
    group: "Library",
    entries: [
      { path: "/settings/disk", label: "On disk", words: "The Library's folders: scans, and files to say what they are." },
      { path: "/settings/warnings", label: "Warnings", words: "Everything waiting for a person to decide, dismissed ones too." },
    ],
  },
  {
    group: "Searching and fetching",
    entries: [
      { path: "/settings/profiles", label: "Profiles", words: "The qualities a Want can ask for." },
      {
        path: "/settings/config",
        label: "Config",
        words: "Library roots, Indexers, Sinks and the settings Bowerbird runs with.",
      },
    ],
  },
  {
    group: "You",
    entries: [{ path: "/settings/account", label: "Account", words: "Your display name, and Tokens for agents." }],
  },
];

/** Old top-level addresses and where they live now. */
export const MOVED: Record<string, string> = {
  "/disk": "/settings/disk",
  "/warnings": "/settings/warnings",
  "/profiles": "/settings/profiles",
  "/config": "/settings/config",
  "/account": "/settings/account",
};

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

function Count({ path }: { path: string }) {
  const disk = useOnDiskWaiting();
  const warnings = useOpenWarnings();
  if (path === "/settings/disk") {
    const waiting = disk.files + disk.picks + disk.notFound;
    return waiting > 0 ? <span className="nav-count">{waiting} to say what they are</span> : null;
  }
  if (path === "/settings/warnings" && warnings.open > 0) {
    return (
      <span className="nav-count">
        {warnings.open} open{warnings.dismissed > 0 && `, ${warnings.dismissed} dismissed`}
      </span>
    );
  }
  return null;
}

/** The list at `/settings`, and the row of links above each page under it. */
export function Settings() {
  return (
    <section>
      <div className="page-head">
        <h1>Settings</h1>
      </div>
      {SETTINGS.map(({ group, entries }) => (
        <div key={group} className="settings-group">
          <h2 className="section-title">{group}</h2>
          <ul className="settings-entries">
            {entries.map((entry) => (
              <li key={entry.path}>
                <Link to={entry.path} className="panel settings-entry">
                  <span className="card-name">
                    {entry.label} <Count path={entry.path} />
                  </span>
                  <span className="muted">{entry.words}</span>
                </Link>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </section>
  );
}

export function SettingsNav({ path }: { path: string }) {
  return (
    <nav className="settings-nav" aria-label="Settings">
      <Link to="/settings">Settings</Link>
      <span className="muted">›</span>
      {SETTINGS.flatMap(({ entries }) => entries).map((entry) => (
        <Link
          key={entry.path}
          to={entry.path}
          className={path === entry.path || path.startsWith(`${entry.path}/`) ? "on" : undefined}
        >
          {entry.label}
        </Link>
      ))}
    </nav>
  );
}
