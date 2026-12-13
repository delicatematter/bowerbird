import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useAction, useChoices, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import type { LiveMessage } from "../live";
import { MediaPathForm, type NewMediaPath } from "../media-path-form";
import { ProfileSelect } from "../profile-select";
import { navigate, useLocation } from "../router";
import type {
  ImportCheckOutput,
  ImportCounts,
  ImportGetOutput,
  OnboardingGetOutput,
  SaveFieldError,
  SettingsSaveOutput,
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

/** The import's errors lead with their field: `sonarr_api_key: …`. */
function fieldOf(error: OperationError | undefined): [string, string] | undefined {
  const match = error && /^([a-z_.]+): (.*)$/s.exec(error.message);
  return match?.[1] && match[2] ? [match[1], match[2]] : undefined;
}

const LIBRARY = { kind: "library", id: "library" };

/** A holds clash between two Media paths is named on whichever comes later by name; here it is about the new one. */
function aboutTheNewOne(error: SaveFieldError, mediaPathId: string): SaveFieldError {
  const other = /^media_paths\.([^.]+)\.holds$/.exec(error.field)?.[1];
  if (!other || other === mediaPathId || error.message !== `taken by ${mediaPathId}`) return error;
  return { ...error, field: `media_paths.${mediaPathId}.holds`, message: `taken by ${other}` };
}

function Paths({ onNext }: { onNext: () => void }) {
  const media_paths = useMediaPaths();
  const library = useLibraryConfig();
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  // A fresh, empty form after each Media path added.
  const [round, setRound] = useState(0);
  const { pending: busy, error, run } = useAction();
  const failed = [media_paths, library].find((load) => load.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (media_paths.status !== "ready" || library.status !== "ready") return <Loading />;
  const added = Object.entries(media_paths.value.media_paths);
  const found = library.value.kinds[0];
  const file = found?.items.find((entry) => entry.id === LIBRARY.id);
  const item = (file?.item ?? {}) as Record<string, unknown>;
  const paths = (item.media_paths as Record<string, { holds?: string }> | undefined) ?? {};
  const add = (mediaPathId: string, mediaPath: NewMediaPath, isDefault: boolean) => {
    const next = { ...paths, [mediaPathId]: mediaPath };
    const first = Object.keys(next).length === 1 || item.default_media_path === undefined;
    const saved = { ...item, media_paths: next, default_media_path: first || isDefault ? mediaPathId : item.default_media_path };
    setRefused([]);
    run(
      () => call<SettingsSaveOutput>("settings_save", { config: [{ ...LIBRARY, item: saved }] }),
      (answer) => {
        setRefused(answer.errors.map((e) => aboutTheNewOne(e, mediaPathId)));
        if (answer.errors.length === 0) setRound(round + 1);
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
      {file && file.item === null ? (
        // Saving would replace the file and lose what it holds.
        <div className="error-box" role="alert">
          <p className="error-message">
            <code>
              {found?.folder}/{file.id}.yaml
            </code>{" "}
            does not load
          </p>
          {file.errors.map((e) => (
            <p key={e.field + e.message} className="error-message">
              {e.field && <code>{e.field}</code>} {e.message}
            </p>
          ))}
        </div>
      ) : (
        <MediaPathForm
          key={round}
          className="sign-in-form"
          taken={Object.keys(paths)}
          held={Object.values(paths).flatMap((p) => (p.holds ? [p.holds] : []))}
          tags={media_paths.value.tags}
          offerDefault={added.length > 0}
          refused={refused}
          disabled={busy}
          autoFocus
          onAdd={add}
        >
          {error && <ErrorBox error={error} />}
        </MediaPathForm>
      )}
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
