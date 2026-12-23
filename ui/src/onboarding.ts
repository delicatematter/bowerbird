// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { ImportGetOutput, OnboardingGetOutput, WarningListOutput } from "./types";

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
  { step: "agent", title: "Agent" },
] as const;
export type Step = (typeof STEPS)[number]["step"];

/** The step `?step=` names, the first when it names none: any step opens at any time. */
export function stepAt(query: URLSearchParams): number {
  return Math.max(
    0,
    STEPS.findIndex((s) => s.step === query.get("step")),
  );
}

export type StepMark = "done" | "skipped";

/**
 * Done once its setting holds, the open one too. Skipped when the person passed it without: a later step was opened
 * (`furthest`), or onboarding was skipped.
 * No mark while `done` is undefined: not read yet.
 */
export function stepMark(index: number, at: number, furthest: number, done: (boolean | undefined)[], skipped = false): StepMark | undefined {
  if (done[index]) return "done";
  if (index === at || done[index] === undefined) return undefined;
  return index < furthest || skipped ? "skipped" : undefined;
}

/** A step gone on from by a save (`finished`) waits for the read that has it, so a read from before the save never marks it Skipped. */
export function awaitSaved(done: Record<Step, boolean | undefined>, finished: ReadonlySet<Step>): (boolean | undefined)[] {
  return STEPS.map(({ step }) => done[step] || (finished.has(step) ? undefined : done[step]));
}

/** Radarr and Sonarr are done once a run finished. Runs are forgotten at a restart, what one read whole (`compared.read`) is not. With a Radarr or Sonarr `kept`, Shadow runs it by itself, so until then it is not known, never Skipped. */
export function importDone(run: Pick<ImportGetOutput, "finished_at" | "error" | "compared">, kept: boolean): boolean | undefined {
  if (run.error === null && (run.finished_at !== null || run.compared?.read === true)) return true;
  return kept ? undefined : false;
}

const FURTHEST = "bowerbird.onboarding_step";

/** The furthest step opened in this browser tab, `at` counted; a reload or a look at another page keeps it. */
export function furthestStep(at: number, kept: Pick<Storage, "getItem" | "setItem"> = sessionStorage): number {
  const furthest = Math.max(at, Number(kept.getItem(FURTHEST)) || 0);
  kept.setItem(FURTHEST, String(furthest));
  return furthest;
}

/** Only the home page sends a person to onboarding, so every other page stays reachable. */
export function opensOnboarding(state: OnboardingGetOutput, path: string): boolean {
  return state.unfinished && path === "/";
}

/** What Settings counts: in setup, not the download client's Warning while none is set, as its step line shows that (#3322). */
export function countedWarnings({ total, items }: { total: number; items: Pick<WarningListOutput["items"][number], "client">[] }, path: string): number {
  return path === ONBOARDING_PATH ? total - items.filter((warning) => warning.client === "off").length : total;
}
