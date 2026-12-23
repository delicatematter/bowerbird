import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { ErrorBox, Loading, type Loaded, useAction, useLoad, useMediaPaths } from "../common";
import type { LiveMessage } from "../live";
import { DraftProvider, SecretNamesUnder, useDraft } from "../fields";
import { SubmitButton } from "../form-hold";
import { Refusals } from "../form";
import { IMPORTABLE } from "../import-rows";
import { ImportScreen, importChanged } from "../import-screen";
import { ARR_STEP_PATH, ASKED, STEPS, awaitSaved, importDone, nextStep, stepAt, stepMark, stepPath, type Step } from "../onboarding";
import { enterStays } from "../modal";
import { Link, navigate, redirect, useLocation } from "../router";
import { say, sayDone } from "../notice";
import { NO_ARR, allScanned, type Arr } from "../setup-arr";
import { ButtonPrimary } from "../button";
import { Named, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { ClientState, LibraryUnmatchedOutput, Mode, OnboardingGetOutput, OnboardingSkipOutput, OnboardingStep } from "../types";
import { Help, HintScope } from "../help";
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, SKIPPED_LABEL, STEP_MARK_WORDS, countOf, trackerOn, trackerState } from "../words";
import { McpAddress, useTokens } from "./Account";
import { ARR_SOURCES, ArrStep, importRunChanged, loadImport } from "./ArrStep";
import { ClientHeadOf, useClientState } from "./Downloads";
import { MediaPathsStep } from "./MediaPathsStep";
import { MissingStep } from "./MissingStep";
import { ProfilesStep } from "./ProfilesStep";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { useKeyColumn } from "../key-column";
import { TableRow } from "../table-row";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

const TOKENS_PATH = "/settings/account";

const PUBLIC_URL_PATH = "/settings/advanced?key=server.public_url";

const AGENTS_GUIDE = "https://github.com/DelicateMatter/bowerbird#agents";

/** Where a step's setting is set later: its Skip's Notice links there. */
const SET_LATER: Partial<Record<Step, string>> = {
  tracker: "/settings/trackers",
  arr: ARR_STEP_PATH,
  client: "/settings/downloads",
  agent: TOKENS_PATH,
};

/** A step's Skip; `left` is what stays as it is, as the step shows it. */
type SkipButton = (left?: string) => ReactNode;

export function Onboarding({ mode }: { mode?: Mode }) {
  const { query } = useLocation();
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  // Kept while the steps between are open: the Media paths step takes them.
  const [arr, setArr] = useState<Arr>(NO_ARR);
  const ended = state.status === "ready" && !state.value.unfinished;
  // Gone on from here, before the read that says so.
  const [left, setLeft] = useState<ReadonlySet<Step>>(new Set());
  const passed: ReadonlySet<Step> = new Set([...left, ...(state.status === "ready" ? state.value.passed : [])]);
  const done = useStepsDone(state, client, arr, passed);
  const step = stepAt(query, done, passed, ended);
  const title = STEPS.find((one) => one.step === step)?.title;
  // Named in the address, so a setting read or saved while the step is open never moves the page to another.
  const named = query.get("step") === step;
  useEffect(() => {
    if (!named) redirect(stepPath(step));
  }, [named, step]);
  const go = (next: Step) => navigate(stepPath(next));
  const leaving = useAction();
  /** Records the step as gone on from, then opens `next`, or after the last asked step the first one still to do. */
  const pass = (next?: Step, then?: () => void) =>
    void leaving.run(
      async () => {
        if (!ended && !passed.has(step)) await call<OnboardingSkipOutput>("onboarding_skip", { step });
      },
      () => {
        const now = new Set(passed).add(step);
        setLeft(now);
        then?.();
        go(next ?? nextStep(done, now));
      },
    );
  const [finished, setFinished] = useState<ReadonlySet<Step>>(new Set());
  const saved = (next?: Step) => {
    setFinished((now) => new Set(now).add(step));
    pass(next);
  };
  // Once read as done it answers for itself: a Tracker removed later reads Skipped.
  const read = ASKED.filter((one) => finished.has(one) && done[one]);
  if (read.length > 0) setFinished(new Set([...finished].filter((one) => !read.some((of) => of === one))));
  const skip: SkipButton = (answer) => (
    <button
      type="button"
      disabled={leaving.pending}
      onClick={() => pass(STEPS[STEPS.findIndex((one) => one.step === step) + 1]?.step, () => say({ word: SKIPPED_LABEL, name: title, to: SET_LATER[step], answer }))}
    >
      Skip
    </button>
  );
  const open = ended || nextStep(done, passed) === "complete";
  const states = ASKED.map((one) => {
    const mark = stepMark(awaitSaved(done[one], finished.has(one)), passed.has(one) || (state.status === "ready" && state.value.skipped));
    // A set client that does not answer reads its state word, not Skipped.
    const word = one === "client" && client && client !== "ready" && client !== "off" ? CLIENT_STATE_WORDS[client] : mark && STEP_MARK_WORDS[mark];
    return { step: one, word };
  });
  // The list names the last step in full; its heading keeps every step's form.
  const heading = `Setup: ${step === "complete" ? "Complete" : title}`;
  const body = (
    <>
      {step === "client" ? <ClientHeadOf title={heading} shown={shown} /> : <PageHead title={heading} />}
      <ol className="onboarding-steps" aria-label="Steps">
        {STEPS.map(({ step: one, title: name }) => {
          const word = one === step ? undefined : states.find((each) => each.step === one)?.word;
          return (
            <li key={one} aria-current={one === step ? "step" : undefined}>
              {one === "complete" && !open ? (
                <span className="step-closed" aria-disabled="true">
                  {name}
                </span>
              ) : (
                <Link to={stepPath(one)}>{name}</Link>
              )}
              {word && <span className="step-mark"> {word}</span>}
            </li>
          );
        })}
      </ol>
      {step === "arr" && <ArrStep mode={mode} arr={arr} onArr={setArr} onNext={() => saved("profiles")} skip={skip()} />}
      {step === "profiles" && <ProfilesStep onNext={() => saved("paths")} />}
      {step === "paths" && <MediaPathsStep arr={arr} onArr={setArr} onNext={() => saved("import")} />}
      {step === "import" && <ImportScreen onDone={() => saved("missing")} />}
      {step === "missing" && <MissingStep onNext={() => saved("client")} onStep={go} />}
      {step === "client" && <ClientFields onNext={() => pass("tracker")} skip={skip()} />}
      {step === "tracker" && <TrackerStep onNext={() => saved("agent")} skip={skip} />}
      {step === "agent" && <AgentStep ended={ended} leaving={leaving.pending} onNext={() => pass()} skip={skip} />}
      {step === "complete" && <CompleteStep ended={ended} />}
      {leaving.error && <ErrorBox error={leaving.error} />}
    </>
  );
  return (
    <section className="onboarding">
      {step === "client" ? (
        // One Draft for the fields and the head's Test.
        <DraftProvider onSaved={() => saved("tracker")}>{body}</DraftProvider>
      ) : (
        body
      )}
    </section>
  );
}

