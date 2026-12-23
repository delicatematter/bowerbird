import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { PageHead } from "../page-head";
import { ErrorBox, ErrorWords, fieldOf, Loading, type Loaded, PathName, toOperationError, useAction, useChoices, useLoad, useMediaPaths, withCode } from "../common";
import { restarted, type LiveMessage } from "../live";
import { SecretBox } from "../secret-box";
import { ADDRESS_PLACEHOLDER, START_IN_SHADOW, connectionsSave, type Given, type Source } from "../compare-connection";
import { DraftProvider, FieldError, HelpMark, judged, SecretNamesUnder, useDraft } from "../fields";
import { FormHold, SubmitButton, useHeld, useRefusal } from "../form-hold";
import { Refusals } from "../form";
import { IMPORT_STEP_PATH, ONBOARDING_PATH, STEPS, awaitSaved, importDone, missingHere, stepAt, furthestStep, stepMark, type Step } from "../onboarding";
import { GoActive } from "../go-active";
import { enterStays } from "../modal";
import { inShadow } from "../nav";
import { ProfileSelect } from "../profile-select";
import { Link, navigate, useLocation } from "../router";
import { say, sayDone } from "../notice";
import { ScanHead } from "../scan";
import { atFields, saveSettings } from "../settings-save";
import { Checkbox } from "../checkbox";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { Named, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type {
  ClientState,
  ImportCheckOutput,
  ImportCounts,
  ImportGetOutput,
  Mode,
  OnboardingGetOutput,
  SaveFieldError,
  SettingsSaveInput,
  SkipReason,
  SourceFound,
  ScheduleName,
} from "../types";
import { Help, HintScope } from "../help";
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, SKIPPED_LABEL, STEP_MARK_WORDS, WARNING_KIND_LABEL, countOf, everyError, REQUIRED, trackerOn, trackerState } from "../words";
import { McpAddress, useTokens } from "./Account";
import { ConnectionField } from "./CompareConnections";
import { ClientHeadOf, useClientState } from "./Downloads";
import { EveryInput, loadSchedules } from "./Schedules";
import { MediaPathsStep } from "./MediaPathsStep";
import { ProfilesStep } from "./ProfilesStep";
import { RemoveItem, SettingValues, fieldAt, useSettings } from "./SettingsBlocks";
import { useKeyColumn } from "../key-column";
import { addressOf } from "../wants-filter";
import { TableRow } from "../table-row";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

const stepPath = (step: Step) => `${ONBOARDING_PATH}?step=${step}`;

const TOKENS_PATH = "/settings/account";

const PUBLIC_URL_PATH = "/settings/advanced?key=server.public_url";

const MISSING_WANTS = addressOf({ name: "", shown: "open", sort: "state", missing: true });
const NOT_MATCHED_WANTS = addressOf({ name: "", shown: "not_matched", sort: "state" });

const AGENTS_GUIDE = "https://github.com/DelicateMatter/bowerbird#agents";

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

