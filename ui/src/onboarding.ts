// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { ClientState, ImportGetOutput, Mode, OnboardingGetOutput, OnboardingStep } from "./types";
import { CLIENT_STATE_WORDS, FOLDERS_TO_CONFIRM, STEP_MARK_WORDS } from "./words.ts";

/** Setup's steps; `onboarding_get` sends a person here until they are ended. */
export const ONBOARDING_PATH = "/start";

export const STEPS = [
  { step: "import", title: "Import" },
  { step: "paths", title: "Media paths" },
  // Before a Tracker: one added starts a search for everything missing.
  { step: "scan", title: "Scan" },
  { step: "client_and_trackers", title: "Download client and Trackers" },
  { step: "complete", title: "Complete" },
] as const;
export type Step = (typeof STEPS)[number]["step"];

export const stepPath = (step: Step) => `${ONBOARDING_PATH}?step=${step}`;

/** The steps before the last one, which ends setup. */
export const ASKED = STEPS.map(({ step }) => step).filter((step) => step !== "complete");

export type StepsDone = Partial<Record<OnboardingStep, boolean>>;

/**
 * A step has its setting, or a person went on from it. Setup needs a Media path, so that step is never passed without.
 * Going on from any step passes Import too: the steps' line and an address kept from an older build open a later one first.
 */
const settled = (step: OnboardingStep, done: StepsDone, passed: ReadonlySet<Step>) => !!done[step] || (step === "import" ? passed.size > 0 : step !== "paths" && passed.has(step));

/** The first step still to do; the last one once none is. */
export const nextStep = (done: StepsDone, passed: ReadonlySet<Step>): Step => ASKED.find((step) => !settled(step, done, passed)) ?? "complete";

/** The step `?step=` names. With none, or while the last is named too early, the first still to do; once setup ended, the first. */
export function stepAt(query: URLSearchParams, done: StepsDone, passed: ReadonlySet<Step>, ended: boolean): Step {
  const named = STEPS.find(({ step }) => step === query.get("step"))?.step;
  if (named && (named !== "complete" || ended || nextStep(done, passed) === "complete")) return named;
  return ended ? "import" : nextStep(done, passed);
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

/** All of it is in. Runs are forgotten at a restart, what one read whole (`compared.read`) is not. */
export const imported = (run: Run): boolean => !importWaits(run) && !run.running && run.error === null && (run.finished_at !== null || run.compared?.read === true);

/** Import is done once Check read a Radarr or Sonarr, one is `kept`, or an import has their items. */
export const importDone = (run: Run, given: boolean): boolean => given || run.running || importWaits(run) || imported(run);

/**
 * What the import makes of the Scan step's own answer. While it runs, waits, or is still to come (`given`), what is
 * left on disk is not known.
 */
export const scanDone = (run: Run, given: boolean, nothingLeft: boolean | undefined): boolean | undefined =>
  run.running || importWaits(run) || (given && !imported(run)) ? undefined : nothingLeft;

/** Folders to confirm hold the Scan step, gone on from or not. */
export const passedWith = (passed: ReadonlySet<Step>, waits: boolean): ReadonlySet<Step> => (waits ? new Set([...passed].filter((step) => step !== "scan")) : passed);

/** The download client and the Trackers, each on its own: done with both. `word`: what a person past the step left out. */
export function toolsDone(client: ClientState | undefined, trackers: number | undefined): { done?: boolean; word?: string } {
  if (client === undefined || trackers === undefined) return {};
  if (client === "off") return { done: false, word: trackers > 0 ? "No download client" : undefined };
  return trackers > 0 ? { done: client === "ready" } : { done: false, word: "No Trackers" };
}

/** What a step's check found wrong, which its mark says at once. */
export function stepFailed(step: Step, client: ClientState | undefined, waits: boolean): string | undefined {
  if (step === "scan") return waits ? FOLDERS_TO_CONFIRM : undefined;
  return step === "client_and_trackers" && client && client !== "ready" && client !== "off" ? CLIENT_STATE_WORDS[client] : undefined;
}

/** One step's mark, and its word under the title. */
export function markOf(done: boolean | undefined, past: boolean, failed?: string, half?: string): { mark?: StepMark; word?: string } {
  if (failed) return { mark: "failed", word: failed };
  const mark = stepMark(done, past);
  return { mark, word: mark === "skipped" ? (half ?? STEP_MARK_WORDS.skipped) : undefined };
}

/**
 * The mode Import leaves setup in; undefined to leave it as it is. Shadow is there to compare with a Radarr or Sonarr:
 * giving the first one turns it on, and going on without turns it off. A mode the environment pins stays, and so does
 * the mode of a setup that ended.
 */
export function modeAfterImport(from: { given: boolean; kept: boolean; shadow: boolean; pinned: boolean; ended: boolean }): Mode | undefined {
  if (from.pinned || from.ended) return undefined;
  if (from.given) return from.shadow || from.kept ? undefined : "shadow";
  return from.shadow ? "active" : undefined;
}

/** Pages stay closed to a person until setup is ended. A state that cannot be read closes none. */
export function closedBySetup(state: Pick<OnboardingGetOutput, "unfinished"> | undefined, to: string): boolean {
  return !!state?.unfinished && to.split(/[?#]/)[0] !== ONBOARDING_PATH;
}
