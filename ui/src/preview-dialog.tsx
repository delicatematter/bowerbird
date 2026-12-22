// Preview: what a save changes, asked before it is saved. The server estimates it from what is stored.
import { useEffect, useState } from "react";
import { ActionList } from "./action-list";
import { call, type OperationError } from "./api";
import { ErrorBox, ReleaseName, toOperationError, When } from "./common";
import { Help, tipText } from "./help";
import { Modal } from "./modal";
import { mayStartWork, previewRows, startsWork, type LikelyReplacement, type Plan } from "./preview";
import type { SettingsSaveInput, SettingsSaveOutput } from "./types";
import { dotJoined, PREVIEW_WORDS, RELEASE_ROW_LABEL, sizeLabel } from "./words";

/** A save whose plan answers sooner than this and starts nothing shows no dialog. */
const QUICK_MS = 300;

/** The one Preview open: its plan, once known, and the person's answer. */
type Asked = { plan?: Plan; error?: OperationError; answer: (go: boolean) => void };

/** Unset while the app's frame is not drawn, as in Onboarding: a save then goes on unasked. */
let show: ((asked: Asked | undefined) => void) | undefined;

/**
 * Whether to go on with a save: at once when it starts nothing, else what the person answers in Preview. `always`: the
 * button reads Preview, so the dialog opens on the press and says when nothing follows. A refused save goes on, to be
 * refused at its fields; a failed plan shows why.
 */
export function previewed(input: SettingsSaveInput, always?: boolean): Promise<boolean> {
  const open = show;
  if (!open || (!always && !mayStartWork(input))) return Promise.resolve(true);
  return new Promise((resolve) => {
    let answered = false;
    const answer = (go: boolean) => {
      answered = true;
      clearTimeout(opening);
      open(undefined);
      resolve(go);
    };
    const opening = setTimeout(() => open({ answer }), always ? 0 : QUICK_MS);
    const known = (now: Omit<Asked, "answer">) => {
      clearTimeout(opening);
      if (!answered) open({ ...now, answer });
    };
    call<SettingsSaveOutput>("settings_save", { ...input, plan: true }).then(
      (plan) => {
        if (plan.errors.length === 0 && (always || startsWork(plan))) known({ plan });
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
        <button type="button" className="primary" disabled={!plan} onClick={onSave}>
          Save
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
      {(plan?.searches ?? 0) > 0 && <p className="tone-info preview-note">{PREVIEW_WORDS.noDownloads}</p>}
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
          <tr>
            <th>Title</th>
            <th>{PREVIEW_WORDS.files}</th>
            <th className="num">Size</th>
            <th className="num">Score</th>
          </tr>
        </thead>
        <tbody>
          {replacements.map((one) => (
            <tr key={`${one.title_id} ${one.parts} ${one.release.name}`}>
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
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
