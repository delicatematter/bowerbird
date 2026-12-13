import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useAction, useChoices, useLoad, useMediaPaths } from "../common";
import type { LiveMessage } from "../live";
import { ProfileSelect } from "../profile-select";
import { navigate, useLocation } from "../router";
import type {
  FilesystemPreset,
  ImportCheckOutput,
  ImportCounts,
  ImportGetOutput,
  OnboardingGetOutput,
  SourceFound,
  TimeUnit,
  When,
} from "../types";
import { EveryInputs, loadSchedules } from "./Schedules";

/** Media paths, an import from Radarr and Sonarr, then the first scan; `onboarding_get` sends a person here until a Media path exists or they skip. */
export const ONBOARDING_PATH = "/start";

/** The import step, reopened from Settings > Library. */
export const IMPORT_STEP_PATH = `${ONBOARDING_PATH}?step=import`;

const STEPS = [
  { step: "paths", title: "Media paths" },
  { step: "import", title: "Import" },
  { step: "scan", title: "First scan" },
] as const;
type Step = (typeof STEPS)[number]["step"];

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

export function Onboarding() {
  const { query } = useLocation();
  const at = Math.max(
    0,
    STEPS.findIndex((s) => s.step === query.get("step")),
  );
  const step: Step = STEPS[at]?.step ?? "paths";
  const go = (next: Step) => navigate(`${ONBOARDING_PATH}?step=${next}`);
  const skip = useAction();
  return (
    <section className="onboarding">
      <div className="page-head">
        <h1>{STEPS[at]?.title}</h1>
        <span className="count">
          {at + 1} of {STEPS.length}
        </span>
      </div>
      {step === "paths" && <Paths onNext={() => go("import")} />}
      {step === "import" && <ImportStep onNext={() => go("scan")} />}
      {step === "scan" && <FirstScan />}
      {step !== "import" && (
        <p>
          <button type="button" className="link" disabled={skip.pending} onClick={() => skip.run(() => call("onboarding_skip"), () => navigate("/"))}>
            Skip
          </button>
        </p>
      )}
      {skip.error && <ErrorBox error={skip.error} />}
    </section>
  );
}

const FILESYSTEMS: FilesystemPreset[] = ["zfs", "btrfs", "xfs", "plain"];

/** `media_path_add` and the import's errors lead with their field: `path: no folder at …`, `sonarr_api_key: …`. */
function fieldOf(error: OperationError | undefined): [string, string] | undefined {
  const match = error && /^([a-z_.]+): (.*)$/s.exec(error.message);
  return match?.[1] && match[2] ? [match[1], match[2]] : undefined;
}

