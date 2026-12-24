import { useEffect, useState, type ReactNode } from "react";
import { call } from "../api";
import { MetadataPowered } from "../attribution";
import { ButtonPrimary } from "../button";
import { Checkbox } from "../checkbox";
import { ErrorBox, Loading, toOperationError, type Loaded, useAction, useChoices, useLoad, useMediaPaths } from "../common";
import { keptConnection } from "../compare-connection";
import { useSecretList } from "../fields";
import { GoActive } from "../go-active";
import { IMPORTABLE } from "../import-rows";
import { importChanged } from "../import-screen";
import type { LiveMessage } from "../live";
import { inShadow } from "../nav";
import { say } from "../notice";
import { ASKED, STEPS, awaitSaved, importDone, importWaits, isPast, markOf, nextStep, passedWith, scanDone, stepAt, stepFailed, stepPath, toolsDone, type Step } from "../onboarding";
import { ListHead, PageHead } from "../page-head";
import { navigate, redirect, useCarried, useLocation } from "../router";
import { NO_ARR, allScanned, arrInput, carriesArr, foldersPlaced, foldersWithout, type Arr } from "../setup-arr";
import { SetupSteps, type SetupStep } from "../setup-steps";
import type { ClientState, ImportGetOutput, LibraryUnmatchedOutput, Mode, OnboardingGetOutput, OnboardingSkipOutput, OnboardingStep, OperationError } from "../types";
import { SKIPPED_LABEL } from "../words";
import { ClientAndTrackersStep } from "./ClientAndTrackersStep";
import { useClientState } from "./Downloads";
import { ARR_SOURCES, ImportStep, importRunChanged, loadImport } from "./ImportStep";
import { MediaPathsStep } from "./MediaPathsStep";
import { ScanStep } from "./ScanStep";
import { fieldAt, useSettings } from "./SettingsBlocks";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

export function Onboarding({ mode }: { mode?: Mode }) {
  const { query } = useLocation();
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  // Kept while the steps after Import are open: they fill in the Media paths and import again.
  const [arr, setArr] = useState<Arr>(NO_ARR);
  const bringing = useBringIn();
  // The names just saved: the Scan step waits for their scans.
  const [names, setNames] = useState<string[]>([]);
  const ended = state.status === "ready" && !state.value.unfinished;
  // Gone on from here, before the read that says so.
  const [left, setLeft] = useState<ReadonlySet<Step>>(new Set());
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const waits = imported.status === "ready" && importWaits(imported.value);
  const passed = passedWith(new Set([...left, ...(state.status === "ready" ? state.value.passed : [])]), waits);
  const { done, half, given, read: known } = useStepsDone(state, imported, client, arr);
  useCarried(carriesArr(arr, !!done.paths));
  const step = stepAt(query, done, passed, ended);
  const title = STEPS.find((one) => one.step === step)?.title ?? "";
  // Named in the address, so a setting read or saved while the step is open never moves the page to another.
  const named = query.get("step") === step;
  // Until every answer is read, the first step still to do is not known.
  const opens = named || known;
  useEffect(() => {
    if (opens && !named) redirect(stepPath(step));
  }, [opens, named, step]);
  const leaving = useAction();
  /** Records the step as gone on from, then opens `next`, or after the last asked step the first one still to do. */
  const pass = (next?: Step, before?: () => Promise<unknown>, then?: () => void) =>
    void leaving.run(
      async () => {
        await before?.();
        if (!ended && !passed.has(step)) await call<OnboardingSkipOutput>("onboarding_skip", { step });
      },
      () => {
        const now = new Set(passed).add(step);
        setLeft(now);
        then?.();
        navigate(stepPath(next ?? nextStep(done, now)));
      },
    );
  const [finished, setFinished] = useState<ReadonlySet<Step>>(new Set());
  const saved = (next?: Step) => {
    setFinished((now) => new Set(now).add(step));
    pass(next);
  };
  // Once read as done it answers for itself: a Tracker removed later reads No Trackers.
  const read = ASKED.filter((one) => finished.has(one) && done[one]);
  if (read.length > 0) setFinished(new Set([...finished].filter((one) => !read.some((of) => of === one))));
  /** A step's Skip. `answer` is what stays as it is, as the step shows it; `before` is done first. */
  const skip = (answer?: string, before?: () => Promise<unknown>): ReactNode => (
    <button
      type="button"
      disabled={leaving.pending}
      onClick={() => pass(STEPS[STEPS.findIndex((one) => one.step === step) + 1]?.step, before, () => say({ word: SKIPPED_LABEL, name: title, to: stepPath(step), answer }))}
    >
      Skip
    </button>
  );
  if (!opens) return <Loading />;
  const open = ended || nextStep(done, passed) === "complete";
  const steps = STEPS.map(({ step: one, title: name }): SetupStep => {
    const to = stepPath(one);
    if (one === "complete") return { title: name, to, closed: !open };
    const past = isPast(one, step, passed) || (state.status === "ready" && state.value.skipped);
    return { title: name, to, ...markOf(awaitSaved(done[one], finished.has(one)), past, stepFailed(one, client, waits), one === "client_and_trackers" ? half : undefined) };
  });
  return (
    <section className="onboarding">
      <SetupSteps steps={steps} current={stepPath(step)} />
      <PageHead title={title} />
      {step === "import" && <ImportStep mode={mode} ended={ended} arr={arr} onArr={setArr} onNext={() => saved("paths")} skip={(before) => skip(undefined, before)} />}
      {step === "paths" && (
        <MediaPathsStep
          arr={arr}
          onSaved={async (added, folders) => {
            setNames(added);
            if (folders) {
              const confirmed = { ...arr, folders };
              setArr(confirmed);
              await bringing.run(confirmed);
            }
            saved("scan");
          }}
        />
      )}
      {step === "scan" && (
        <ScanStep
          names={names}
          given={given}
          onRemoved={(id) => {
            setNames((now) => now.filter((name) => name !== id));
            setArr((now) => ({ ...now, folders: foldersWithout(now.folders, id) }));
          }}
          onPlaced={(placed, paths) => setArr((now) => ({ ...now, folders: foldersPlaced(now.folders, placed, paths) }))}
          error={bringing.error}
          onImport={arr.found && (() => bringing.run(arr))}
          onNext={() => saved("client_and_trackers")}
          onBack={() => navigate(stepPath("paths"))}
        />
      )}
      {step === "client_and_trackers" && <ClientAndTrackersStep shown={shown} onNext={() => pass()} skip={skip} />}
      {step === "complete" && <CompleteStep mode={mode} ended={ended} />}
      {leaving.error && <ErrorBox error={leaving.error} />}
    </section>
  );
}

