// What a folder check came to, as the mark after its field.
import type { Asked } from "./button";
import type { Check } from "./folder-check";
import type { FolderLooked } from "./types";
import { capitalized, FOLDER_REASON, shownError, WILL_BE_COPIED } from "./words.ts";

/** Why nothing can be put in a folder that is there: read-only, or the check failed; `why` is the cause it gave. */
export const folderReason = (reason: keyof typeof FOLDER_REASON, why?: string | null) => (why ? `${FOLDER_REASON[reason]}: ${shownError(why)}` : FOLDER_REASON[reason]);

/** What a Media path at the folder would overlap, as its field takes it. A saved folder overlaps nothing it is already beside. */
export const overlapOf = (check: Check | undefined, saved: boolean) => (saved ? undefined : (check?.overlaps ?? undefined));

/** None while no folder is given. An overlap's cross has no reason: the field says it (rule 60). */
export function folderAsked(folder: string, check: Check | undefined, saved: boolean): Asked | "asking" | undefined {
  if (folder === "") return undefined;
  if (!check) return "asking";
  if (overlapOf(check, saved)) return { ok: false };
  if (check.failed) return { ok: false, reason: folderReason("failed", check.error) };
  if (!check.folder) return { ok: false, reason: check.error ? capitalized(shownError(check.error)) : FOLDER_REASON.missing };
  if (check.found?.read_only) return { ok: false, reason: folderReason("read_only", check.found.denied) };
  if (check.error) return { ok: false, reason: folderReason("failed", check.error) };
  if (check.save_path_unknown && !saved) return { ok: false, reason: folderReason("save_path_unknown", check.save_path_unknown) };
  return { ok: true };
}

/** A download folder's own check, then the copy check. `copied`: whether files would be copied from it, absent until known. */
export function downloadsAsked(folder: string, check: Check | undefined, copied: boolean | undefined): Asked | "asking" | undefined {
  const asked = folderAsked(folder, check, false);
  if (typeof asked !== "object" || !asked.ok) return asked;
  if (copied === undefined) return "asking";
  return copied ? { ok: true, attention: WILL_BE_COPIED } : asked;
}

/** A folder said to be one of Radarr's or Sonarr's. `refused`: Next's answer was no. A cross has no reason: the field says it (rule 60). */
export function lookedAsked(path: string, found: Pick<FolderLooked, "refused"> | undefined, refused: boolean): Asked | "asking" | undefined {
  if (path.trim() === "") return undefined;
  return found ? { ok: !found.refused && !refused } : "asking";
}