export function Onboarding({ mode }: { mode?: Mode }) {
  const { query } = useLocation();
  const at = stepAt(query);
  const step: Step = STEPS[at]?.step ?? "paths";
  const furthest = furthestStep(at);
  const go = (next: Step) => navigate(stepPath(next));
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  const done = useStepsDone(state, client);
  const [finished, setFinished] = useState<ReadonlySet<Step>>(new Set());
  const saved = (next: Step) => {
    setFinished((now) => new Set(now).add(step));
    go(next);
  };
  // Once read as done it answers for itself: a Tracker removed later reads Skipped.
  const read = STEPS.filter(({ step: one }) => finished.has(one) && done[one]).map(({ step: one }) => one);
  if (read.length > 0) setFinished(new Set([...finished].filter((one) => !read.includes(one))));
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
        <ClientHeadOf title={STEPS[at]?.title} shown={shown} />
      ) : (
        <PageHead title={STEPS[at]?.title} />
      )}
      <ol className="onboarding-steps" aria-label="Steps">
        {STEPS.map((each, index) => {
          const mark = stepMark(index, at, furthest, awaitSaved(done, finished), state.status === "ready" && state.value.skipped);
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
      {step === "paths" && <MediaPathsStep onNext={() => saved("profiles")} />}
      {step === "profiles" && <ProfilesStep onNext={() => saved("import")} />}
      {step === "import" && <ImportStep mode={mode} onNext={() => go("client")} skip={skip} />}
      {step === "client" && <ClientFields onNext={() => go("scan")} skip={skip()} />}
      {step === "scan" && <FirstScan onNext={() => saved("tracker")} skip={skip} />}
      {step === "tracker" && <TrackerStep onNext={() => saved("agent")} skip={skip} />}
      {step === "agent" && <AgentStep pathless={state.status === "ready" && state.value.media_paths === 0} skip={skip} />}
      {skipping.error && <ErrorBox error={skipping.error} />}
    </>
  );
  return (
    <section className="onboarding">
      {step === "client" ? (
        // One Draft for the fields and the head's Test.
        <DraftProvider onSaved={() => saved("scan")}>{body}</DraftProvider>
      ) : (
        body
      )}
    </section>
  );
}

/** Each step's setting, read from the operation that serves it; undefined until it is read. */
function useStepsDone(state: Loaded<OnboardingGetOutput>, client: ClientState | undefined): Record<Step, boolean | undefined> {
  const imported = useLoad("import_get", loadImport, importChanged);
  const settings = useSettings();
  const media = useMediaPaths();
  const tokens = useTokens();
  const from = <T,>(loaded: Loaded<T>, holds: (value: T) => boolean | undefined) => (loaded.status === "ready" ? holds(loaded.value) : undefined);
  return {
    paths: from(state, (onboarding) => onboarding.media_paths > 0),
    // An older install, or one whose Profiles were all edited, has nothing to answer.
    profiles: from(state, (onboarding) => onboarding.profiles_answered || onboarding.profiles.length === 0),
    tracker: from(state, (onboarding) => onboarding.trackers > 0),
    import: from(imported, (run) =>
      from(settings, ({ values }) => importDone(run, SOURCES.some(({ source }) => !!at(values, `compare.${source}.url`)))),
    ),
    client: client === undefined ? undefined : client === "ready",
    // Saving a Media path starts its scan; the step is that scan's, unknown while the first one runs.
    scan: from(media, ({ media_paths }) => media_paths.some((one) => one.last_scan != null) || (media_paths.some((one) => one.scanning) ? undefined : false)),
    // #2639: Done once the walk ends with Done waits on that end being recorded apart from Skip.
    agent: from(tokens, (listed) => listed.tokens.length > 0),
  };
}

/** Each Tracker saved, with its state, then Settings > Trackers' Site form to add one more. */
function TrackerStep({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const names = useNames();
  return (
    <>
      {saved.length > 0 && (
        <table>
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>State</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => {
              const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
              const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
              const on = switchedOn(file.item);
              const name = names.tracker(file.id);
              return (
                <TableRow rowStyle="plain" key={file.id}>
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
                </TableRow>
              );
            })}
          </tbody>
        </table>
      )}
      {/* Next is the one way to add: the saved form goes on from `onSaved`. */}
      <DraftProvider onSaved={onNext}>
        <TrackerAdd nameOf={names.adapter} onNext={onNext} saved={saved.length} skip={skip(countOf(saved.length, "Tracker"))} />
      </DraftProvider>
    </>
  );
}

/** Next adds the Tracker filled in, then goes on; with none picked it goes on only past a saved Tracker, and Skip is the way past none. */
function TrackerAdd(props: { nameOf: (id: string) => string; onNext: () => void; saved: number; skip: ReactNode }) {
  const { nameOf, onNext, saved, skip } = props;
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const next = () => {
    if (picked === undefined) return onNext();
    const item = draft.items[`tracker/${picked}`]?.item;
    const name = String(at(item, "name") ?? nameOf(String(at(item, "adapter"))));
    void sayDone("Add", draft.save().then((worked) => worked && { name }));
  };
  return (
    <>
      <form
        ref={form}
        className="sign-in-form"
        noValidate
        onKeyDown={enterStays}
        onSubmit={(event) => event.preventDefault()}
      >
        <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
          <HintScope value="tracker.">
            <NewSite picked={picked} onPick={setPicked} />
          </HintScope>
        </SecretNamesUnder>
        {picked !== undefined && <Refusals />}
      </form>
      <p className="actions">
        <SubmitButton disabled={draft.saving || (picked === undefined && saved === 0)} onClick={next}>
          Next
        </SubmitButton>
        {skip}
      </p>
    </>
  );
}

