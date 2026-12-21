// Preview: what a save will start, asked before it is saved. The server estimates it from what is stored.
import { useEffect, useState } from "react";
import { ActionList } from "./action-list";
import { call, type OperationError } from "./api";
import { ErrorBox, toOperationError } from "./common";
import { Help } from "./help";
import { Modal } from "./modal";
import { mayStartWork, previewRows, type PreviewRow } from "./preview";
import type { SettingsSaveInput, SettingsSaveOutput } from "./types";
import { PREVIEW_WORDS } from "./words";

/** A save whose plan answers sooner than this and starts nothing shows no dialog. */
const QUICK_MS = 300;

/** The one Preview open: its rows, once known, and the person's answer. */
type Asked = { rows?: PreviewRow[]; error?: OperationError; answer: (go: boolean) => void };

/** Unset while the app's frame is not drawn, as in Onboarding: a save then goes on unasked. */
let show: ((asked: Asked | undefined) => void) | undefined;

/**
 * Whether to go on with a save: at once when it starts nothing, else what the person answers in Preview. `atOnce` opens
 * it on the press, still calculating. A refused save goes on, to be refused at its fields; a failed plan shows why.
 */
export function previewed(input: SettingsSaveInput, atOnce?: boolean): Promise<boolean> {
  const open = show;
  if (!open || !mayStartWork(input)) return Promise.resolve(true);
  return new Promise((resolve) => {
    let answered = false;
    const answer = (go: boolean) => {
      answered = true;
      clearTimeout(opening);
      open(undefined);
      resolve(go);
    };
    const opening = setTimeout(() => open({ answer }), atOnce ? 0 : QUICK_MS);
    const known = (now: Omit<Asked, "answer">) => {
      clearTimeout(opening);
      if (!answered) open({ ...now, answer });
    };
    call<SettingsSaveOutput>("settings_save", { ...input, plan: true }).then(
      (plan) => {
        const rows = previewRows(plan);
        if (rows.length > 0 && plan.errors.length === 0) known({ rows });
        else if (!answered) answer(true);
      },
      (error: unknown) => known({ error: toOperationError(error) }),
    );
  });
}

/** Mounted once, beside the Notice. */
export function Preview() {
  const [asked, setAsked] = useState<Asked>();
  useEffect(() => {
    show = setAsked;
    return () => {
      show = undefined;
    };
  }, []);
  return asked ? <PreviewDialog rows={asked.rows} error={asked.error} onApply={() => asked.answer(true)} onCancel={() => asked.answer(false)} /> : null;
}

/** The dialog alone; without `rows` it is still calculating. */
export function PreviewDialog({ rows, error, onApply, onCancel }: { rows?: PreviewRow[]; error?: OperationError; onApply: () => void; onCancel: () => void }) {
  return (
    <Modal label={PREVIEW_WORDS.title} className="preview-dialog" busy={!rows && !error} onClose={onCancel}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      {rows ? (
        <ActionList
          groups={rows.map(({ key, head, figure }) => ({
            key,
            head: (
              <>
                {head}
                <Help about={head} tip={`preview.${key}`} />
              </>
            ),
            figures: [figure],
          }))}
        />
      ) : error ? (
        <ErrorBox error={error} />
      ) : (
        <p className="loading" role="status">
          {PREVIEW_WORDS.calculating}
        </p>
      )}
      <div className="actions">
        <button type="button" className="primary" disabled={!rows} onClick={onApply}>
          Apply
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}
