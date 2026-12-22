// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { OnboardingGetOutput } from "./types";

/** Media paths, the Profiles, a Tracker, an import from Radarr and Sonarr, the download client, the first scan, then an agent; `onboarding_get` sends a person here until a Media path exists. */
export const ONBOARDING_PATH = "/start";

/** The import step, reopened from the Library. */
export const IMPORT_STEP_PATH = `${ONBOARDING_PATH}?step=import`;

export const STEPS = [
  { step: "paths", title: "Media paths" },
  { step: "profiles", title: "Profiles" },
  { step: "tracker", title: "Tracker" },
  { step: "import", title: "Import" },
  { step: "client", title: "Download client" },
  { step: "scan", title: "First scan" },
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

/** Done once its setting holds, whichever step is open, the open one too; skipped when passed over without it, or once onboarding was skipped. */
export function stepMark(index: number, at: number, done: boolean, skipped = false): StepMark | undefined {
  if (done) return "done";
  if (index === at) return undefined;
  return index < at || skipped ? "skipped" : undefined;
}

/** Only the home page sends a person to onboarding, so every other page stays reachable. */
export function opensOnboarding(state: OnboardingGetOutput, path: string): boolean {
  return state.unfinished && path === "/";
}
