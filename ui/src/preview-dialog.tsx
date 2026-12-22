// Preview: what a Tuner save changes, asked before it is saved. The server estimates it from what is stored.
import { useEffect, useState } from "react";
import { ButtonPrimary } from "./button";
import { ActionList } from "./action-list";
import type { OperationError } from "./api";
import { ErrorBox, ReleaseName, toOperationError, When } from "./common";
import { Help, tipText } from "./help";
import { Modal } from "./modal";
import { previewRows, type LikelyReplacement, type Plan } from "./preview";
import { refusedFields, saveSettings } from "./settings-save";
import { TableRow } from "./table-row";
import type { SettingsSaveInput } from "./types";
import { dotJoined, PREVIEW_WORDS, RELEASE_ROW_LABEL, sizeLabel } from "./words";

/** The one Preview open: its plan, once known, and the person's answer. */
type Asked = { plan?: Plan; error?: OperationError; answer: (go: boolean) => void };

let show: (asked: Asked | undefined) => void = () => undefined;

/**
 * Whether the person goes on with a Tuner save, once they see its plan. A save the server would refuse goes on, to be
 * refused at its fields; a failed plan shows why.
 */
export function previewed(input: SettingsSaveInput): Promise<boolean> {
  return new Promise((resolve) => {
    let answered = false;
    const answer = (go: boolean) => {
      answered = true;
      show(undefined);
      resolve(go);
    };
    const known = (now: Omit<Asked, "answer">) => {
      if (!answered) show({ ...now, answer });
    };
    known({});
    saveSettings({ ...input, plan: true }).then(
      (plan) => known({ plan }),
      (error: unknown) => {
        if (refusedFields(error).length === 0) known({ error: toOperationError(error) });
        else if (!answered) answer(true);
      },
    );
  });
}

/** Mounted once, beside the Notice. */
export function Preview() {
  const [asked, setAsked] = useState<Asked>();
  useEffect(() => {
    show = setAsked;
    return () => {
      show = () => undefined;
    };
  }, []);
  return asked ? <PreviewDialog plan={asked.plan} error={asked.error} onSave={() => asked.answer(true)} onCancel={() => asked.answer(false)} /> : null;
}

/** The dialog alone; without `plan` it is still calculating. */
export function PreviewDialog({ plan, error, onSave, onCancel }: { plan?: Plan; error?: OperationError; onSave: () => void; onCancel: () => void }) {
  const rows = plan && previewRows(plan);
  const replacements = plan?.replacements ?? [];
  return (
    <Modal label={PREVIEW_WORDS.title} className={`preview-dialog${replacements.length > 0 ? " wide" : ""}`} busy={!plan && !error} onClose={onCancel}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      {rows ? (
        rows.length > 0 ? (
          <ActionList
            groups={rows.map(({ key, head, figure }) => ({
              key,
              head: (
                <>
                  {head}
                  {tipText(`preview.${key}`) && <Help about={head} tip={`preview.${key}`} />}
                </>
              ),
              figures: [figure],
            }))}
          />
        ) : (
          <p>{PREVIEW_WORDS.nothing}</p>
        )
      ) : error ? (
        <ErrorBox error={error} />
      ) : (
        <p className="loading" role="status">
          {PREVIEW_WORDS.calculating}
        </p>
      )}
      {replacements.length > 0 && <Replacements replacements={replacements} />}
      <div className="actions">
        <ButtonPrimary disabled={!plan} onClick={onSave}>
          Save
        </ButtonPrimary>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
      {(plan?.searches ?? 0) > 0 && <p className="tone-info">{PREVIEW_WORDS.noDownloads}</p>}
    </Modal>
  );
}

/** Each held file over what would likely replace it, and how old that knowledge is. */
function Replacements({ replacements }: { replacements: LikelyReplacement[] }) {
  const sides = (one: LikelyReplacement) => [
    { word: RELEASE_ROW_LABEL.held, file: one.held, tone: "tone-info" },
    { word: RELEASE_ROW_LABEL.best, file: one.release, tone: "tone-primary" },
  ];
  return (
    <div className="scroll-box preview-replacements">
      <table>
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>{PREVIEW_WORDS.files}</th>
            <th className="num">Size</th>
            <th className="num">Score</th>
          </TableRow>
        </thead>
        <tbody>
          {replacements.map((one) => (
            <TableRow rowStyle="plain" key={`${one.title_id} ${one.parts} ${one.release.name}`}>
              <td>
                <span className="preview-title">{dotJoined([one.title, one.parts])}</span>
                <span className="type-small tone-info">
                  {PREVIEW_WORDS.searched} <When at={one.searched_at} />
                </span>
              </td>
              <td>
                {sides(one).map(({ word, file, tone }) => (
                  <span key={word} className={`preview-side ${tone}`}>
                    <span className="type-small">{word}</span>
                    <span title={file?.name}>{file && <ReleaseName name={file.name} />}</span>
                  </span>
                ))}
              </td>
              <td className="num">
                {sides(one).map(({ word, file, tone }) => (
                  <span key={word} className={`preview-side ${tone}`}>
                    {file?.bytes != null && sizeLabel(file.bytes)}
                  </span>
                ))}
              </td>
              <td className="num">
                {sides(one).map(({ word, file, tone }) => (
                  <span key={word} className={`preview-side ${tone}`}>
                    {file?.score}
                  </span>
                ))}
              </td>
            </TableRow>
          ))}
        </tbody>
      </table>
    </div>
  );
}
