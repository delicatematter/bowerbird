import { useEffect, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { call, type OperationError } from "../api";
import { PageHead } from "../page-head";
import { ErrorBox, ErrorWords, fieldOf, Loading, type Loaded, PathName, toOperationError, useAction, useChoices, useLoad, useMediaPaths, withCode } from "../common";
import { restarted, type LiveMessage } from "../live";
import { ADDRESS_PLACEHOLDER, KEY_PLACEHOLDER, startInShadow, type Given, type Source } from "../compare-connection";
import { DraftProvider, FieldError, HelpMark, SecretNamesUnder, useDraft } from "../fields";
import { Refusals } from "../form";
import { IMPORT_STEP_PATH, ONBOARDING_PATH, STEPS, stepAt, stepMark, type Step } from "../onboarding";
import { ProfileSelect } from "../profile-select";
import { Link, navigate, useLocation } from "../router";
import { say, sayDone } from "../notice";
import { SaveCancel } from "../save-cancel";
import { Switch } from "../switch";
import { TestButton } from "../test-button";
import { Named, useNames, useTrackerList } from "../tracker-names";
import type {
  ClientState,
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
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, SKIPPED_LABEL, STEP_MARK_WORDS, TEST_FAILED, WARNING_KIND_LABEL, countOf, everyError, trackerOn, trackerState } from "../words";
import { McpAddress, useTokens } from "./Account";
import { ConnectionField } from "./CompareConnections";
import { ClientHeadOf, useClientState } from "./Downloads";
import { EveryInput, loadSchedules } from "./Schedules";
import { MediaPathsStep } from "./MediaPathsStep";
import { RemoveItem, SettingValues, fieldAt, useSettings } from "./SettingsBlocks";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

const stepPath = (step: Step) => `${ONBOARDING_PATH}?step=${step}`;

const TOKENS_PATH = "/settings/account";

/** Where a step's setting is set later: its Skip's Notice links there. */
const SET_LATER: Partial<Record<Step, string>> = {
  tracker: "/settings/trackers",
  import: IMPORT_STEP_PATH,
  client: "/settings/downloads",
  scan: "/settings/schedules",
  agent: TOKENS_PATH,
};

/** A step's Skip; `left` is what stays as it is, as the step shows it. */
type SkipButton = (left?: string) => ReactNode;

export function Onboarding() {
  const { query } = useLocation();
  const at = stepAt(query);
  const step: Step = STEPS[at]?.step ?? "paths";
  const go = (next: Step) => navigate(stepPath(next));
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  const done = useStepsDone(state, client);
  const skipping = useAction();
  const following = STEPS[at + 1]?.step;
  const unfinished = state.status !== "ready" || state.value.unfinished;
  const [ending, setEnding] = useState(false);
  // Home only once `onboarding_get` reads it ended: home sends an unfinished onboarding straight back here.
  useEffect(() => {
    if (ending && !unfinished) navigate("/");
  }, [ending, unfinished]);
  // Skip goes on; the last step's ends onboarding, unless a saved Media path ended it already.
  const skipped = (left?: string) => {
    const said = () => say({ word: SKIPPED_LABEL, name: STEPS[at]?.title, to: SET_LATER[step], answer: left });
    if (following) {
      said();
      return go(following);
    }
    void skipping.run(
      async () => {
        if (unfinished) await call("onboarding_skip");
      },
      () => {
        said();
        setEnding(true);
      },
    );
  };
  const skip: SkipButton = (left) => (
    <button type="button" disabled={skipping.pending || ending} onClick={() => skipped(left)}>
      Skip
    </button>
  );
  const body = (
    <>
      {step === "client" ? (
        <ClientHeadOf title={STEPS[at]?.title} savesFirst shown={shown} />
      ) : (
        <PageHead title={STEPS[at]?.title} />
      )}
      <ol className="onboarding-steps" aria-label="Steps">
        {STEPS.map((each, index) => {
          const mark = stepMark(index, at, done[each.step]);
          // A set client that does not answer reads its state word, not Skipped (#2497).
          const clientWord = each.step === "client" && index !== at && client && client !== "ready" && client !== "off" ? client : undefined;
          const word = clientWord ? CLIENT_STATE_WORDS[clientWord] : mark && STEP_MARK_WORDS[mark];
          return (
            <li key={each.step} aria-current={index === at ? "step" : undefined} data-mark={clientWord ?? mark}>
              <Link to={stepPath(each.step)}>{each.title}</Link>
              {word && <span className="step-mark"> {word}</span>}
            </li>
          );
        })}
      </ol>
      {step === "paths" && <MediaPathsStep onNext={() => go("tracker")} />}
      {step === "tracker" && <TrackerStep onNext={() => go("import")} skip={skip} />}
      {step === "import" && <ImportStep onNext={() => go("client")} skip={skip} />}
      {step === "client" && <ClientFields onNext={() => go("scan")} skip={skip()} />}
      {step === "scan" && <FirstScan onNext={() => go("agent")} skip={skip} />}
      {step === "agent" && <AgentStep pathless={state.status === "ready" && state.value.media_paths === 0} skip={skip} />}
      {skipping.error && <ErrorBox error={skipping.error} />}
    </>
  );
  return (
    <section className="onboarding">
      {step === "client" ? (
        // One Draft for the fields and the head's Test.
        <DraftProvider onSaved={() => go("scan")}>{body}</DraftProvider>
      ) : (
        body
      )}
    </section>
  );
}

/** Each step's setting, read from the operation that serves it. */
function useStepsDone(state: Loaded<OnboardingGetOutput>, client: ClientState | undefined): Record<Step, boolean> {
  const imported = useLoad("import_get", loadImport, importChanged);
  const schedules = useLoad("schedule_list", loadSchedules, false);
  const tokens = useTokens();
  const onboarding = state.status === "ready" ? state.value : undefined;
  const scan = schedules.status === "ready" ? schedules.value.schedules.find((s) => s.name === "library_scan") : undefined;
  return {
    paths: (onboarding?.media_paths ?? 0) > 0,
    tracker: (onboarding?.trackers ?? 0) > 0,
    import: imported.status === "ready" && imported.value.finished_at !== null && imported.value.error === null,
    client: client === "ready",
    // A run on time does not count: a new instance runs one at its first start, before any Media path exists.
    scan: scan !== undefined && scan.runs.some((run) => run.by !== null),
    agent: tokens.status === "ready" && tokens.value.tokens.length > 0,
  };
}

/** Each Tracker saved, with its state, then Settings > Trackers' Site form to add one more. */
function TrackerStep({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  // A fresh, empty form after each Tracker added, and on Cancel.
  const [round, setRound] = useState(0);
  const thenNext = useRef(false);
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const names = useNames();
  return (
    <>
      {saved.length > 0 && (
        <table className="list tracker-rows">
          <tbody>
            {saved.map((file) => {
              const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
              const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
              const on = switchedOn(file.item);
              const name = names.tracker(file.id);
              return (
                <tr key={file.id}>
                  <td className="row-name">
                    <Named id={file.id} name={name} />
                  </td>
                  <td>
                    <StateWord listed={tracker} feed={feed} on={on} />
                  </td>
                  <td className="row-actions">
                    <TrackerTest id={file.id} name={name} disabled={!trackerOn(trackerState(tracker, feed, on))} />{" "}
                    <RemoveItem kind="tracker" id={file.id} name={name} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      {/* Next goes on from `onSaved`: before it, the leave guard still holds the unsaved form. */}
      <DraftProvider key={round} onSaved={() => (thenNext.current ? onNext() : setRound(round + 1))}>
        <TrackerAdd nameOf={names.tracker} onCancel={() => setRound(round + 1)} onNext={onNext} thenNext={thenNext} skip={skip(countOf(saved.length, "Tracker"))} />
      </DraftProvider>
    </>
  );
}

/** Next adds the Tracker filled in, as Add does, then goes on. */
function TrackerAdd(props: { nameOf: (id: string) => string; onCancel: () => void; onNext: () => void; thenNext: RefObject<boolean>; skip: ReactNode }) {
  const { nameOf, onCancel, onNext, thenNext, skip } = props;
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const ready = picked !== undefined && draft.changes > 0 && !draft.saving;
  const add = () => sayDone("Add", draft.save().then((worked) => worked && { name: picked && nameOf(picked) }));
  const next = () => {
    if (draft.changes === 0) return onNext();
    thenNext.current = true;
    void add().then((added) => {
      if (!added) thenNext.current = false;
    });
  };
  return (
    <>
      <form
        className="sign-in-form tracker-step"
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) void add();
        }}
      >
        <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
          <NewSite picked={picked} onPick={setPicked} />
        </SecretNamesUnder>
        {picked !== undefined && (
          <SaveCancel submit="Add" disabled={!ready} onCancel={onCancel}>
            <Refusals />
          </SaveCancel>
        )}
      </form>
      <p className="actions">
        <button type="button" className="primary" disabled={draft.saving} onClick={next}>
          Next
        </button>
        {skip}
      </p>
    </>
  );
}

/** Settings > Downloads' address and sign-in fields; the head's Test is that page's too. Next is the only Save. */
function ClientFields({ onNext, skip }: { onNext: () => void; skip: ReactNode }) {
  const draft = useDraft();
  const next = (event: FormEvent) => {
    event.preventDefault();
    if (draft.changes === 0) return onNext();
    void sayDone("Save", draft.save().then((worked) => worked && { name: DOWNLOAD_CLIENT_NAME }));
  };
  return (
    <form noValidate onSubmit={next}>
      <SettingValues page="downloads" only={["qbittorrent.url", "qbittorrent.login"]} />
      <Refusals />
      <p className="actions">
        <button type="submit" className="primary" disabled={draft.saving}>
          Next
        </button>
        {skip}
      </p>
    </form>
  );
}

function FirstScan({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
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
      onNext,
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
          {wrong && <FieldError>{wrong}</FieldError>}
        </span>
      </label>
      {save.error && <ErrorBox error={save.error} />}
      <p className="actions">
        <button type="submit" className="primary" disabled={save.pending}>
          Next
        </button>
        {skip()}
      </p>
    </form>
  );
}

/** Done with no Media path is refused: home would send the person back to step 1 (BEHAVIORS 8.12). */
function AgentStep({ pathless, skip }: { pathless: boolean; skip: SkipButton }) {
  const tokens = useTokens();
  const [refused, setRefused] = useState(false);
  const count = tokens.status === "ready" ? tokens.value.tokens.length : undefined;
  return (
    <>
      {tokens.status === "loading" && <Loading />}
      {tokens.status === "failed" && <ErrorBox error={tokens.error} />}
      {tokens.status === "ready" && (
        <dl className="fields">
          <McpAddress address={tokens.value.mcp_url} />
          <dt>Tokens</dt>
          <dd>
            <Link to={TOKENS_PATH}>{count === 0 ? "None" : count}</Link>
          </dd>
        </dl>
      )}
      {refused && pathless && (
        <div className="error-box" role="alert">
          <p className="error-message">
            <Link to={stepPath("paths")}>{WARNING_KIND_LABEL.no_media_path}</Link>
          </p>
        </div>
      )}
      <p className="actions">
        <button type="button" className="primary" onClick={() => (pathless ? setRefused(true) : navigate("/"))}>
          Done
        </button>
        {skip(count === undefined ? undefined : countOf(count, "Token"))}
      </p>
    </>
  );
}

const SOURCES: { source: Source; name: string; titles: string; placeholder: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films", placeholder: ADDRESS_PLACEHOLDER.radarr },
  { source: "sonarr", name: "Sonarr", titles: "Shows", placeholder: ADDRESS_PLACEHOLDER.sonarr },
];

const loadImport = () => call<ImportGetOutput>("import_get");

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
  ended: "Skipped, ended",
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
function ImportStep({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
  const choices = useChoices();
  const run = useLoad("import_get", loadImport, importChanged);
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
  const settings = useSettings();
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const mode = fieldAt(fields, "serve.mode");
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
  const errorAt = (key: string) => (shown && field?.[0] === key ? <ErrorWords error={{ ...shown, message: field[1] }} /> : undefined);
  const beside = (key: string) => {
    const error = errorAt(key);
    return error && <FieldError>{error}</FieldError>;
  };
  const besideAny = field !== undefined && SOURCES.some(({ source }) => field[0].startsWith(`${source}_`));
  const check = () => {
    setBusy("check");
    setError(undefined);
    return call<ImportCheckOutput>("import_check", input())
      .then(
        (answer) => {
          setFound(answer);
          return countOf((answer.radarr?.titles ?? 0) + (answer.sonarr?.titles ?? 0), "Title");
        },
        (e: unknown) => {
          const refused = toOperationError(e);
          setError(refused);
          // A refused input shows at its field.
          return refused.kind === "invalid_input" && fieldOf(refused) ? undefined : TEST_FAILED;
        },
      )
      .finally(() => setBusy(undefined));
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy("import");
    setError(undefined);
    call<ImportGetOutput>("import_run", input())
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(undefined));
  };
  const checked = SOURCES.filter(({ source }) => given[source].url.trim()).map(({ name }) => name);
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
          <ConnectionField fields={fields} setting={`compare.${source}.url`} leaf="url" error={errorAt(`${source}_url`)}>
            <input
              type="text"
              inputMode="url"
              aria-label={`${name} url`}
              spellCheck={false}
              placeholder={placeholder}
              value={given[source].url}
              onChange={(e) => edit(source, "url", e.target.value)}
            />
          </ConnectionField>
          <ConnectionField fields={fields} setting={`compare.${source}.api_key`} leaf="api_key" error={errorAt(`${source}_api_key`)}>
            <input
              type="password"
              autoComplete="new-password"
              aria-label={`${name} api_key`}
              spellCheck={false}
              placeholder={KEY_PLACEHOLDER}
              value={given[source].api_key}
              onChange={(e) => edit(source, "api_key", e.target.value)}
            />
          </ConnectionField>
          {found?.[source] && <Facts rows={foundRows(titles, found[source])} />}
          {found?.[source] && found[source].root_folders.length > 0 && (
            <table className="list" aria-label="Root folders">
              <tbody>
                {found[source].root_folders.map((folder) => (
                  <tr key={folder.path}>
                    <td>
                      <PathName path={folder.path} />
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
            <table className="list" aria-label="Quality Profiles">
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
          Profile <Help text="For Titles whose own Profile has no match" about="Profile" />
        </span>
        <ProfileSelect value={profileId} onChange={setProfile} />
        {beside("profile_id")}
      </label>
      {shown && !besideAny && field?.[0] !== "profile_id" && <ErrorBox error={shown} />}
      <label className="check">
        <Switch on={shadow} label="Start in Shadow" busy={save.pending} onChange={setShadow} /> Start in Shadow{" "}
        {mode && <HelpMark field={mode} name="Start in Shadow" />}
      </label>
      {refused.length > 0 && (
        <div className="error-box" role="alert">
          {refused.map((e) => (
            <p key={e.field + e.message} className="error-message">
              <code>{e.field}</code> {withCode(e.message)}
            </p>
          ))}
        </div>
      )}
      {save.error && <ErrorBox error={save.error} />}
      <p className="actions">
        <TestButton verb="Check" name={checked.join(" and ")} disabled={busy === "import" || state.running || save.pending} ask={check} />{" "}
        <button type="submit" className="primary" disabled={busy !== undefined || state.running || save.pending}>
          Import
        </button>{" "}
        {ran || shadow ? (
          <button type="button" disabled={state.running || save.pending} onClick={next}>
            Next
          </button>
        ) : (
          skip()
        )}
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