const SAVE_PATH = "qbittorrent.save_path";

/** Settings > Downloads' address and sign-in fields; the head's Test is that page's too. Next is the only Save. */
function ClientFields({ onNext, skip }: { onNext: () => void; skip: ReactNode }) {
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  // The fields are Settings > Downloads' own, drawn once settings load.
  const ready = useSettings().status === "ready";
  useEffect(() => {
    if (ready) form.current?.querySelector("input")?.focus();
  }, [ready]);
  // Drawn once refused, and kept while it is answered: with none set, qBittorrent's own may be in a Media path.
  const refused = draft.errors.some((error) => error.field === SAVE_PATH);
  const [asksFolder, setAsksFolder] = useState(false);
  if (refused && !asksFolder) setAsksFolder(true);
  const next = (event: FormEvent) => {
    event.preventDefault();
    if (draft.changes === 0) return onNext();
    void sayDone("Save", draft.save().then((worked) => worked && { name: DOWNLOAD_CLIENT_NAME }));
  };
  return (
    <form noValidate onKeyDown={enterStays} onSubmit={next} ref={form}>
      <SettingValues page="downloads" only={["qbittorrent.url", "qbittorrent.username", "qbittorrent.password", ...(asksFolder ? [SAVE_PATH] : [])]} />
      <Refusals />
      <p className="actions">
        <SubmitButton disabled={draft.saving}>Next</SubmitButton>
        {skip}
      </p>
    </form>
  );
}

function FirstScan({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
  const loaded = useLoad("schedule_list", loadSchedules, false);
  const [typed, setTyped] = useState<string | null>(null);
  const save = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  const when = (typed ?? scan.when).trim();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (everyError(when)) return;
    save.run(() => call("schedule_set", { schedule_id: scan.id, on: true, when }), onNext);
  };
  return (
    <form className="sign-in-form" onKeyDown={enterStays} onSubmit={submit}>
      <ScanHead mediaPath="" />
      <MissingHere />
      <FormHold>
        <ScanEvery schedule={scan.name} every={typed ?? scan.when} refused={save.error && judged(save.error) ? save.error.message : undefined} onEvery={(every) => { setTyped(every); save.clear(); }} />
        {save.error && !judged(save.error) && <ErrorBox error={save.error} />}
        <p className="actions">
          <SubmitButton disabled={save.pending}>Next</SubmitButton>
          {skip()}
        </p>
      </FormHold>
    </form>
  );
}

/** What is missing once the scan and the import are done, beside what Radarr and Sonarr have files for. It informs and holds up nothing. */
function MissingHere() {
  const media = useMediaPaths();
  // A Want matched, a file found or a scan ended moves the counts.
  const imported = useLoad("import_get", loadImport, (change) => change.kind === "event" || importChanged(change));
  if (imported.status === "failed") return <ErrorBox error={imported.error} />;
  const compared = imported.status === "ready" ? imported.value.compared : null;
  if (!compared || media.status !== "ready" || media.value.media_paths.some((one) => one.scanning)) return null;
  const { missing, notFound } = missingHere(compared);
  return (
    <section aria-label="Missing">
      <h2>
        Wanted and missing <span className="count">{missing}</span>
      </h2>
      {notFound > 0 && <p className="trouble">Radarr and Sonarr have files for {countOf(notFound, "item")} not found here</p>}
      <table>
        <thead>
          <TableRow rowStyle="head">
            <th>Media path</th>
            <th>In Radarr and Sonarr</th>
            <th>Found here</th>
            <th>Wanted and missing</th>
          </TableRow>
        </thead>
        <tbody>
          {compared.media_paths.map((row) => (
            <TableRow rowStyle="plain" key={row.media_path_id ?? ""}>
              <td>{row.media_path_id ?? "Outside every Media path"}</td>
              <td className="count">{row.theirs}</td>
              <td className={row.found < row.theirs ? "count trouble" : "count"}>{row.found}</td>
              <td className="count">{row.missing}</td>
            </TableRow>
          ))}
        </tbody>
      </table>
      <p>Adding a Tracker starts a search for everything missing</p>
      <p>
        <Link to={MISSING_WANTS}>Show missing</Link>
        {compared.not_matched > 0 && (
          <>
            {" · "}
            <Link to={NOT_MATCHED_WANTS}>{countOf(compared.not_matched, "Want")} not looked up yet</Link>
          </>
        )}
        {notFound > 0 && (
          <>
            {" · "}
            <Link to={stepPath("paths")}>Media paths</Link>
            {" · "}
            <Link to={IMPORT_STEP_PATH}>Import again</Link>
          </>
        )}
      </p>
    </section>
  );
}

