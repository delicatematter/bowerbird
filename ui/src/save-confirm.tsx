// The confirm asked before a page's Save, drawn beside its DraftProvider.
import { useState, type ReactNode } from "react";
import { ConfirmDialog, type Confirm } from "./confirm";
import type { SettingsDraft } from "./draft";
import type { SettingsSaveOutput } from "./types";

/** `ask` for a DraftProvider, and the dialog. `wordsOf`: what the dialog says of a planned save; undefined asks nothing. */
export function useSaveConfirm(wordsOf: (planned: SettingsSaveOutput, edits: SettingsDraft) => Confirm | undefined): { ask: (planned: SettingsSaveOutput, edits: SettingsDraft) => Promise<boolean> | undefined; dialog: ReactNode } {
  const [asking, setAsking] = useState<Confirm & { answer: (go: boolean) => void }>();
  const ask = (planned: SettingsSaveOutput, edits: SettingsDraft) => {
    const words = wordsOf(planned, edits);
    return words && new Promise<boolean>((answer) => setAsking({ ...words, answer }));
  };
  const close = (go: boolean) => {
    asking?.answer(go);
    setAsking(undefined);
  };
  return { ask, dialog: asking && <ConfirmDialog {...asking} onConfirm={() => close(true)} onClose={() => close(false)} /> };
}
