import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { MetadataPowered } from "../attribution";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ErrorBox, Loading, Spinner, toOperationError, type Loaded, useAction, useChoices, useLoad, useMediaPaths } from "../common";
import { openLibraryBehind } from "../blackout";
import { FROM_SETUP, SWITCH_PATH } from "../compare";
import { keptConnection } from "../compare-connection";
import { useSecretList } from "../fields";
import { StepHold } from "../form-hold";
import { Help } from "../help";
import { countListed, importChanged } from "../import-screen";
import type { LiveMessage } from "../live";
import { inShadow } from "../nav";
import { ASKED, STEPS, awaitSaved, importDone, importWaits, isPast, markOf, nextStep, reachable, scanDone, skipped, stepAt, stepFailed, stepPath, type Step } from "../onboarding";
import { PageHead } from "../page-head";
import { navigate, redirect, useCarried, useLocation } from "../router";
import { NO_ARR, allScanned, arrInput, carriesArr, connected, foldersPlaced, foldersWithout, goesOnInput, onlyOf, withRead, type Arr, type UnseenTyped } from "../setup-arr";
import { SetupSteps, type SetupStep } from "../setup-steps";
import type { ClientState, ImportGetOutput, Mode, OnboardingGetOutput, OnboardingSkipOutput, OnboardingStep, OperationError } from "../types";
import { CONTINUE_IN_SHADOW, SETUP_COMPLETE, SWITCH_TO_ACTIVE } from "../words";
import { ClientStep } from "./ClientStep";
import { useClientState } from "./Downloads";
import { ARR_SOURCES, ImportStep, importRunChanged, loadImport } from "./ImportStep";
import { MediaPathsStep } from "./MediaPathsStep";
import { ScanStep } from "./ScanStep";
import { SetupTrackersStep } from "./SetupTrackersStep";
import { fieldAt, useSettings } from "./SettingsBlocks";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

