// Asked before a save that chooses another download client, or gives it another address, while downloads are in progress.
import { useState, type ReactNode } from "react";
import { ConfirmDialog, type Confirm } from "./confirm";
import type { SettingsDraft } from "./draft";
import { switchWords } from "./download-client";
import type { SettingsSaveOutput } from "./types";

/** `ask` for a DraftProvider, and the dialog, drawn beside it. `saved`: the settings as saved. */
export function useClientSwitch(saved: unknown): { ask: (planned: SettingsSaveOutput, edits: SettingsDraft) => Promise<boolean> | undefined; dialog: ReactNode } {
  const [asking, setAsking] = useState<Confirm & { answer: (go: boolean) => void }>();
  const ask = ({ lost_downloads: lost = 0 }: SettingsSaveOutput, edits: SettingsDraft) =>
    lost === 0 ? undefined : new Promise<boolean>((answer) => setAsking({ ...switchWords(saved, edits, lost), answer }));
  const close = (go: boolean) => {
    asking?.answer(go);
    setAsking(undefined);
  };
  return { ask, dialog: asking && <ConfirmDialog {...asking} onConfirm={() => close(true)} onClose={() => close(false)} /> };
}
