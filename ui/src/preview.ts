// What a save would do (`settings_save` with `plan`), as the Preview dialog states it.
import type { LikelyReplacement, SettingsSaveInput, SettingsSaveOutput } from "./types";
import { PREVIEW_WORDS, RULED_OUT_LABEL, countOf } from "./words.ts";

export type PreviewRow = { key: "searches" | "replacements" | "unknown" | "ruled_out" | "scans"; head: string; figure: string };

type Plan = Pick<SettingsSaveOutput, "searches" | "replacements" | "unknown" | "ruled_out" | "scans">;

/** Changing one of these can judge many Titles anew, or have a Media path scanned. */
const JUDGED_BY = /^(engine\.(languages|upgrade_language_when_done)|scoring\.(?!wait_for_better$).+)$/;
const JUDGED_KINDS = ["profile", "tracker", "library"];

/** Whether a save may start work, so the server is asked first. */
export const mayStartWork = ({ values = {}, reset = [], config = [] }: SettingsSaveInput): boolean =>
  config.some((change) => JUDGED_KINDS.includes(change.kind)) || [...Object.keys(values), ...reset].some((key) => JUDGED_BY.test(key));

/** Whether the save itself starts something. A search of the Library is asked for on its own, after it. */
export const startsWork = ({ ruled_out = 0, scans = 0 }: Plan): boolean => ruled_out > 0 || scans > 0;

const about = (n: number) => `${PREVIEW_WORDS.about} ${n}`;

/** One row per thing the plan would do or offer; none when there is nothing. */
export function previewRows(plan: Plan): PreviewRow[] {
  const { searches = 0, replacements = [], unknown = 0, ruled_out = 0, scans = 0 } = plan;
  const rows: PreviewRow[] = [];
  if (searches > 0) {
    rows.push({ key: "searches", head: PREVIEW_WORDS.searches, figure: about(searches) });
    rows.push({ key: "replacements", head: PREVIEW_WORDS.replacements, figure: about(replacements.length) });
  }
  if (unknown > 0) rows.push({ key: "unknown", head: PREVIEW_WORDS.unknown, figure: countOf(unknown, "Title") });
  if (ruled_out > 0) rows.push({ key: "ruled_out", head: RULED_OUT_LABEL, figure: countOf(ruled_out, "download") });
  if (scans > 0) rows.push({ key: "scans", head: PREVIEW_WORDS.scans, figure: countOf(scans, "Media path") });
  return rows;
}

export type { LikelyReplacement, Plan };