function ScanEvery({ schedule, every, refused, onEvery }: { schedule: ScheduleName; every: string; refused?: string; onEvery: (every: string) => void }) {
  const [known, leave] = useRefusal(everyError(every.trim()), every);
  const wrong = known ?? refused;
  return (
    <label onBlur={leave}>
      Every
      <span className="when-editor">
        <EveryInput schedule={schedule} autoFocus every={every} invalid={wrong !== undefined} onEvery={onEvery} />
        {wrong && <FieldError>{wrong}</FieldError>}
      </span>
    </label>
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
          <dt>Public address</dt>
          <dd>{tokens.value.mcp_url ? tokens.value.mcp_url.replace(/\/mcp$/, "") : <Link to={PUBLIC_URL_PATH}>Set public address</Link>}</dd>
          <dt>Address for your agent</dt>
          <dd className="copyable">
            <McpAddress address={tokens.value.mcp_url} />
          </dd>
          <dt>
            Tokens <Help tip="onboarding.tokens" about="Tokens" />
          </dt>
          <dd>
            <Link to={TOKENS_PATH}>{count === 0 ? "None" : count}</Link>
          </dd>
          <dt>Guide</dt>
          <dd>
            <a href={AGENTS_GUIDE} target="_blank" rel="noreferrer">
              Connect an agent
            </a>
          </dd>
        </dl>
      )}
      {refused && pathless && (
        <ErrorBox>
          <p>
            <Link to={stepPath("paths")}>{WARNING_KIND_LABEL.no_media_path}</Link>
          </p>
        </ErrorBox>
      )}
      <p className="actions">
        <ButtonPrimary onClick={() => (pathless ? setRefused(true) : navigate("/"))}>
          Done
        </ButtonPrimary>
        {skip(count === undefined ? undefined : countOf(count, "Token"))}
      </p>
    </>
  );
}

const SOURCES: { source: Source; name: string; titles: string; placeholder: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films", placeholder: ADDRESS_PLACEHOLDER.radarr },
  { source: "sonarr", name: "Sonarr", titles: "Shows", placeholder: ADDRESS_PLACEHOLDER.sonarr },
];

const LOCK_NEVER_UPGRADED = "compare.lock_never_upgraded";
const LOCK_LABEL = "Lock Titles with upgrades off in Radarr or Sonarr";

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
  locked: "Skipped, Locked",
};

