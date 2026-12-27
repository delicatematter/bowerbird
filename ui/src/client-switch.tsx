// Asked before a save that chooses another download client, or gives it another address, while downloads are in progress in the one before.
import { useState, type ReactNode } from "react";
import { Confirm } from "./confirm";
import type { SettingsDraft } from "./draft";
import { switchWords } from "./download-client";
import { Modal } from "./modal";
import type { SettingsSaveOutput } from "./types";
import { useMode } from "./use-mode";

type Asking = ReturnType<typeof switchWords> & { answer: (go: boolean) => void };

/** `ask` for a DraftProvider, and the dialog, drawn beside it. `saved`: the settings as saved. */
export function useClientSwitch(saved: unknown): { ask: (planned: SettingsSaveOutput, edits: SettingsDraft) => Promise<boolean> | undefined; dialog: ReactNode } {
  const [asking, setAsking] = useState<Asking>();
  const shadow = useMode() === "shadow";
  const ask = (planned: SettingsSaveOutput, edits: SettingsDraft) => {
    const left = planned.left_behind ?? [];
    if (left.length === 0) return undefined;
    return new Promise<boolean>((answer) => setAsking({ ...switchWords(saved, edits, left, shadow), answer }));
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
