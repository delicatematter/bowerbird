// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { ClientState, ImportGetOutput, Mode, OnboardingGetOutput, OnboardingStep } from "./types";
import { CLIENT_STATE_WORDS, FOLDERS_TO_CONFIRM, STEP_MARK_WORDS } from "./words.ts";

/** Setup's steps; `onboarding_get` sends a person here until they are ended. */
export const ONBOARDING_PATH = "/start";

export const STEPS = [
  { step: "import", title: "Import" },
  { step: "client", title: "Download client" },
  { step: "paths", title: "Media paths" },
  // Before a Tracker: one added starts a search for everything missing.
  { step: "scan", title: "Scan" },
  { step: "trackers", title: "Trackers" },
  { step: "complete", title: "Complete" },
] as const;
export type Step = (typeof STEPS)[number]["step"];

export const stepPath = (step: Step) => `${ONBOARDING_PATH}?step=${step}`;

/** The steps before the last one, which ends setup. */
export const ASKED = STEPS.map(({ step }) => step).filter((step) => step !== "complete");

export type StepsDone = Partial<Record<OnboardingStep, boolean>>;

/**
 * A step has its setting, or a person went on from it. Going on from any step passes Import too: the steps' line and an
 * address kept from an older build open a later one first.
 */
const settled = (step: OnboardingStep, done: StepsDone, passed: ReadonlySet<Step>) => !!done[step] || (step === "import" ? passed.size > 0 : passed.has(step));

/** The steps Skip passes: with no Media path there is nothing to scan, so Media paths takes Scan with it. */
export const skipped = (step: Step, mediaPaths: number | undefined): Step[] => (step === "paths" && mediaPaths === 0 ? ["paths", "scan"] : [step]);

/** A step as its Next sees it. */
export type StepNow = {
  /** It holds something to confirm, and what it connects is connected. */
  given: boolean;
  /** What decides is still being read or looked at. */
  asking?: boolean;
  /** Something in it is refused, or required and empty: what holds the Save of any form (form-hold.tsx). */
  refused: boolean;
};

/** Whether Next can go on with a step as it stands, by one rule for all of them. Skip never asks. */
export const canGoOn = ({ given, asking = false, refused }: StepNow): boolean => given && !asking && !refused;

/** One thing a step connects: what it answered last, and whether its fields were `edited` since. */
export type Connection = { answer?: { ok: boolean } | "asking"; edited?: boolean };

/** Whether the last Connect succeeded with the values now in the fields. */
export const isConnected = ({ answer, edited = false }: Connection): boolean => !edited && typeof answer === "object" && answer.ok;

/**
 * Import: an app is `connected` here, or nothing is typed over and one is `kept` whose last answer, if any, was no
 * failure. An app is kept only once it connected. `imported`: an import has their items, with neither kept.
 */
export const importGiven = ({ connected, kept, typed, imported }: { connected: boolean; kept: Connection[]; typed: boolean; imported: boolean }): boolean =>
  connected || (!typed && (kept.length > 0 ? kept.some((app) => app.answer === undefined || isConnected(app)) : imported));

type FolderNow = { folder: boolean; overlaps?: string | null; failed?: boolean };

/** Whether a folder can be a Media path. */
export const folderTaken = ({ folder, overlaps }: FolderNow): boolean => folder && !overlaps;

/** Media paths, by its folders' checks; undefined while one is out. A check that got no answer refuses nothing: Next asks again. */
export const pathsNow = (checks: (FolderNow | undefined)[]): StepNow => ({
  given: checks.length > 0,
  asking: checks.some((check) => check === undefined),
  refused: checks.some((check) => check !== undefined && !check.failed && !folderTaken(check)),
});

/** Trackers: each of `own`, saved or not, is connected. Of `theirs`, a Prowlarr and the Trackers read from it, one is enough. */
export const trackersConnected = ({ own, theirs }: { own: Connection[]; theirs: Connection[] }): boolean =>
  own.length + theirs.length > 0 && own.every(isConnected) && (theirs.length === 0 || theirs.some(isConnected));

/** What stands beside Next: the spinner while it applies the step, then the check. */
export type NextMark = "working" | "confirmed";

/**
 * One press of Next: applies what the step holds, and goes on only once that is confirmed, after `seen`. `stands` is
 * false once the step is left, as by Skip: then it neither marks nor goes. `failed` takes what `apply` threw.
 */
export async function pressNext(on: { apply: () => Promise<boolean>; mark: (now?: NextMark) => void; failed: (why?: unknown) => void; seen: () => Promise<unknown>; stands: () => boolean; go: () => void }): Promise<void> {
  on.mark("working");
  on.failed();
  const confirmed = await on.apply().catch((why: unknown) => {
    if (on.stands()) on.failed(why);
    return false;
  });
  if (!on.stands()) return;
  on.mark(confirmed ? "confirmed" : undefined);
  if (!confirmed) return;
  await on.seen();
  if (on.stands()) on.go();
}

/** Reads until `ended`, a while apart; undefined once `stands` is false. */
export async function readUntil<T>(read: () => Promise<T>, ended: (value: T) => boolean, stands: () => boolean, pause: () => Promise<unknown>): Promise<T | undefined> {
  while (stands()) {
    const value = await read();
    if (ended(value)) return value;
    await pause();
  }
  return undefined;
}

