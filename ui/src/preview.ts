// What a save would start (`settings_save` with `plan`), as the Preview dialog states it.
import type { SettingsSaveInput, SettingsSaveOutput } from "./types";
import { PREVIEW_WORDS, RULED_OUT_LABEL, countOf } from "./words.ts";

export type PreviewRow = { key: "searches" | "replacements" | "ruled_out" | "scans"; head: string; figure: string };

/** Changing one of these can start work on many Titles: the numbers and languages Releases are judged by. */
const JUDGED_BY = /^(engine\.(languages|upgrade_language_when_done)|scoring\.(?!wait_for_better$).+)$/;
const JUDGED_KINDS = ["profile", "tracker", "library"];

/** Whether a save may start work on many Titles, so the server is asked first. */
export const mayStartWork = ({ values = {}, reset = [], config = [] }: SettingsSaveInput): boolean =>
  config.some((change) => JUDGED_KINDS.includes(change.kind)) || [...Object.keys(values), ...reset].some((key) => JUDGED_BY.test(key));

/** An estimate, to two digits: `about 510`. */
const about = (n: number) => `${PREVIEW_WORDS.about} ${Number(n.toPrecision(2))}`;

/** One row per thing the plan would start; none when it starts nothing. */
export function previewRows(plan: Pick<SettingsSaveOutput, "searches" | "replacements" | "ruled_out" | "scans">): PreviewRow[] {
  const { searches = 0, replacements = 0, ruled_out = 0, scans = 0 } = plan;
  const rows: PreviewRow[] = [];
  if (searches > 0) {
    rows.push({ key: "searches", head: PREVIEW_WORDS.searches, figure: about(searches) });
    rows.push({ key: "replacements", head: PREVIEW_WORDS.replacements, figure: about(replacements) });
  }
  if (ruled_out > 0) rows.push({ key: "ruled_out", head: RULED_OUT_LABEL, figure: countOf(ruled_out, "download") });
  if (scans > 0) rows.push({ key: "scans", head: PREVIEW_WORDS.scans, figure: countOf(scans, "Media path") });
  return rows;
}
