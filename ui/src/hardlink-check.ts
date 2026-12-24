// What setup's Download client and Trackers step does with the hardlink check. Kept apart from the page so node --test can import it.
import type { MediaPathCheckOutput } from "./types";

export type HardlinkFound = { id: string; path: string; hardlink?: MediaPathCheckOutput["hardlink"]; error?: string | null };

/** Each cause a Media path was refused for, as how to fix it, with the Media paths it holds for. */
export function hardlinkRefusals(found: HardlinkFound[]): { fix: string; mediaPaths: HardlinkFound[] }[] {
  const causes = new Map<string, HardlinkFound[]>();
  for (const one of found) {
    if (one.hardlink?.state !== "refused" || !one.hardlink.reason) continue;
    causes.set(one.hardlink.reason, [...(causes.get(one.hardlink.reason) ?? []), one]);
  }
  return [...causes].map(([fix, mediaPaths]) => ({ fix, mediaPaths }));
}
