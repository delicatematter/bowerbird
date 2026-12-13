// Type-only imports, so `node --test` runs its test without a bundler.
import type { MediaPathChoice, MediaPathListOutput, MediaPathStatus } from "./types";

/** The server gives no effective methods only to a Media path its probe found read-only. */
export const mediaPathReadOnly = (media_path: MediaPathStatus) => media_path.effective_methods.length === 0;

export type MediaPathOption = { id: string; readOnly: boolean };

export type MediaPathPick = {
  options: MediaPathOption[];
  /** The first writable option; absent when none is. */
  preselected?: string;
  /** Its files are already there, so want_add places the rest there whatever is picked. */
  fixed: boolean;
};

/** The dialog leaves out a Media path holding `film` for a show, and one holding `show` for a film; other Tags do not filter. */
function canHold(media_path: MediaPathStatus, show: boolean): boolean {
  const holds = media_path.holds;
  return holds == null || (holds !== "film" && holds !== "show") || holds === (show ? "show" : "film");
}

/**
 * The Media paths an Add dialog offers for a Title: where title_lookup would place it, then the
 * other holders of its Tags, the default Media path, the rest by name. want_add refuses a
 * read-only one (#773), so the first writable one is preselected.
 */
export function mediaPathPick(choice: MediaPathChoice, listed: MediaPathListOutput, show: boolean): MediaPathPick {
  const fixed = choice.reason === "already_there";
  const rest = Object.keys(listed.media_paths).sort();
  const order = fixed ? [choice.media_path_id] : [choice.media_path_id, ...choice.holders, listed.default_media_path, ...rest];
  const options: MediaPathOption[] = [];
  for (const id of order) {
    const media_path = id == null ? undefined : listed.media_paths[id];
    if (id == null || !media_path || options.some((o) => o.id === id)) continue;
    if (id !== choice.media_path_id && !canHold(media_path, show)) continue;
    options.push({ id, readOnly: mediaPathReadOnly(media_path) });
  }
  return { options, preselected: options.find((o) => !o.readOnly)?.id, fixed };
}
