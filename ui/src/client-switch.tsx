// Asked before a save that chooses another download client, or gives it another address, while downloads are in progress in the one before.
import { switchWords } from "./download-client";
import { useSaveConfirm } from "./save-confirm";
import { useMode } from "./use-mode";

/** `saved`: the settings as saved. */
export function useClientSwitch(saved: unknown) {
  const shadow = useMode() === "shadow";
  return useSaveConfirm(({ left_behind: left = [] }, edits) => (left.length === 0 ? undefined : switchWords(saved, edits, left, shadow)));
}