/** The first step still to do; the last one once none is. */
export const nextStep = (done: StepsDone, passed: ReadonlySet<Step>): Step => ASKED.find((step) => !settled(step, done, passed)) ?? "complete";

const place = (step: Step) => STEPS.findIndex((one) => one.step === step);

/** Whether a step may be opened: every one before it is done or gone on from, or setup ended. */
export const reachable = (step: Step, done: StepsDone, passed: ReadonlySet<Step>, ended: boolean): boolean => ended || place(step) <= place(nextStep(done, passed));

/**
 * The step to show: the one `?step=` names if it is `reachable`, else the first still to do; once setup ended, the
 * first. `open` is the one shown already. It stays, whatever is read meanwhile, and also when Back or Forward changed
 * the address (`popped`): a sideways swipe while scrolling is a Back.
 */
export function stepAt(query: URLSearchParams, done: StepsDone, passed: ReadonlySet<Step>, ended: boolean, open?: Step, popped = false): Step {
  if (open && popped) return open;
  const named = STEPS.find(({ step }) => step === query.get("step"))?.step;
  if (named && reachable(named, done, passed, ended)) return named;
  return open ?? (ended ? "import" : nextStep(done, passed));
}

/** `failed`: the download client is set and does not answer, or the import waits for folders. */
export type StepMark = "done" | "skipped" | "failed";

/** A person is past a step once they went on from it, or while a later one is open, however they got there. It moves the mark alone, never what is still to do. */
export const isPast = (step: Step, open: Step, passed: ReadonlySet<Step>): boolean => passed.has(step) || place(step) < place(open);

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

type Run = Pick<ImportGetOutput, "running" | "unseen" | "finished_at" | "error" | "compared" | "waits_for_path">;

/** Setup's import brings nothing in while a person has a folder to confirm. */
export const importWaits = ({ unseen }: Pick<ImportGetOutput, "unseen">): boolean => unseen.length > 0;

/** All of it is in. Runs are forgotten at a restart, what one read whole (`compared.read`) is not. */
export const imported = (run: Run): boolean => !importWaits(run) && !run.waits_for_path && !run.running && run.error === null && (run.finished_at !== null || run.compared?.read === true);

/** Import is done once a Radarr or Sonarr is connected or `kept`, or an import has their items. */
export const importDone = (run: Run, given: boolean): boolean => given || run.running || importWaits(run) || run.waits_for_path || imported(run);

/**
 * Whether Scan is done: every scan succeeded, the import is in, and nothing waits or a person went on (`passed`). While
 * the import runs, waits, or is still to come (`given`), what is left on disk is not known. One still to come leaves a
 * step gone on from undone.
 */
export function scanDone(run: Run, given: boolean, scanned: boolean | undefined, nothingLeft: boolean | undefined, passed: boolean): boolean | undefined {
  if (run.running || importWaits(run)) return undefined;
  if ((given || run.waits_for_path) && !imported(run)) return passed ? false : undefined;
  return scanned && (passed || nothingLeft);
}

/** How far a running import is with one app: Radarr's films are read first, then Sonarr's shows. None of one not in it, or not listed yet. */
export function importShare(source: "radarr" | "sonarr", { films, shows, done }: Pick<ImportGetOutput["counts"], "films" | "shows" | "done">): { done: number; of: number } | undefined {
  const of = source === "radarr" ? films : shows;
  return of > 0 ? { done: source === "radarr" ? Math.min(done, films) : Math.max(0, done - films), of } : undefined;
}

/** What a step's check found wrong, which its mark says at once. */
export function stepFailed(step: Step, client: ClientState | undefined, waits: boolean): string | undefined {
  if (step === "scan") return waits ? FOLDERS_TO_CONFIRM : undefined;
  return step === "client" && client && client !== "ready" && client !== "off" ? CLIENT_STATE_WORDS[client] : undefined;
}

/** One step's mark, and its word under the title. */
export function markOf(done: boolean | undefined, past: boolean, failed?: string): { mark?: StepMark; word?: string } {
  if (failed) return { mark: "failed", word: failed };
  const mark = stepMark(done, past);
  return { mark, word: mark === "skipped" ? STEP_MARK_WORDS.skipped : undefined };
}

/**
 * The mode Import leaves setup in; undefined to leave it as it is. Shadow is there to compare with a Radarr or Sonarr:
 * giving the first one turns it on, and going on with none kept turns it off. A mode the environment pins stays, and so
 * does the mode of a setup that ended.
 */
export function modeAfterImport(from: { given: boolean; kept: boolean; shadow: boolean; pinned: boolean; ended: boolean }): Mode | undefined {
  if (from.pinned || from.ended) return undefined;
  if (from.given) return from.shadow || from.kept ? undefined : "shadow";
  return from.shadow && !from.kept ? "active" : undefined;
}

/** Setup is one entry in the browser's history: a step opens in place of the one before, so Back leaves setup. */
export const isStepChange = (from: string, to: string): boolean => from === ONBOARDING_PATH && to.split(/[?#]/)[0] === ONBOARDING_PATH;

/** Pages stay closed to a person until setup is ended. A state that cannot be read closes none. */
export function closedBySetup(state: Pick<OnboardingGetOutput, "unfinished"> | undefined, to: string): boolean {
  return !!state?.unfinished && to.split(/[?#]/)[0] !== ONBOARDING_PATH;
}