/** Starts the import with the addresses, keys and what was confirmed; `error` is why the last one did not start. */
function useBringIn() {
  const choices = useChoices();
  const [error, setError] = useState<OperationError>();
  const run = async (from: Arr) => {
    setError(undefined);
    if (choices.status !== "ready") return setError(choices.status === "failed" ? choices.error : undefined);
    await call("import_run", arrInput(from, choices.value.new_want_profile_id)).catch((failed: unknown) => setError(toOperationError(failed)));
  };
  return { error, run };
}

/** The one way to end setup, which opens the other pages. */
function CompleteStep({ mode, ended }: { mode?: Mode; ended: boolean }) {
  const finish = useAction();
  const [finishing, setFinishing] = useState(false);
  // The Library only once `onboarding_get` reads it ended: before that every page but setup is closed.
  useEffect(() => {
    if (finishing && ended) navigate("/");
  }, [finishing, ended]);
  return (
    <>
      {mode !== undefined && inShadow(mode) && <ShadowOn />}
      <p className="actions">
        <ButtonPrimary disabled={finish.pending || finishing} onClick={() => void finish.run(() => call<OnboardingSkipOutput>("onboarding_skip"), () => setFinishing(true))}>
          Finish setup and take me to Library
        </ButtonPrimary>
      </p>
      {finish.error && <ErrorBox error={finish.error} />}
      <MetadataPowered />
    </>
  );
}

/** What Shadow Mode does and when to turn it off, with the switch that asks first (Go Active). */
function ShadowOn() {
  const settings = useSettings();
  const [going, setGoing] = useState(false);
  const pinned = settings.status === "ready" && fieldAt(settings.value.fields, "server.mode")?.pinned != null;
  return (
    <>
      <ListHead title="Shadow Mode" />
      <p>
        Shadow Mode is on: Bowerbird picks Releases and downloads nothing. Keep it on for a day, and see on the Compare page where its picks differ from those of Radarr and Sonarr. Turn it off here, or later on the Compare page.
      </p>
      <p>
        <label className="check">
          <Checkbox type="switch" on label="Shadow Mode" disabled={pinned} onChange={() => setGoing(true)} /> Shadow Mode
        </label>
      </p>
      {going && <GoActive onClose={() => setGoing(false)} />}
    </>
  );
}

/**
 * Each step's setting, read from the operation that serves it; undefined until it is read. `half` is what the last asked
 * step lacks, `given` that a Radarr or Sonarr is set. `read` once all are, the client aside, which may be slow to answer.
 */
function useStepsDone(
  state: Loaded<OnboardingGetOutput>,
  imported: Loaded<ImportGetOutput>,
  client: ClientState | undefined,
  arr: Arr,
): { done: Record<OnboardingStep, boolean | undefined>; half?: string; given: boolean; read: boolean } {
  const settings = useSettings();
  const secrets = useSecretList();
  const media = useMediaPaths();
  const waiting = useLoad("library_unmatched:waiting", () => call<LibraryUnmatchedOutput>("library_unmatched", { reasons: [...IMPORTABLE], limit: 1 }), importChanged);
  const from = <T, U>(loaded: Loaded<T>, holds: (value: T) => U) => (loaded.status === "ready" ? holds(loaded.value) : undefined);
  const kept = from(settings, ({ values }) => from(secrets, (list) => ARR_SOURCES.some(({ source }) => !!keptConnection(values, list.secrets, source))));
  const given = !!arr.found || !!kept;
  const tools = toolsDone(client, from(state, ({ trackers }) => trackers));
  // Nothing waits once every scan succeeded: Done without a visit.
  const nothingLeft = from(media, ({ media_paths }) => (allScanned(media_paths) ? from(waiting, ({ total }) => total === 0) : false));
  const done = {
    import: arr.found ? true : kept === undefined ? undefined : from(imported, (run) => importDone(run, kept)),
    paths: from(state, (onboarding) => onboarding.media_paths > 0),
    scan: from(imported, (run) => scanDone(run, given, nothingLeft)),
    client_and_trackers: tools.done,
  };
  return { done, half: tools.word, given, read: [state, imported, settings, secrets, media, waiting].every(({ status }) => status !== "loading") };
}
