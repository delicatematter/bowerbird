// A small dialog asked before a page's Save, drawn beside its DraftProvider.
import { useState, type ReactNode } from "react";
import { Confirm } from "./confirm";
import type { SettingsDraft } from "./draft";
import { Modal } from "./modal";
import type { SettingsSaveOutput } from "./types";

/** `removes`: the save deletes something, so its button is red. */
export type SaveWords = { title: string; text: string; action: string; removes: boolean };

/** `ask` for a DraftProvider, and the dialog. `wordsOf`: what the dialog says of a planned save; undefined asks nothing. */
export function useSaveConfirm(wordsOf: (planned: SettingsSaveOutput, edits: SettingsDraft) => SaveWords | undefined): { ask: (planned: SettingsSaveOutput, edits: SettingsDraft) => Promise<boolean> | undefined; dialog: ReactNode } {
  const [asking, setAsking] = useState<SaveWords & { answer: (go: boolean) => void }>();
  const ask = (planned: SettingsSaveOutput, edits: SettingsDraft) => {
    const words = wordsOf(planned, edits);
    return words && new Promise<boolean>((answer) => setAsking({ ...words, answer }));
  };
  const close = (go: boolean) => {
    asking?.answer(go);
    setAsking(undefined);
  };
  const dialog = asking && (
    <Modal label={asking.title} className="delete-dialog" onClose={() => close(false)}>
      <div className="dialog-head">
        <h2>{asking.title}</h2>
      </div>
      <p>{asking.text}</p>
      <Confirm action={asking.action} harmless={!asking.removes} back="Cancel" onConfirm={() => close(true)} onBack={() => close(false)} as="div" />
    </Modal>
  );
  return { ask, dialog };
}