/** The one way to end setup, which opens the other pages. */
function CompleteStep({ ended }: { ended: boolean }) {
  const finish = useAction();
  const [finishing, setFinishing] = useState(false);
  // Home only once `onboarding_get` reads it ended: before that every page but setup is closed.
  useEffect(() => {
    if (finishing && ended) navigate("/");
  }, [finishing, ended]);
  return (
    <>
      <p className="actions">
        <ButtonPrimary disabled={finish.pending || finishing} onClick={() => void finish.run(() => call<OnboardingSkipOutput>("onboarding_skip"), () => setFinishing(true))}>
          Finish setup
        </ButtonPrimary>
      </p>
      {finish.error && <ErrorBox error={finish.error} />}
    </>
  );
}

/** Each step's setting, read from the operation that serves it; undefined until it is read. */
function useStepsDone(state: Loaded<OnboardingGetOutput>, client: ClientState | undefined, arr: Arr, passed: ReadonlySet<Step>): Record<OnboardingStep, boolean | undefined> {
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const settings = useSettings();
  const media = useMediaPaths();
  const waiting = useLoad("library_unmatched:waiting", () => call<LibraryUnmatchedOutput>("library_unmatched", { reasons: [...IMPORTABLE], limit: 1 }), importChanged);
  const tokens = useTokens();
  const from = <T,>(loaded: Loaded<T>, holds: (value: T) => boolean | undefined) => (loaded.status === "ready" ? holds(loaded.value) : undefined);
  return {
    paths: from(state, (onboarding) => onboarding.media_paths > 0),
    // An older install, or one whose Profiles were all edited, has nothing to answer.
    profiles: from(state, (onboarding) => onboarding.profiles_answered || onboarding.profiles.length === 0),
    tracker: from(state, (onboarding) => onboarding.trackers > 0),
    // Read by Check, it is brought in once the Media paths are saved.
    arr: arr.found ? true : from(imported, (run) => from(settings, ({ values }) => importDone(run, ARR_SOURCES.some(({ source }) => !!at(values, `compare.${source}.url`))))),
    // Nothing waits once every scan succeeded: Done without a visit.
    import: from(media, ({ media_paths }) => (allScanned(media_paths) ? from(waiting, ({ total }) => total === 0) : undefined)),
    // It asks for nothing, so seen is done.
    missing: passed.has("missing") || undefined,
    client: client === undefined ? undefined : client === "ready",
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

function AgentStep({ ended, leaving, onNext, skip }: { ended: boolean; leaving: boolean; onNext: () => void; skip: SkipButton }) {
  const tokens = useTokens();
  const count = tokens.status === "ready" ? tokens.value.tokens.length : undefined;
  return (
    <>
      {tokens.status === "loading" && <Loading />}
      {tokens.status === "failed" && <ErrorBox error={tokens.error} />}
      {tokens.status === "ready" && (
        <dl className="fields">
          {/* In setup the page that sets it is closed. */}
          {(tokens.value.mcp_url || ended) && (
            <>
              <dt>Public address</dt>
              <dd>{tokens.value.mcp_url ? tokens.value.mcp_url.replace(/\/mcp$/, "") : <Link to={PUBLIC_URL_PATH}>Set public address</Link>}</dd>
            </>
          )}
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
      <p className="actions">
        <ButtonPrimary disabled={leaving} onClick={onNext}>
          Next
        </ButtonPrimary>
        {skip(count === undefined ? undefined : countOf(count, "Token"))}
      </p>
    </>
  );
}
