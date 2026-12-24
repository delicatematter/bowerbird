// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { ImportGetOutput, OnboardingGetOutput, OnboardingStep } from "./types";

/** Setup's steps; `onboarding_get` sends a person here until they are ended. */
export const ONBOARDING_PATH = "/start";

/** The Shadow Mode step, where Radarr and Sonarr are given. */
export const ARR_STEP_PATH = `${ONBOARDING_PATH}?step=arr`;

export const STEPS = [
  { step: "arr", title: "Shadow Mode" },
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

/** `failed`: the download client is set and does not answer, or the import waits for folders. */
export type StepMark = "done" | "skipped" | "failed";

/** A person is past a step once they went on from it, or while a later one is open, however they got there. It moves the mark alone, never what is still to do. */
export const isPast = (step: Step, open: Step, passed: ReadonlySet<Step>): boolean => passed.has(step) || STEPS.findIndex((one) => one.step === step) < STEPS.findIndex((one) => one.step === open);

/**
 * Done once its setting holds. Skipped when a person is past it without, or setup ended.
 * No mark while `done` is undefined: not read yet.
 */
export function stepMark(done: boolean | undefined, past: boolean): Exclude<StepMark, "failed"> | undefined {
  if (done === undefined) return undefined;
  return done ? "done" : past ? "skipped" : undefined;
}

/** A step gone on from by a save (`finished`) waits for the read that has it, so a read from before the save never marks it Skipped. */
export const awaitSaved = (done: boolean | undefined, finished: boolean): boolean | undefined => done || (finished ? undefined : done);

type Run = Pick<ImportGetOutput, "running" | "unseen" | "finished_at" | "error" | "compared">;

/** Setup's import brings nothing in while a person has a folder to confirm. */
export const importWaits = ({ unseen }: Pick<ImportGetOutput, "unseen">): boolean => unseen.length > 0;

/** Radarr and Sonarr are done once a run finished, or has read both and waits. While one runs it is not known. Runs are forgotten at a restart, what one read whole (`compared.read`) is not. With a Radarr or Sonarr `kept`, Shadow runs it by itself, so until then it is not known, never Skipped. */
export function importDone(run: Run, kept: boolean): boolean | undefined {
  if (importWaits(run)) return true;
  if (run.running) return undefined;
  if (run.error === null && (run.finished_at !== null || run.compared?.read === true)) return true;
  return kept ? undefined : false;
}

/** All of it is in. After a restart only `compared` still says so. */
export const imported = (run: Run): boolean => !importWaits(run) && importDone(run, false) === true;

/** Media paths shows its scans once any is `saved`. Folders that Check just `found` are confirmed first, unless an import has begun. */
export const opensOnScans = (run: Run, saved: number, found: boolean): boolean => saved > 0 && (!found || run.running || importWaits(run) || imported(run));

/** What the import makes of two steps' own answers: a folder to confirm holds the Media paths step, and what is left on disk to import is not known before the import ends. */
export function heldByImport(run: Run, paths: boolean | undefined, nothingLeft: boolean | undefined): { paths?: boolean; import?: boolean } {
  return { paths: paths && !importWaits(run), import: run.running || importWaits(run) ? undefined : nothingLeft };
}

/** Pages stay closed to a person until setup is ended. A state that cannot be read closes none. */
export function closedBySetup(state: Pick<OnboardingGetOutput, "unfinished"> | undefined, to: string): boolean {
  return !!state?.unfinished && to.split(/[?#]/)[0] !== ONBOARDING_PATH;
}
