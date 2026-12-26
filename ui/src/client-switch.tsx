// Asked before a save that leaves downloads in progress behind in another download client, or at its old address.
import { useState, type ReactNode } from "react";
import { Confirm } from "./confirm";
import type { SettingsDraft } from "./draft";
import { switchWords } from "./download-client";
import { Modal } from "./modal";
import type { SettingsSaveOutput } from "./types";

type Asking = ReturnType<typeof switchWords> & { answer: (go: boolean) => void };

/** `ask` for a DraftProvider, and the dialog, drawn beside it. `saved`: the settings as saved. */
export function useClientSwitch(saved: unknown): { ask: (planned: SettingsSaveOutput, edits: SettingsDraft) => Promise<boolean> | undefined; dialog: ReactNode } {
  const [asking, setAsking] = useState<Asking>();
  const ask = (planned: SettingsSaveOutput, edits: SettingsDraft) => {
    const count = planned.queued_again ?? 0;
    if (count === 0) return undefined;
    return new Promise<boolean>((answer) => setAsking({ ...switchWords(saved, edits, count), answer }));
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
      <Confirm action={asking.action} back="Cancel" onConfirm={() => close(true)} onBack={() => close(false)} as="div" />
    </Modal>
  );
  return { ask, dialog };
}