export function Onboarding({ mode }: { mode?: Mode }) {
  const { query, popped } = useLocation();
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  // Kept while the steps after Import are open: they fill in the Media paths and import again.
  const [arr, setArr] = useState<Arr>(NO_ARR);
  const bringing = useBringIn();
  // The names just saved: the Scan step waits for their scans.
  const [names, setNames] = useState<string[]>([]);
  // Folders to confirm on Scan, kept while another step is open.
  const [typed, setTyped] = useState<UnseenTyped>({});
  const ended = state.status === "ready" && !state.value.unfinished;
  // Gone on from here, before the read that says so.
  const [left, setLeft] = useState<ReadonlySet<Step>>(new Set());
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const waits = imported.status === "ready" && importWaits(imported.value);
  const passed: ReadonlySet<Step> = new Set([...left, ...(state.status === "ready" ? state.value.passed : [])]);
  const { done, read: known } = useStepsDone(state, imported, client, arr, passed.has("scan"));
  // Read already, and kept over a reload: its folders fill the Media paths in.
  const read = imported.status === "ready" ? (imported.value.waits_for_path && imported.value.found) || undefined : undefined;
  const filled = { ...arr, found: withRead(arr.found, read) };
  useCarried(carriesArr(arr, !!done.paths || !!read) || (waits && Object.keys(typed).length > 0));
  const shownStep = useRef<Step>(undefined);
  const step = stepAt(query, done, passed, ended, shownStep.current, popped);
  const title = STEPS.find((one) => one.step === step)?.title ?? "";
  // In the address, so a reload opens it again.
  const named = query.get("step") === step;
  // Until every answer is read, which steps can be opened is not known.
  useEffect(() => {
    if (!known) return;
    shownStep.current = step;
    if (!named) redirect(stepPath(step));
  }, [known, named, step]);
  const leaving = useAction();
  /** Skip was pressed, not Next, whose own spinner turns. */
  const [skipping, setSkipping] = useState(false);
  /** Records the step, or `steps`, as gone on from, then opens `next`, or after the last asked step the first one still to do. */
  const pass = (next?: Step, before?: () => Promise<unknown>, steps: Step[] = [step]) =>
    void leaving.run(
      async () => {
        await before?.();
        for (const one of steps) if (!ended && !passed.has(one)) await call<OnboardingSkipOutput>("onboarding_skip", { step: one });
      },
      () => {
        const now = new Set([...passed, ...steps]);
        setLeft(now);
        navigate(stepPath(next ?? nextStep(done, now)));
      },
    );
  const [finished, setFinished] = useState<ReadonlySet<Step>>(new Set());
  const saved = (next?: Step) => {
    setFinished((now) => new Set(now).add(step));
    setSkipping(false);
    pass(next);
  };
  // Once read as done it answers for itself: a Tracker removed later reads No Trackers.
  const settled = ASKED.filter((one) => finished.has(one) && done[one]);
  if (settled.length > 0) setFinished(new Set([...finished].filter((one) => !settled.some((of) => of === one))));
  /** A step's Skip; `before` is done first. */
  const skip = (before?: () => Promise<unknown>): ReactNode => {
    const steps = skipped(step, state.status === "ready" ? state.value.media_paths : undefined);
    const following = STEPS[STEPS.findIndex((one) => one.step === steps.at(-1)) + 1]?.step;
    return (
      <>
        {/* Turning Shadow off restarts Bowerbird first. */}
        {skipping && leaving.pending && <Spinner />}
        <button
          type="button"
          disabled={leaving.pending}
          onClick={() => {
            setSkipping(true);
            pass(following, before, steps);
          }}
        >
          Skip
        </button>
        <Help about="Skip" tip="setup.skip" />
      </>
    );
  };
  if (!known) return <Loading />;
  const steps = STEPS.map(({ step: one, title: name }): SetupStep => {
    const to = stepPath(one);
    const closed = one !== step && !reachable(one, done, passed, ended);
    if (one === "complete") return { title: name, to, closed };
    const past = isPast(one, step, passed) || (state.status === "ready" && state.value.skipped);
    return { title: name, to, closed, ...markOf(awaitSaved(done[one], finished.has(one)), past, stepFailed(one, client, waits)) };
  });
  return (
    <section className="onboarding">
      <SetupSteps steps={steps} current={stepPath(step)} />
      {step !== "paths" && step !== "trackers" && <PageHead title={title} />}
      <StepHold key={step}>
        {step === "import" && (
          <ImportStep mode={mode} ended={ended} follow={!passed.has("import")} arr={arr} onArr={setArr} onNext={() => saved("client")} skip={skip} />
        )}
        {step === "client" && <ClientStep shown={shown} onNext={() => saved("paths")} skip={skip()} />}
        {step === "paths" && (
          <MediaPathsStep
            arr={filled}
            onSaved={async (added, folders) => {
              setNames(added);
              if (!folders) return;
              // Not what the import read: with no address typed, only that import can go on.
              setArr((now) => ({ ...now, folders }));
              await bringing.run({ ...filled, folders }, !!read);
            }}
            onNext={() => saved("scan")}
            skip={skip()}
            onRemoved={(id) => {
              setNames((now) => now.filter((name) => name !== id));
              setArr((now) => ({ ...now, folders: foldersWithout(now.folders, id) }));
            }}
          />
        )}
        {step === "scan" && (
          <ScanStep
            names={names}
            folders={{ typed, onTyped: setTyped }}
            onPlaced={(placed, paths) => setArr((now) => ({ ...now, folders: foldersPlaced(now.folders, placed, paths) }))}
            error={bringing.error}
            onImport={filled.found && (() => bringing.run(filled, !!read))}
            onNext={() => saved("trackers")}
            skip={skip()}
          />
        )}
        {step === "trackers" && <SetupTrackersStep onNext={() => saved()} skip={skip()} />}
        {step === "complete" && <CompleteStep mode={mode} ended={ended} />}
      </StepHold>
      {leaving.error && <ErrorBox error={leaving.error} />}
    </section>
  );
}

/**
 * Starts the import with the addresses, keys and what was confirmed, or goes on with the one that waits for a Media
 * path (`waits`); `error` is why the last one did not start.
 */