function resultRows(counts: ImportCounts): [string, number][] {
  const skipped = Object.entries(counts.skipped_by) as [SkipReason, number][];
  const rows: [string, number][] = [
    ["Titles added", counts.titles_added],
    ["Wants added", counts.wants_added],
    ["Locked", counts.locked],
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

function HeldCheck({ disabled, ask }: { disabled: boolean; ask: () => Promise<undefined> }) {
  const held = useHeld();
  return (
    <ButtonSecondary disabled={disabled || held} ask={ask}>
      Check
    </ButtonSecondary>
  );
}

/** Next past an import; it saves the addresses, so it waits on them, only with Start in Shadow on. */
function HeldNext({ disabled, held: saves, onClick }: { disabled: boolean; held: boolean; onClick: () => void }) {
  const held = useHeld() && saves;
  return (
    <button type="button" disabled={disabled || held} onClick={onClick}>
      Next
    </button>
  );
}

/** Radarr and Sonarr, either or both: Check counts what they hold, Import brings it in. The key is sent with each call and kept only in Shadow. */
function ImportStep({ mode, onNext, skip }: { mode?: Mode; onNext: () => void; skip: SkipButton }) {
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
  // The last run's own error is about what it was given.
  const [edited, setEdited] = useState(false);
  // From the click until this process's mode is read again after the restart.
  const [turning, setTurning] = useState(false);
  const [going, setGoing] = useState(false);
  const shadow = turning || (mode !== undefined && inShadow(mode));
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const locking = useAction();
  // From the click until the setting is read back.
  const [locks, setLocks] = useState<boolean>();
  const settings = useSettings();
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const modeField = fieldAt(fields, "server.mode");
  const lockField = fieldAt(fields, LOCK_NEVER_UPGRADED);
  const lockSaved = settings.status === "ready" ? at(settings.value.values, LOCK_NEVER_UPGRADED) === true : undefined;
  useEffect(() => setLocks(undefined), [lockSaved]);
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
  const touched = () => {
    setError(undefined);
    setEdited(true);
  };
  const map = (source: Source, folder: string, mediaPathId: string) => {
    const next = { ...mapped[source] };
    if (mediaPathId) next[folder] = mediaPathId;
    else delete next[folder];
    setMapped({ ...mapped, [source]: next });
    touched();
  };
  const shown = error ?? (edited ? undefined : state.error) ?? undefined;
  const field = fieldOf(shown);
  const errorAt = (key: string) => (shown && field?.[0] === key ? <ErrorWords error={{ ...shown, message: field[1] }} /> : undefined);
  const refusedAt = (setting: string) => refused.find((e) => e.field === setting)?.message;
  // One that did not answer may be asked again as it is.
  const aside = shown !== undefined && !judged(shown);
  const beside = (key: string) => {
    const error = errorAt(key);
    return error && <FieldError aside={aside}>{error}</FieldError>;
  };
  const elsewhere = refused.filter((e) => !SOURCES.some(({ source }) => [`compare.${source}.url`, `compare.${source}.api_key`].includes(e.field)));
  const besideAny = field !== undefined && SOURCES.some(({ source }) => [`${source}_url`, `${source}_api_key`].includes(field[0]));
  const checked = SOURCES.filter(({ source }) => given[source].url.trim()).map(({ name }) => name);
  // No mark: what it found, or the error, shows above, and a mark in this line would move Import.
  const check = () => {
    setBusy("check");
    setError(undefined);
    return call<ImportCheckOutput>("import_check", input())
      .then(
        (answer) => {
          setFound(answer);
          return undefined;
        },
        (e: unknown) => {
          setError(toOperationError(e));
          return undefined;
        },
      )
      .finally(() => setBusy(undefined));
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (checked.length === 0) return;
    setBusy("import");
    setError(undefined);
    setEdited(false);
    call<ImportGetOutput>("import_run", input())
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(undefined));
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    setGiven({ ...given, [source]: { ...given[source], [key]: value } });
    setFound(undefined);
    touched();
    setRefused((old) => old.filter((e) => e.field !== `compare.${source}.${key}`));
    save.clear();
  };
  const ran = state.finished_at !== null || state.running;
  const settle = async (input: SettingsSaveInput) => {
    const saved = await saveSettings(input).catch(atFields(setRefused));
    if (saved.restarting) await restarted(saved.restart_in ?? 0);
    return true;
  };
  // At once, not at Next: Import and every later step then run in the mode chosen.
  const turn = (on: boolean) => {
    if (!on) return setGoing(true);
    setTurning(true);
    void save.run(() => settle(START_IN_SHADOW), setTurning).then((worked) => worked || setTurning(false));
  };
  // At once too: this import and Shadow's hourly one both follow it.
  const lock = (on: boolean) => {
    setLocks(on);
    void locking.run(() => saveSettings({ values: { [LOCK_NEVER_UPGRADED]: on } })).then((worked) => worked || setLocks(undefined));
  };
  // Shadow reads the addresses from now on, so one that does not answer is shown here, not saved.
  const next = () => {
    const saving = shadow ? connectionsSave(given) : undefined;
    if (!saving) return onNext();
    void save.run(
      async () => {
        if (!found) {
          setError(undefined);
          try {
            setFound(await call<ImportCheckOutput>("import_check", input()));
          } catch (e) {
            setError(toOperationError(e));
            return false;
          }
        }
        return settle(saving);
      },
      (done) => done && onNext(),
    );
  };
  return (
    <>
    <form className="sign-in-form import-step" onKeyDown={enterStays} onSubmit={submit}>
      <FormHold>
        {SOURCES.map(({ source, name, titles, placeholder }) => (
          <fieldset key={source}>
            <legend>{name}</legend>
            <ConnectionField fields={fields} setting={`compare.${source}.url`} leaf="url" typed={given[source].url} error={errorAt(`${source}_url`) ?? refusedAt(`compare.${source}.url`)} aside={aside}>
              <input
                type="text"
                className="text-long"
                inputMode="url"
                aria-label={`${name} url`}
                autoFocus={source === SOURCES[0].source}
                spellCheck={false}
                placeholder={placeholder}
                value={given[source].url}
                onChange={(e) => edit(source, "url", e.target.value)}
              />
            </ConnectionField>
            <ConnectionField fields={fields} setting={`compare.${source}.api_key`} leaf="api_key" typed={given[source].api_key} refusal={given[source].url.trim() !== "" && given[source].api_key === "" ? REQUIRED : undefined} error={errorAt(`${source}_api_key`) ?? refusedAt(`compare.${source}.api_key`)} aside={aside}>
              <SecretBox label={`${name} api_key`} stored={false} typed={given[source].api_key} onType={(text) => edit(source, "api_key", text)} />
            </ConnectionField>
            {found?.[source] && <Facts rows={foundRows(titles, found[source])} />}
            {found?.[source] && found[source].root_folders.length > 0 && (
              <table aria-label="Root folders">
                <tbody>
                  {found[source].root_folders.map((folder) => (
                    <TableRow rowStyle="plain" key={folder.path}>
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
                    </TableRow>
                  ))}
                </tbody>
              </table>
            )}
            {found?.[source] && found[source].profiles.length > 0 && (
              <table aria-label="Quality Profiles">
                <tbody>
                  {found[source].profiles.map((mapped) => (
                    <TableRow rowStyle="plain" key={mapped.name}>
                      <td>{mapped.name}</td>
                      <td className="count">{mapped.titles}</td>
                      <td>{mapped.profile_id ?? profileId}</td>
                      <td>{mapped.unlike}</td>
                    </TableRow>
                  ))}
                </tbody>
              </table>
            )}
          </fieldset>
        ))}
        <label>
          <span>
            Profile <Help tip="onboarding.profile" about="Profile" />
          </span>
          <ProfileSelect
            value={profileId}
            onChange={(id) => {
              setProfile(id);
              touched();
            }}
          />
          {beside("profile_id")}
        </label>
        {lockField && (
          <label className="check">
            <Checkbox type="switch" on={locks ?? lockSaved === true} label={LOCK_LABEL} disabled={lockField.pinned != null || busy === "import" || state.running} busy={locking.pending} onChange={lock} /> {LOCK_LABEL}{" "}
            <HelpMark field={lockField} name={LOCK_LABEL} />
            {found && <span className="count">{countOf((found.radarr?.never_upgraded ?? 0) + (found.sonarr?.never_upgraded ?? 0), "Title")}</span>}
          </label>
        )}
        {locking.error && <ErrorBox error={locking.error} />}
        {shown && !besideAny && field?.[0] !== "profile_id" && <ErrorBox error={shown} />}
        <label className="check">
          <Checkbox type="switch" on={shadow} label="Start in Shadow" disabled={mode === undefined || modeField?.pinned != null || busy !== undefined || state.running} busy={save.pending} onChange={turn} /> Start in Shadow{" "}
          {modeField && <HelpMark field={modeField} name="Start in Shadow" />}
        </label>
        {elsewhere.length > 0 && (
          <ErrorBox>
            {elsewhere.map((e) => (
              <p key={e.field + e.message}>
                <code>{e.field}</code> {withCode(e.message)}
              </p>
            ))}
          </ErrorBox>
        )}
        {save.error && refused.length === 0 && <ErrorBox error={save.error} />}
        <p className="actions">
          <HeldCheck disabled={checked.length === 0 || busy === "import" || state.running || save.pending} ask={check} />{" "}
          <SubmitButton disabled={checked.length === 0 || busy !== undefined || state.running || save.pending || locking.pending}>Import</SubmitButton>{" "}
          {ran || shadow ? (
            <HeldNext disabled={state.running || save.pending} held={shadow} onClick={next} />
          ) : (
            skip()
          )}
        </p>
        {ran && (
          <section aria-label="Import">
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
                <ul>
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
      </FormHold>
    </form>
    {going && <GoActive onClose={() => setGoing(false)} onSwitched={() => setTurning(false)} />}
    </>
  );
}
