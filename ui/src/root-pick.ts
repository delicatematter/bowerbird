// Type-only imports, so `node --test` runs its test without a bundler.
import type { RootChoice, RootListOutput, RootStatus } from "./types";

/** The server gives no effective methods only to a Root its probe found read-only. */
export const rootReadOnly = (root: RootStatus) => root.effective_methods.length === 0;

export type RootOption = { id: string; readOnly: boolean };

export type RootPick = {
  options: RootOption[];
  /** The first writable option; absent when none is. */
  preselected?: string;
  /** Its files are already there, so want_add places the rest there whatever is picked. */
  fixed: boolean;
};

/** The dialog leaves out a Root holding `film` for a show, and one holding `show` for a film; other Tags do not filter. */
function canHold(root: RootStatus, show: boolean): boolean {
  const holds = root.holds;
  return holds == null || (holds !== "film" && holds !== "show") || holds === (show ? "show" : "film");
}

/**
 * The Roots an Add dialog offers for a Title: where title_lookup would place it, then the
 * other holders of its Tags, the default Root, the rest by name. want_add refuses a
 * read-only one (#773), so the first writable one is preselected.
 */
export function rootPick(choice: RootChoice, listed: RootListOutput, show: boolean): RootPick {
  const fixed = choice.reason === "already_there";
  const rest = Object.keys(listed.roots).sort();
  const order = fixed ? [choice.root_id] : [choice.root_id, ...choice.holders, listed.default_root, ...rest];
  const options: RootOption[] = [];
  for (const id of order) {
    const root = id == null ? undefined : listed.roots[id];
    if (id == null || !root || options.some((o) => o.id === id)) continue;
    if (id !== choice.root_id && !canHold(root, show)) continue;
    options.push({ id, readOnly: rootReadOnly(root) });
  }
  return { options, preselected: options.find((o) => !o.readOnly)?.id, fixed };
}
