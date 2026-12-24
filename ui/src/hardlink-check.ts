// What setup's Download client and Trackers step does with the hardlink check. Kept apart from the page so node --test can import it.
import { HARDLINK_LABEL, WARNING_KIND_LABEL } from "./words.ts";
import type { MediaPathCheckOutput } from "./types";

export type HardlinkChecks = Record<string, Pick<MediaPathCheckOutput, "hardlink" | "error"> & { failed?: boolean }>;

const states = (checks: HardlinkChecks) => Object.values(checks).map((check) => check.hardlink?.state);

/** How to fix each cause a Media path was refused for, once each. */
export const hardlinkRefusals = (checks: HardlinkChecks): string[] => [
  ...new Set(Object.values(checks).flatMap(({ hardlink }) => (hardlink?.state === "refused" && hardlink.reason ? [hardlink.reason] : []))),
];

/** Why Check again found no full answer, in one line: the page shows the fix itself. */
export function hardlinkReason(checks: HardlinkChecks): string {
  if (hardlinkRefusals(checks).length > 0) return WARNING_KIND_LABEL.hardlink_refused;
  const unknown = Object.values(checks).find((check) => !check.hardlink || check.hardlink.state === "not_checked");
  return unknown?.hardlink?.reason ?? unknown?.error ?? HARDLINK_LABEL.not_checked;
}

/** Every Media path has an answer, so a save may go on; one refused or not known is shown first. */
export const hardlinksSettled = (checks: HardlinkChecks): boolean => states(checks).every((state) => state === "works" || state === "not_needed");
