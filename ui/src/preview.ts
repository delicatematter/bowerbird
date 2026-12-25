// What a Tuner save would do (`settings_save` with `plan`), as the Preview dialog states it.
import type { LikelyReplacement, SettingsSaveOutput } from "./types";
import { PREVIEW_WORDS, RULED_OUT_LABEL, countOf } from "./words.ts";

export type PreviewRow = { key: "searches" | "replacements" | "unknown" | "ruled_out"; head: string; figure: string };

type Plan = Pick<SettingsSaveOutput, "searches" | "replacements" | "unknown" | "ruled_out">;

const about = (n: number) => `${PREVIEW_WORDS.about} ${countOf(n, "Title")}`;

/** Whether the save has anything to search for or replace. */
export const startsSomething = ({ searches = 0, ruled_out = 0 }: Plan) => searches > 0 || ruled_out > 0;

/** One row per thing the plan would do or offer, the hardest to undo first; none when there is nothing. */
export function previewRows(plan: Plan): PreviewRow[] {
  const { searches = 0, replacements = [], unknown = 0, ruled_out = 0 } = plan;
  const replaced = new Set(replacements.map((one) => one.title_id)).size;
  const rows: PreviewRow[] = [];
  if (ruled_out > 0) rows.push({ key: "ruled_out", head: RULED_OUT_LABEL, figure: countOf(ruled_out, "download") });
  if (searches > 0) {
    rows.push({ key: "replacements", head: PREVIEW_WORDS.replacements, figure: about(replaced) });
    rows.push({ key: "searches", head: PREVIEW_WORDS.searches, figure: about(searches) });
  }
  if (unknown > 0) rows.push({ key: "unknown", head: PREVIEW_WORDS.unknown, figure: countOf(unknown, "Title") });
  return rows;
}

export type { LikelyReplacement, Plan };