function useBringIn() {
  const choices = useChoices();
  const [error, setError] = useState<OperationError>();
  const run = async (from: Arr, waits: boolean) => {
    setError(undefined);
    if (choices.status !== "ready") return setError(choices.status === "failed" ? choices.error : undefined);
    const input = waits ? goesOnInput(from) : arrInput(onlyOf(from, connected(from)), choices.value.new_want_profile_id);
    await call("import_run", input).catch((failed: unknown) => setError(toOperationError(failed)));
  };
  return { error, run };
}

/** The one way to end setup, which opens the other pages. In Shadow both ways out end it: one opens Switch to Active. */
function CompleteStep({ mode, ended }: { mode?: Mode; ended: boolean }) {
  const finish = useAction();
  const settings = useSettings();
  const [leads, setLeads] = useState<string>();
  // There only once `onboarding_get` reads it ended: before that every page but setup is closed.
  useEffect(() => {
    if (!leads || !ended) return;
    if (leads === "/") void openLibraryBehind(SETUP_COMPLETE);
    else navigate(leads);
  }, [leads, ended]);
  const off = finish.pending || leads !== undefined;
  const end = (to: string) => void finish.run(() => call<OnboardingSkipOutput>("onboarding_skip"), () => setLeads(to));
  const pinned = settings.status === "ready" && fieldAt(settings.value.fields, "server.mode")?.pinned != null;
  return (
    <>
      {mode !== undefined && inShadow(mode) ? (
        <>
          <p>
            <b>In Active,</b> Bowerbird downloads what is missing, and replaces a file when a better Release turns up.
          </p>
          <p>
            <b>In Shadow,</b> Bowerbird downloads nothing. The Compare page shows its picks beside those of Radarr and Sonarr.
          </p>
          <p className="actions">
            <ButtonPrimary disabled={off || pinned} onClick={() => end(`${SWITCH_PATH}?${FROM_SETUP}`)}>
              {SWITCH_TO_ACTIVE}…
            </ButtonPrimary>
            <ButtonSecondary disabled={off} onClick={() => end("/")}>
              {CONTINUE_IN_SHADOW}
            </ButtonSecondary>
          </p>
        </>
      ) : (
        <p className="actions">
          <ButtonPrimary disabled={off} onClick={() => end("/")}>
            Finish setup and take me to Library
          </ButtonPrimary>
        </p>
      )}
      {finish.error && <ErrorBox error={finish.error} />}
      <MetadataPowered />
    </>
  );
}

/**
 * Each step's setting, read from the operation that serves it; undefined until it is read. `read` once all are, the client aside, which may be slow to answer.
 */
function useStepsDone(
  state: Loaded<OnboardingGetOutput>,
  imported: Loaded<ImportGetOutput>,
  client: ClientState | undefined,
  arr: Arr,
  scanPassed: boolean,
): { done: Record<OnboardingStep, boolean | undefined>; read: boolean } {
  const settings = useSettings();
  const secrets = useSecretList();
  const media = useMediaPaths();
  const waiting = useLoad("library_unmatched:waiting", countListed, importChanged);
  const from = <T, U>(loaded: Loaded<T>, holds: (value: T) => U) => (loaded.status === "ready" ? holds(loaded.value) : undefined);
  const kept = from(settings, ({ values }) => from(secrets, (list) => ARR_SOURCES.some(({ source }) => !!keptConnection(values, list.secrets, source))));
  const given = !!arr.found || !!kept;
  const scanned = from(media, ({ media_paths }) => allScanned(media_paths));
  // Done without a visit.
  const nothingLeft = from(waiting, (rows) => rows === 0);
  const done = {
    import: arr.found ? true : kept === undefined ? undefined : from(imported, (run) => importDone(run, kept)),
    paths: from(state, (onboarding) => onboarding.media_paths > 0),
    scan: from(imported, (run) => scanDone(run, given, scanned, nothingLeft, scanPassed)),
    client: client && client === "ready",
    trackers: from(state, ({ trackers }) => trackers > 0),
  };
  return { done, read: [state, imported, settings, secrets, media, waiting].every(({ status }) => status !== "loading") };
}
