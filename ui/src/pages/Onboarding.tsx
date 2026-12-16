import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, ErrorWords, Loading, toOperationError, useAction, useChoices, useLibraryConfig, useLoad, useMediaPaths } from "../common";
import { restarted, type LiveMessage } from "../live";
import { ADDRESS_PLACEHOLDER, startInShadow, type Given, type Source } from "../compare-connection";
import { MediaPathForm, PlacementRules, type NewMediaPath } from "../media-path-form";
import { put } from "../placement-rules";
import { ONBOARDING_PATH, STEPS, stepAt, type Step } from "../onboarding";
import { ProfileSelect } from "../profile-select";
import { navigate, useLocation } from "../router";
import { Switch } from "../switch";
import type {
  ImportCheckOutput,
  ImportCounts,
  ImportGetOutput,
  OnboardingGetOutput,
  SaveFieldError,
  SettingsSaveOutput,
  SkipReason,
  SourceFound,
} from "../types";
import { Help } from "../help";
import { everyError } from "../words";
import { EveryInput, loadSchedules } from "./Schedules";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

export function Onboarding() {
  const { query } = useLocation();
  const at = stepAt(query);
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
  const added = media_paths.value.media_paths;
  const found = library.value.kinds[0];
  const file = found?.items.find((entry) => entry.id === LIBRARY.id);
  const item = (file?.item ?? {}) as Record<string, unknown>;
  const paths = Array.isArray(item.media_paths) ? (item.media_paths as { id?: string }[]) : [];
  const add = (mediaPath: NewMediaPath) => {
    // `put` replaces a same-id entry; MediaPathForm's `taken` check refuses a taken id before `onAdd`.
    const saved = { ...item, media_paths: put(paths, mediaPath) };
    setRefused([]);
    run(
      () => call<SettingsSaveOutput>("settings_save", { config: [{ ...LIBRARY, item: saved }] }),
      (answer) => {
        setRefused(answer.errors);
        if (answer.errors.length === 0) setRound(round + 1);
      },
    );
  };
  return (
    <>
      {added.length > 0 && (
        <table className="list">
          <tbody>
            {added.map((media_path) => (
              <tr key={media_path.media_path_id}>
                <td className="row-name">{media_path.media_path_id}</td>
                <td>
                  <code className="media-path-path">{media_path.path}</code>
                </td>
                <td>
                  <PlacementRules rules={media_path.placement} />
                </td>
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
          taken={paths.flatMap((p) => (p.id ? [p.id] : []))}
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

function FirstScan() {
  const loaded = useLoad("schedule_list", loadSchedules, false);
  const [now, setNow] = useState(true);
  const [typed, setTyped] = useState<string | null>(null);
  const [wrong, setWrong] = useState<string>();
  const save = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  const when = (typed ?? scan.when).trim();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const error = everyError(when);
    setWrong(error);
    if (error) return;
    save.run(
      async () => {
        await call("schedule_set", { schedule_id: scan.id, on: true, when });
        // Not awaited: the scan can outlast the page, and the Library fills as it goes.
        if (now) void call("schedule_run", { schedule_id: scan.id });
      },
      () => navigate("/"),
    );
  };
  return (
    <form className="sign-in-form" onSubmit={submit}>
      <label className="check">
        <Switch on={now} label="Now" onChange={setNow} /> Now
      </label>
      <label>
        Every
        <span className="when-editor">
          <EveryInput
            every={typed ?? scan.when}
            invalid={wrong !== undefined}
            onEvery={(next) => {
              setTyped(next);
              setWrong(undefined);
            }}
          />
          {wrong && <span className="field-error">{wrong}</span>}
        </span>
      </label>
      {save.error && <ErrorBox error={save.error} />}
      <button type="submit" className="primary" disabled={save.pending}>
        Done
      </button>
    </form>
  );
}

const SOURCES: { source: Source; name: string; titles: string; placeholder: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films", placeholder: ADDRESS_PLACEHOLDER.radarr },
  { source: "sonarr", name: "Sonarr", titles: "Shows", placeholder: ADDRESS_PLACEHOLDER.sonarr },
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
    ["Not mounted", found.absent],
  ];
}

const SKIP_LABEL: Record<SkipReason, string> = {
  no_ids: "Skipped, no ids",
  removed: "Skipped, removed here",
  files_elsewhere: "Skipped, files elsewhere",
  unmonitored: "Skipped, unmonitored",
  nothing_wanted: "Skipped, nothing wanted",
  never_upgrade: "Skipped, never upgrade here",
};

function resultRows(counts: ImportCounts): [string, number][] {
  const skipped = Object.entries(counts.skipped_by) as [SkipReason, number][];
  const rows: [string, number][] = [
    ["Titles added", counts.titles_added],
    ["Wants added", counts.wants_added],
    ["Never upgrade", counts.never_upgrade],
    ["Files adopted", counts.files_adopted],
    ["Files known", counts.files_known],
    ["Files moved", counts.files_moved],
    ["Outside every Media path", counts.files_outside],
    ["Not on disk", counts.files_not_found],
    ["Not mounted", counts.files_absent],
    ["Tags added", counts.tags_added],
    ...skipped.map(([reason, n]): [string, number] => [SKIP_LABEL[reason], n]),
  ];
  return rows.filter(([label, value]) => value > 0 || label === "Files adopted" || label === "Wants added");
}

/** Radarr and Sonarr, either or both: Check counts what they hold, Import brings it in. The key is sent with each call and kept only by Start in Shadow. */
function ImportStep({ onNext }: { onNext: () => void }) {
  const choices = useChoices();
  const run = useLoad("import_get", () => call<ImportGetOutput>("import_get"), importChanged);
  const media_paths = useMediaPaths();
  const [mapped, setMapped] = useState<Record<Source, Record<string, string>>>({ radarr: {}, sonarr: {} });
  const [given, setGiven] = useState<Given>({
    radarr: { url: "", api_key: "" },
    sonarr: { url: "", api_key: "" },
  });
  const [profile, setProfile] = useState<string>();
  const [found, setFound] = useState<ImportCheckOutput>();
  const [busy, setBusy] = useState<"check" | "import">();
  const [error, setError] = useState<OperationError>();
  const [shadow, setShadow] = useState(false);
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  if (choices.status === "loading" || run.status === "loading" || media_paths.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const state = run.value;
  const mediaPathIds = media_paths.value.media_paths.map((media_path) => media_path.media_path_id);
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
  const shown = error ?? state.error ?? undefined;
  const field = fieldOf(shown);
  const beside = (key: string) =>
    shown && field?.[0] === key ? (
      <span className="field-error">
        <ErrorWords error={{ ...shown, message: field[1] }} />
      </span>
    ) : null;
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
  const next = () => {
    const saving = startInShadow(shadow, given);
    if (!saving) return onNext();
    setRefused([]);
    save.run(
      async () => {
        const saved = await call<SettingsSaveOutput>("settings_save", saving);
        setRefused(saved.errors);
        if (saved.errors.length > 0) return false;
        if (saved.restarting) await restarted(saved.restart_in ?? 0);
        return true;
      },
      (done) => done && onNext(),
    );
  };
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
          {found?.[source] && found[source].profiles.length > 0 && (
            <table className="list" aria-label="Quality profiles">
              <tbody>
                {found[source].profiles.map((mapped) => (
                  <tr key={mapped.name}>
                    <td>{mapped.name}</td>
                    <td className="count">{mapped.titles}</td>
                    <td>{mapped.profile_id ?? profileId}</td>
                    <td>{mapped.unlike}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </fieldset>
      ))}
      <label>
        <span>
          Profile <Help text="For titles whose own profile has no match" about="Profile" />
        </span>
        <ProfileSelect value={profileId} onChange={setProfile} />
        {beside("profile_id")}
      </label>
      {shown && !besideAny && field?.[0] !== "profile_id" && <ErrorBox error={shown} />}
      <label className="check">
        <Switch on={shadow} label="Start in Shadow" disabled={save.pending} onChange={setShadow} /> Start in Shadow
      </label>
      {refused.length > 0 && (
        <div className="error-box" role="alert">
          {refused.map((e) => (
            <p key={e.field + e.message} className="error-message">
              <code>{e.field}</code> {e.message}
            </p>
          ))}
        </div>
      )}
      {save.error && <ErrorBox error={save.error} />}
      <p className="actions">
        <button type="button" disabled={busy !== undefined || state.running || save.pending} onClick={() => act("check")}>
          Check
        </button>{" "}
        <button type="submit" className="primary" disabled={busy !== undefined || state.running || save.pending}>
          Import
        </button>{" "}
        <button type="button" disabled={state.running || save.pending} onClick={next}>
          {ran || shadow ? "Next" : "Skip"}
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