const nameOf = (path: string) =>
  (path.split("/").filter(Boolean).pop() ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");

/** Any Tag will do; these are the two every Title carries one of. */
function HoldsTags() {
  return (
    <datalist id="holds-tags">
      <option value="film" />
      <option value="show" />
    </datalist>
  );
}

function Paths({ onNext }: { onNext: () => void }) {
  const media_paths = useMediaPaths();
  const [path, setPath] = useState("");
  const [name, setName] = useState<string>();
  const [filesystem, setFilesystem] = useState("");
  const [holds, setHolds] = useState("");
  const [isDefault, setDefault] = useState(false);
  const { pending: busy, error, run } = useAction();
  if (media_paths.status === "loading") return <Loading />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const added = Object.entries(media_paths.value.media_paths);
  const mediaPathId = name ?? nameOf(path);
  const field = fieldOf(error);
  const under = (key: string) => field !== undefined && (field[0] === key || field[0].startsWith(`${key}.`));
  const beside = (key: string) => (under(key) ? <span className="field-error">{field?.[1]}</span> : null);
  const besideAny = ["path", "media_path_id", "holds", "storage"].some(under);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const storage = filesystem ? { filesystem } : undefined;
    run(
      () => call("media_path_add", { media_path_id: mediaPathId, path, holds: holds.trim() || undefined, storage, default: isDefault }),
      () => {
        setPath("");
        setName(undefined);
        setHolds("");
        setDefault(false);
      },
    );
  };
  return (
    <>
      {added.length > 0 && (
        <table className="list">
          <tbody>
            {added.map(([id, media_path]) => (
              <tr key={id}>
                <td>
                  <code>{id}</code>
                </td>
                <td>
                  <code>{media_path.path}</code>
                </td>
                <td>{media_path.holds ?? <span className="muted">—</span>}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <form className="sign-in-form" onSubmit={submit}>
        <label>
          Path
          <input required autoFocus placeholder="/srv/media" value={path} onChange={(e) => setPath(e.target.value)} />
          {beside("path")}
        </label>
        <label>
          Name
          <input required value={mediaPathId} onChange={(e) => setName(e.target.value)} />
          {beside("media_path_id")}
        </label>
        <label>
          Holds
          <input list="holds-tags" value={holds} onChange={(e) => setHolds(e.target.value)} />
          <HoldsTags />
          {beside("holds")}
        </label>
        <label>
          Storage
          <select value={filesystem} onChange={(e) => setFilesystem(e.target.value)}>
            <option value="">Probe</option>
            {FILESYSTEMS.map((fs) => (
              <option key={fs} value={fs}>
                {fs}
              </option>
            ))}
          </select>
          {beside("storage")}
        </label>
        {added.length > 0 && (
          <label className="check">
            <input type="checkbox" checked={isDefault} onChange={(e) => setDefault(e.target.checked)} /> Default
          </label>
        )}
        {error && !besideAny && <ErrorBox error={error} />}
        <button type="submit" disabled={busy}>
          Add
        </button>
      </form>
      <p>
        <button type="button" className="primary" disabled={added.length === 0} onClick={onNext}>
          Next
        </button>
      </p>
    </>
  );
}

type First = "now" | "later";

function FirstScan() {
  const loaded = useLoad("schedule_list", loadSchedules, false);
  const [first, setFirst] = useState<First>("now");
  const [typed, setTyped] = useState<string | null>(null);
  const [unit, setUnit] = useState<TimeUnit | null>(null);
  const save = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  const every = typed ?? String(scan.when.every);
  const when: When = { every: Number(every), unit: unit ?? scan.when.unit };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.run(
      async () => {
        await call("schedule_set", { schedule_id: scan.id, on: true, when });
        // Not awaited: the scan can outlast the page, and the Library fills as it goes.
        if (first === "now") void call("schedule_run", { schedule_id: scan.id });
      },
      () => navigate("/"),
    );
  };
  return (
    <form className="sign-in-form" onSubmit={submit}>
      <fieldset>
        <legend>First scan</legend>
        {(["now", "later"] as First[]).map((value) => (
          <label key={value} className="check">
            <input type="radio" name="first" checked={first === value} onChange={() => setFirst(value)} />{" "}
            {value === "now" ? "Now" : "Not yet"}
          </label>
        ))}
      </fieldset>
      <fieldset>
        <legend>Every</legend>
        <span className="when-editor">
          <EveryInputs every={every} unit={when.unit} onEvery={setTyped} onUnit={setUnit} />
        </span>
      </fieldset>
      {save.error && <ErrorBox error={save.error} />}
      <button type="submit" className="primary" disabled={save.pending}>
        Done
      </button>
    </form>
  );
}

type Source = "radarr" | "sonarr";
const SOURCES: { source: Source; name: string; titles: string; placeholder: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films", placeholder: "http://radarr:7878" },
  { source: "sonarr", name: "Sonarr", titles: "Shows", placeholder: "http://sonarr:8989" },
];

const importChanged = (change: LiveMessage) =>
  (change.kind === "nudge" && change.nudge.name === "import") ||
  (change.kind === "event" && change.event.name === "import_finished");

function Facts({ rows }: { rows: [string, number | string][] }) {
  return (
    <dl className="facts">
      {rows.map(([label, value]) => (
        <div className="fact-group" key={label}>
          <dt>{label}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function foundRows(titles: string, found: SourceFound): [string, number][] {
  return [
    [titles, found.titles],
    ["Files", found.files],
    ["Wanted", found.wanted],
    ["Outside every Media path", found.outside],
  ];
}

function resultRows(counts: ImportCounts): [string, number][] {
  const rows: [string, number][] = [
    ["Titles added", counts.titles_added],
    ["Wants added", counts.wants_added],
    ["Profiles set", counts.titles_set],
    ["Files adopted", counts.files_adopted],
    ["Files known", counts.files_known],
    ["Outside every Media path", counts.files_outside],
    ["Not on disk", counts.files_not_found],
    ["Tags added", counts.tags_added],
    ["Skipped", counts.skipped],
  ];
  return rows.filter(([label, value]) => value > 0 || label === "Files adopted" || label === "Wants added");
}

/** Radarr and Sonarr, either or both: Check counts what they hold, Import brings it in. The key is sent with each call and kept nowhere. */
function ImportStep({ onNext }: { onNext: () => void }) {
  const choices = useChoices();
  const run = useLoad("import_get", () => call<ImportGetOutput>("import_get"), importChanged);
  const media_paths = useMediaPaths();
  const [mapped, setMapped] = useState<Record<Source, Record<string, string>>>({ radarr: {}, sonarr: {} });
  const [given, setGiven] = useState<Record<Source, { url: string; api_key: string }>>({
    radarr: { url: "", api_key: "" },
    sonarr: { url: "", api_key: "" },
  });
  const [profile, setProfile] = useState<string>();
  const [found, setFound] = useState<ImportCheckOutput>();
  const [busy, setBusy] = useState<"check" | "import">();
  const [error, setError] = useState<OperationError>();
  if (choices.status === "loading" || run.status === "loading" || media_paths.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const state = run.value;
  const mediaPathIds = Object.entries(media_paths.value.media_paths).filter(([, r]) => r.holds).map(([id]) => id);
  const profileId = profile ?? choices.value.new_want_profile_id;
  const input = () => {
    const access = (source: Source) =>
      given[source].url.trim()
        ? {
            [`${source}_url`]: given[source].url,
            [`${source}_api_key`]: given[source].api_key,
            [`${source}_root_folders`]: mapped[source],
          }
        : {};
    return { ...access("radarr"), ...access("sonarr"), profile_id: profileId };
  };
  const map = (source: Source, folder: string, mediaPathId: string) => {
    const next = { ...mapped[source] };
    if (mediaPathId) next[folder] = mediaPathId;
    else delete next[folder];
    setMapped({ ...mapped, [source]: next });
  };
  // A run that stopped short says why, led by its field, as a call's error does.
  const shown = error ?? (state.error ? ({ kind: "unavailable", message: state.error } as OperationError) : undefined);
  const field = fieldOf(shown);
  const beside = (key: string) => (field?.[0] === key ? <span className="field-error">{field[1]}</span> : null);
  const besideAny = field !== undefined && SOURCES.some(({ source }) => field[0].startsWith(`${source}_`));
  const act = (what: "check" | "import") => {
    setBusy(what);
    setError(undefined);
    const work =
      what === "check"
        ? call<ImportCheckOutput>("import_check", input()).then(setFound)
        : call<ImportGetOutput>("import_run", input()).then(() => undefined);
    work.catch((e: unknown) => setError(toOperationError(e))).finally(() => setBusy(undefined));
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    act("import");
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    setGiven({ ...given, [source]: { ...given[source], [key]: value } });
    setFound(undefined);
  };
  const ran = state.finished_at !== null || state.running;
  return (
    <form className="sign-in-form import-step" onSubmit={submit}>
      {SOURCES.map(({ source, name, titles, placeholder }) => (
        <fieldset key={source}>
          <legend>{name}</legend>
          <label>
            Address
            <input
              type="url"
              placeholder={placeholder}
              value={given[source].url}
              onChange={(e) => edit(source, "url", e.target.value)}
            />
            {beside(`${source}_url`)}
          </label>
          <label>
            API key
            <input
              type="password"
              autoComplete="off"
              value={given[source].api_key}
              onChange={(e) => edit(source, "api_key", e.target.value)}
            />
            {beside(`${source}_api_key`)}
          </label>
          {found?.[source] && <Facts rows={foundRows(titles, found[source])} />}
          {found?.[source] && found[source].root_folders.length > 0 && (
            <table className="list" aria-label="Root folders">
              <tbody>
                {found[source].root_folders.map((folder) => (
                  <tr key={folder.path}>
                    <td>
                      <code>{folder.path}</code>
                    </td>
                    <td className="count">{folder.titles}</td>
                    <td>
                      <select
                        aria-label={`Media path for ${folder.path}`}
                        value={mapped[source][folder.path] ?? folder.media_path_id ?? ""}
                        onChange={(e) => map(source, folder.path, e.target.value)}
                      >
                        {folder.media_path_id === null && <option value="">None</option>}
                        {mediaPathIds.map((id) => (
                          <option key={id} value={id}>
                            {id}
                          </option>
                        ))}
                      </select>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </fieldset>
      ))}
      <label>
        Profile
        <ProfileSelect value={profileId} onChange={setProfile} />
        {beside("profile_id")}
      </label>
      {shown && !besideAny && field?.[0] !== "profile_id" && <ErrorBox error={shown} />}
      <p className="actions">
        <button type="button" disabled={busy !== undefined || state.running} onClick={() => act("check")}>
          Check
        </button>{" "}
        <button type="submit" className="primary" disabled={busy !== undefined || state.running}>
          Import
        </button>{" "}
        <button type="button" disabled={state.running} onClick={onNext}>
          {ran ? "Next" : "Skip"}
        </button>
      </p>
      {ran && (
        <section className="import-run" aria-label="Import">
          <h2>
            {state.running ? "Importing" : state.error ? "Stopped" : "Imported"}{" "}
            <span className="count">
              {state.counts.done} of {state.counts.films + state.counts.shows}
            </span>
          </h2>
          <Facts rows={resultRows(state.counts)} />
          {state.outside.length > 0 && (
            <details>
              <summary>Outside every Media path</summary>
              <ul className="paths">
                {state.outside.map((path) => (
                  <li key={path}>
                    <code>{path}</code>
                  </li>
                ))}
              </ul>
            </details>
          )}
        </section>
      )}
    </form>
  );
}
