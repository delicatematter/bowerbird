// What following a list will ask for, counted before it is saved (BEHAVIORS 1.43).
import { useState } from "react";
import { ActionList } from "./action-list";
import { call, type OperationError } from "./api";
import { ButtonPrimary } from "./button";
import { ErrorBox, toOperationError } from "./common";
import { joinedText } from "./free-text";
import { leastWait } from "./least-wait";
import { countRows } from "./lists";
import { Modal } from "./modal";
import { ListHead } from "./page-head";
import { Progress } from "./progress";
import type { Submit } from "./save-cancel";
import type { Counts, ListPreviewInput, ListPreviewOutput } from "./types";
import { PREVIEW_WORDS, wholeCountOf } from "./words";

type Asked = { name: string; submit: Submit; counts?: Counts; error?: OperationError; answer: (go: boolean) => void };

/** `ask` opens the Preview of a List and answers whether to save it; `dialog` is what its form draws. */
export function useListPreview() {
  const [asked, setAsked] = useState<Asked>();
  const ask = (input: ListPreviewInput, submit: Submit): Promise<boolean> =>
    new Promise((resolve) => {
      let answered = false;
      const answer = (go: boolean) => {
        answered = true;
        setAsked(undefined);
        resolve(go);
      };
      const show = (known: Pick<Asked, "counts" | "error">) => !answered && setAsked({ ...known, name: input.list_id, submit, answer });
      show({});
      leastWait(call<ListPreviewOutput>("list_preview", input)).then(
        ({ counts, errors }) => show(counts ? { counts } : { error: { kind: "invalid_input", message: joinedText((errors ?? []).map(({ message }) => message), "; ") } }),
        (thrown: unknown) => show({ error: toOperationError(thrown) }),
      );
    });
  const dialog = asked && <ListPreviewDialog {...asked} onSave={() => asked.answer(true)} onCancel={() => asked.answer(false)} />;
  return { ask, dialog };
}

/** The dialog alone; without `counts` it is still reading the list. */
export function ListPreviewDialog(props: Omit<Asked, "answer"> & { onSave: () => void; onCancel: () => void }) {
  const { name, submit, counts, error, onSave, onCancel } = props;
  return (
    <Modal label={PREVIEW_WORDS.title} className="list-preview" busy={!counts && !error} onClose={onCancel}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      <div className="dialog-scroll">
        {error ? (
          <>
            <ListHead title={name} />
            <ErrorBox error={error} />
          </>
        ) : !counts ? (
          <Progress style="film" label={PREVIEW_WORDS.calculating} />
        ) : (
          <>
            <ListHead title={name} add={<span className="tone-info">{wholeCountOf(counts.total, "title")}</span>} />
            <ActionList groups={countRows(counts).map(({ key, head, titles }) => ({ key, head, figures: [wholeCountOf(titles, "title")] }))} />
          </>
        )}
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!counts} onClick={onSave}>
          {submit}
        </ButtonPrimary>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}
