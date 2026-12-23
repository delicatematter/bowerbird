// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { ImportGetOutput, OnboardingGetOutput, OnboardingStep } from "./types";

/** Setup's steps; `onboarding_get` sends a person here until they are ended. */
export const ONBOARDING_PATH = "/start";

/** The Radarr and Sonarr step, reopened from the Library. */
export const ARR_STEP_PATH = `${ONBOARDING_PATH}?step=arr`;

export const STEPS = [
  { step: "arr", title: "Radarr and Sonarr" },
  { step: "profiles", title: "Profiles" },
  { step: "paths", title: "Media paths" },
  { step: "import", title: "Import" },
  // Before a Tracker: one added starts a search for everything missing.
  { step: "missing", title: "Missing" },
  { step: "client", title: "Download client" },
  { step: "tracker", title: "Trackers" },
  { step: "complete", title: "Setup complete" },
] as const;
export type Step = (typeof STEPS)[number]["step"];

export const stepPath = (step: Step) => `${ONBOARDING_PATH}?step=${step}`;

/** The steps before the last one, which ends setup. */
export const ASKED = STEPS.map(({ step }) => step).filter((step) => step !== "complete");

export type StepsDone = Partial<Record<OnboardingStep, boolean>>;

/** A step has its setting, or a person went on from it. Setup needs a Media path, so that step is never passed without. */
const settled = (step: OnboardingStep, done: StepsDone, passed: ReadonlySet<Step>) => !!done[step] || (step !== "paths" && passed.has(step));

/** The first step still to do; the last one once none is. */
export const nextStep = (done: StepsDone, passed: ReadonlySet<Step>): Step => ASKED.find((step) => !settled(step, done, passed)) ?? "complete";

/** The step `?step=` names. With none, or while the last is named too early, the first still to do; once setup ended, the first. */
export function stepAt(query: URLSearchParams, done: StepsDone, passed: ReadonlySet<Step>, ended: boolean): Step {
  const named = STEPS.find(({ step }) => step === query.get("step"))?.step;
  if (named && (named !== "complete" || ended || nextStep(done, passed) === "complete")) return named;
  return ended ? "arr" : nextStep(done, passed);
}

/** `failed`: the download client is set and does not answer. */
export type StepMark = "done" | "skipped" | "failed";

/**
 * Done once its setting holds. Skipped when a person went on without it, or setup ended.
 * No mark while `done` is undefined: not read yet.
 */
export function stepMark(done: boolean | undefined, passed: boolean): Exclude<StepMark, "failed"> | undefined {
  if (done === undefined) return undefined;
  return done ? "done" : passed ? "skipped" : undefined;
}

/** A step gone on from by a save (`finished`) waits for the read that has it, so a read from before the save never marks it Skipped. */
export const awaitSaved = (done: boolean | undefined, finished: boolean): boolean | undefined => done || (finished ? undefined : done);

/** Radarr and Sonarr are done once a run finished. Runs are forgotten at a restart, what one read whole (`compared.read`) is not. With a Radarr or Sonarr `kept`, Shadow runs it by itself, so until then it is not known, never Skipped. */
export function importDone(run: Pick<ImportGetOutput, "finished_at" | "error" | "compared">, kept: boolean): boolean | undefined {
  if (run.error === null && (run.finished_at !== null || run.compared?.read === true)) return true;
  return kept ? undefined : false;
}

/** Pages stay closed to a person until setup is ended. A state that cannot be read closes none. */
export function closedBySetup(state: Pick<OnboardingGetOutput, "unfinished"> | undefined, to: string): boolean {
  return !!state?.unfinished && to.split(/[?#]/)[0] !== ONBOARDING_PATH;
}
