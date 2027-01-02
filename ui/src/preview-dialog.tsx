// Preview: what a Tuner save changes, asked before it is saved. The server estimates it from what is stored.
import { useEffect, useState } from "react";
import { ButtonPrimary } from "./button";
import { ActionList } from "./action-list";
import type { OperationError } from "./api";
import { ErrorBox, ReleaseName, toOperationError, When } from "./common";
import { joinedText } from "./free-text";
import { Help, tipText } from "./help";
import { leastWait } from "./least-wait";
import { Modal } from "./modal";
import { previewRows, startsSomething, type LikelyReplacement, type Plan } from "./preview";
import { Progress } from "./progress";
import { refusedFields, saveSettings } from "./settings-save";
import { StartSearches } from "./start-searches";
import { TableRow } from "./table-row";
import type { SettingsSaveInput } from "./types";
import { NEW_FILES, PREVIEW_WORDS, sizeLabel, YOUR_FILES } from "./words";

/** The one Preview open: its plan, once known, and the person's answer. */
type Asked = { plan?: Plan; error?: OperationError; answer: (go: Going | undefined) => void };

/** The person saves; `search` starts what the plan counts. */
type Going = { search: boolean };

let show: (asked: Asked | undefined) => void = () => undefined;

/**
 * How the person goes on with a Tuner save once they see its plan; undefined when they do not. A save the server would
 * refuse goes on, to be refused at its fields; a failed plan shows why.
 */
export function previewed(input: SettingsSaveInput): Promise<Going | undefined> {
  return new Promise((resolve) => {
    let answered = false;
    const answer = (go: Going | undefined) => {
      answered = true;
      show(undefined);
      resolve(go);
    };
    const known = (now: Omit<Asked, "answer">) => {
      if (!answered) show({ ...now, answer });
    };
    known({});
    leastWait(saveSettings({ ...input, plan: true })).then(
      (plan) => known({ plan }),
      (error: unknown) => {
        if (refusedFields(error).length === 0) known({ error: toOperationError(error) });
        else if (!answered) answer({ search: false });
      },
    );
  });
}

/** Mounted once, in the app's frame. */
export function Preview() {
  const [asked, setAsked] = useState<Asked>();
  useEffect(() => {
    show = setAsked;
    return () => {
      show = () => undefined;
    };
  }, []);
  return asked ? <PreviewDialog plan={asked.plan} error={asked.error} onSave={(search) => asked.answer({ search })} onCancel={() => asked.answer(undefined)} /> : null;
}

/** The dialog alone; without `plan` it is still calculating. */
export function PreviewDialog({ plan, error, onSave, onCancel }: { plan?: Plan; error?: OperationError; onSave: (search: boolean) => void; onCancel: () => void }) {
  const [search, setSearch] = useState(true);
  const starts = plan !== undefined && startsSomething(plan);
  const rows = plan && previewRows(plan);
  const replacements = plan?.replacements ?? [];
  return (
    <Modal label={PREVIEW_WORDS.title} className="preview-dialog" busy={!plan && !error} onClose={onCancel}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      <div className="dialog-scroll">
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
          <Progress style="film" label={PREVIEW_WORDS.calculating} />
        )}
        {replacements.length > 0 && <Replacements replacements={replacements} />}
        {starts && <StartSearches on={search} onChange={setSearch} />}
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!plan} onClick={() => onSave(starts && search)}>
          Save
        </ButtonPrimary>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </Modal>
  );
}

/** Each held file beside what would likely replace it, and how old that knowledge is. */
function Replacements({ replacements }: { replacements: LikelyReplacement[] }) {
  return (
    <div className="scroll-box preview-replacements">
      <table className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>{YOUR_FILES}</th>
            <th>{NEW_FILES}</th>
            <th className="num">Score</th>
          </TableRow>
        </thead>
        <tbody>
          {replacements.map((one, index) => (
            <TableRow rowStyle="plain" key={index}>
              <td>
                <span className="preview-title">{joinedText([one.title, one.parts ?? ""], " · ")}</span>
                <span className="type-small tone-info">
                  {PREVIEW_WORDS.searched} <When at={one.searched_at} />
                </span>
              </td>
              {[one.held, one.release].map((file, at) => (
                <td key={at} data-label={at === 0 ? YOUR_FILES : NEW_FILES}>
                  {file && (
                    <>
                      <span className="preview-file">
                        <ReleaseName name={file.name} />
                      </span>
                      <span className="type-small tone-info">{file.bytes != null && sizeLabel(file.bytes)}</span>
                    </>
                  )}
                </td>
              ))}
              <td className="num" data-label="Score">
                {one.held && <span className="tone-info">{one.held.score} → </span>}
                {one.release.score}
              </td>
            </TableRow>
          ))}
        </tbody>
      </table>
    </div>
  );
}
